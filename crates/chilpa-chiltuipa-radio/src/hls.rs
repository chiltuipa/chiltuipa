//! HLS manifest parsing (master and media playlists), variant selection, and
//! strict rejection of encrypted and fragmented MP4 streams.
//!
//! Input comes from untrusted stations, so playlist size, entry count,
//! attribute count, target duration, and segment URLs are all bounded and
//! validated before anything is fetched.

use crate::{resolve_entry, RadioError, Result};
use std::collections::VecDeque;
use std::time::Duration;
use url::Url;

/// Largest HLS playlist manifest accepted (bytes). Stations with hours of rewind send lists of more than 400 KiB.
pub const MAX_HLS_PLAYLIST_BYTES: usize = 1024 * 1024;
/// Most variant streams read from one master playlist.
pub const MAX_HLS_VARIANTS: usize = 64;
/// Most audio renditions read from one master playlist.
pub const MAX_HLS_AUDIO_RENDITIONS: usize = 64;
/// Most segments kept from one media playlist: the newest of a live list, the first of an ended one.
pub const MAX_HLS_SEGMENTS: usize = 1024;
/// Largest single HLS media segment accepted (bytes).
pub const MAX_HLS_SEGMENT_BYTES: usize = 8 * 1024 * 1024;
/// Maximum attributes parsed from one HLS tag line.
const MAX_TAG_ATTRS: usize = 32;
/// Minimum target duration allowed for live polling (seconds).
pub(crate) const MIN_TARGET_DURATION_SECS: u64 = 1;
/// Maximum target duration allowed for live polling (seconds).
pub(crate) const MAX_TARGET_DURATION_SECS: u64 = 60;
/// Default target duration when a media playlist omits `#EXT-X-TARGETDURATION`.
const DEFAULT_TARGET_DURATION_SECS: u64 = 6;
/// Maximum single segment duration accepted (seconds).
const MAX_SEGMENT_DURATION_SECS: f64 = 300.0;
/// How many segments from the live edge a new listener starts.
pub(crate) const LIVE_START_SEGMENTS: usize = 3;
/// Time limit for reading a full HLS playlist response.
pub(crate) const PLAYLIST_TIMEOUT: Duration = Duration::from_secs(10);
/// Time limit for reading a single HLS media segment.
pub(crate) const SEGMENT_TIMEOUT: Duration = Duration::from_secs(10);

/// A parsed HLS manifest (either a master playlist or a media playlist).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HlsPlaylist {
    Master(HlsMaster),
    Media(HlsMedia),
}

/// An `#EXT-X-MEDIA:TYPE=AUDIO` rendition in a master playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HlsAudioRendition {
    pub(crate) group_id: String,
    pub(crate) uri: String,
    pub(crate) default: bool,
    pub(crate) autoselect: bool,
}

/// A variant stream (`#EXT-X-STREAM-INF`) in a master playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HlsVariant {
    pub(crate) uri: String,
    pub(crate) bandwidth: u64,
    pub(crate) average_bandwidth: Option<u64>,
    pub(crate) codecs: Option<String>,
    pub(crate) audio_group: Option<String>,
    pub(crate) has_video: bool,
}

/// A parsed HLS master playlist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HlsMaster {
    pub(crate) variants: Vec<HlsVariant>,
    pub(crate) audio_renditions: Vec<HlsAudioRendition>,
}

/// Optional initialization segment (`#EXT-X-MAP`) prepended before fragmented MP4 segments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HlsInit {
    pub(crate) url: String,
    pub(crate) range: Option<(u64, u64)>,
}

/// One media segment entry in an HLS media playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HlsSegment {
    pub(crate) sequence: u64,
    pub(crate) url: String,
    pub(crate) init: Option<HlsInit>,
    pub(crate) duration: Duration,
    pub(crate) discontinuity: bool,
    pub(crate) discontinuity_seq: u64,
    pub(crate) from_public: bool,
}

/// A parsed HLS media playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HlsMedia {
    pub(crate) target_duration: Duration,
    pub(crate) media_sequence: u64,
    pub(crate) has_media_sequence: bool,
    pub(crate) discontinuity_sequence: u64,
    pub(crate) end_list: bool,
    pub(crate) segments: Vec<HlsSegment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VariantCodec {
    Playable,
    Unknown,
    Unplayable,
}

impl HlsMaster {
    /// Returns playable candidate media playlist URLs ordered from best audio quality
    /// down: audio-only renditions and audio-only variants before muxed video+audio
    /// variants, confirmed playable codecs before unknown codecs, and higher bitrate first.
    pub(crate) fn ranked_media_urls(&self) -> Result<Vec<String>> {
        let mut ranked: Vec<(u8, u64, &str)> = Vec::new();
        for variant in &self.variants {
            let codec_state = classify_variant_codecs(variant.codecs.as_deref());
            // Prefer an associated audio-only rendition URI when the variant names one.
            if let Some(group) = variant.audio_group.as_deref() {
                if let Some(rendition) = self.pick_audio_rendition(group) {
                    if codec_state != VariantCodec::Unplayable || has_only_video_codecs(variant.codecs.as_deref()) {
                        let bitrate = variant.average_bandwidth.unwrap_or(variant.bandwidth);
                        let tier = if codec_state == VariantCodec::Playable { 4 } else { 3 };
                        ranked.push((tier, bitrate, rendition.uri.as_str()));
                        continue;
                    }
                }
            }
            if codec_state == VariantCodec::Unplayable {
                continue;
            }
            let bitrate = variant.average_bandwidth.unwrap_or(variant.bandwidth);
            let tier = match (variant.has_video, codec_state) {
                (false, VariantCodec::Playable) => 4,
                (false, VariantCodec::Unknown) => 2,
                (true, VariantCodec::Playable) => 1,
                (true, VariantCodec::Unknown) => 0,
                (_, VariantCodec::Unplayable) => continue,
            };
            ranked.push((tier, bitrate, variant.uri.as_str()));
        }
        // Fallback: if no stream-inf variant matched but there is an audio rendition with a URI, try it.
        if ranked.is_empty() {
            for rendition in &self.audio_renditions {
                let tier = if rendition.default { 2 } else if rendition.autoselect { 1 } else { 0 };
                ranked.push((tier, 0, rendition.uri.as_str()));
            }
        }
        if ranked.is_empty() {
            return Err(RadioError::UnsupportedFormat);
        }
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let mut out = Vec::with_capacity(ranked.len());
        for (_, _, uri) in ranked {
            if !out.iter().any(|existing: &String| existing == uri) {
                out.push(uri.to_string());
            }
        }
        Ok(out)
    }

    fn pick_audio_rendition(&self, group_id: &str) -> Option<&HlsAudioRendition> {
        let mut best: Option<&HlsAudioRendition> = None;
        for rendition in self.audio_renditions.iter().filter(|r| r.group_id == group_id) {
            if rendition.default {
                return Some(rendition);
            }
            if best.is_none() || (rendition.autoselect && !best.is_some_and(|b| b.autoselect)) {
                best = Some(rendition);
            }
        }
        best
    }
}

/// Parses an HLS master or media playlist against `base`.
pub(crate) fn parse_hls(text: &str, base: &Url) -> Result<HlsPlaylist> {
    if text.len() > MAX_HLS_PLAYLIST_BYTES {
        return Err(RadioError::NotStation);
    }
    let has_master = text.lines().any(|line| line.trim().starts_with("#EXT-X-STREAM-INF"));
    if has_master {
        parse_master(text, base).map(HlsPlaylist::Master)
    } else {
        parse_media(text, base).map(HlsPlaylist::Media)
    }
}

fn parse_master(text: &str, base: &Url) -> Result<HlsMaster> {
    let mut master = HlsMaster::default();
    let mut pending: Option<PendingVariant> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA:") {
            if master.audio_renditions.len() < MAX_HLS_AUDIO_RENDITIONS {
                let attrs = parse_attrs(rest);
                let kind = attr_val(&attrs, "TYPE").unwrap_or_default();
                if kind.eq_ignore_ascii_case("AUDIO") {
                    if let (Some(group_id), Some(raw_uri)) = (
                        attr_val(&attrs, "GROUP-ID"),
                        attr_val(&attrs, "URI").filter(|u| !u.trim().is_empty()),
                    ) {
                        let uri = resolve_entry(raw_uri, base).ok_or(RadioError::Refused)?;
                        let default = attr_val(&attrs, "DEFAULT").is_some_and(|v| v.eq_ignore_ascii_case("YES"));
                        let autoselect = attr_val(&attrs, "AUTOSELECT").is_some_and(|v| v.eq_ignore_ascii_case("YES"));
                        master.audio_renditions.push(HlsAudioRendition {
                            group_id: group_id.to_string(),
                            uri,
                            default,
                            autoselect,
                        });
                    }
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let attrs = parse_attrs(rest);
            let bandwidth = attr_val(&attrs, "BANDWIDTH").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            let average_bandwidth = attr_val(&attrs, "AVERAGE-BANDWIDTH").and_then(|v| v.parse::<u64>().ok());
            let codecs = attr_val(&attrs, "CODECS").map(str::to_string);
            let audio_group = attr_val(&attrs, "AUDIO").map(str::to_string);
            let has_resolution = attr_val(&attrs, "RESOLUTION").is_some();
            let has_video = has_resolution || codecs.as_deref().is_some_and(codecs_include_video);
            pending = Some(PendingVariant { bandwidth, average_bandwidth, codecs, audio_group, has_video });
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(info) = pending.take() {
            if master.variants.len() >= MAX_HLS_VARIANTS {
                break;
            }
            let uri = resolve_entry(line, base).ok_or(RadioError::Refused)?;
            master.variants.push(HlsVariant {
                uri,
                bandwidth: info.bandwidth,
                average_bandwidth: info.average_bandwidth,
                codecs: info.codecs,
                audio_group: info.audio_group,
                has_video: info.has_video,
            });
        }
    }
    if master.variants.is_empty() && master.audio_renditions.is_empty() {
        return Err(RadioError::NotStation);
    }
    Ok(master)
}

struct PendingVariant {
    bandwidth: u64,
    average_bandwidth: Option<u64>,
    codecs: Option<String>,
    audio_group: Option<String>,
    has_video: bool,
}

fn parse_media(text: &str, base: &Url) -> Result<HlsMedia> {
    let mut target_duration = Duration::from_secs(DEFAULT_TARGET_DURATION_SECS);
    let mut media_sequence: u64 = 0;
    let mut discontinuity_sequence: u64 = 0;
    let mut end_list = false;
    let mut segments = VecDeque::new();
    // Known before the first segment: a live list is heard at its end, an ended one from its start.
    let ended = text.lines().any(|line| line.trim() == "#EXT-X-ENDLIST");
    let mut pending_duration: Option<Duration> = None;
    let mut pending_discontinuity = false;
    let mut current_init: Option<HlsInit> = None;
    let mut next_seq: Option<u64> = Some(0);
    let mut saw_media_sequence = false;
    let mut cur_disc_seq: u64 = 0;
    let mut encrypted = false;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            let attrs = parse_attrs(rest);
            let Some(raw_uri) = attr_val(&attrs, "URI").filter(|u| !u.trim().is_empty()) else {
                return Err(RadioError::NotStation);
            };
            let init_url = resolve_entry(raw_uri, base).ok_or(RadioError::Refused)?;
            let range = match attr_val(&attrs, "BYTERANGE") {
                Some(raw_br) => Some(parse_byterange(raw_br)?),
                None => None,
            };
            current_init = Some(HlsInit { url: init_url, range });
            continue;
        }
        if line.starts_with("#EXT-X-BYTERANGE:") {
            return Err(RadioError::UnsupportedFormat);
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            let attrs = parse_attrs(rest);
            let method = attr_val(&attrs, "METHOD").unwrap_or_default();
            if method.eq_ignore_ascii_case("NONE") {
                encrypted = false;
            } else {
                // Reject AES-128, SAMPLE-AES, or any unknown encryption method immediately.
                return Err(RadioError::HlsEncrypted);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            let raw = rest.trim().parse::<f64>().map_err(|_| RadioError::NotStation)?;
            if !raw.is_finite() || raw < 0.0 {
                return Err(RadioError::NotStation);
            }
            let secs = (raw.ceil() as u64).clamp(MIN_TARGET_DURATION_SECS, MAX_TARGET_DURATION_SECS);
            target_duration = Duration::from_secs(secs);
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            if !saw_media_sequence && segments.is_empty() {
                media_sequence = rest.trim().parse::<u64>().map_err(|_| RadioError::NotStation)?;
                next_seq = Some(media_sequence);
                saw_media_sequence = true;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-DISCONTINUITY-SEQUENCE:") {
            if segments.is_empty() {
                discontinuity_sequence = rest.trim().parse::<u64>().map_err(|_| RadioError::NotStation)?;
                cur_disc_seq = discontinuity_sequence;
            }
            continue;
        }
        if line == "#EXT-X-DISCONTINUITY" {
            pending_discontinuity = true;
            cur_disc_seq = cur_disc_seq.checked_add(1).ok_or(RadioError::NotStation)?;
            continue;
        }
        if line == "#EXT-X-ENDLIST" {
            end_list = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let num_part = rest.split_once(',').map_or(rest, |(d, _)| d).trim();
            let secs = num_part.parse::<f64>().unwrap_or(0.0);
            let clamped = if secs.is_finite() && secs >= 0.0 { secs.min(MAX_SEGMENT_DURATION_SECS) } else { 0.0 };
            pending_duration = Some(Duration::from_secs_f64(clamped));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if encrypted {
            return Err(RadioError::HlsEncrypted);
        }
        if ended && segments.len() >= MAX_HLS_SEGMENTS {
            break;
        }
        let url = resolve_entry(line, base).ok_or(RadioError::Refused)?;
        let duration = pending_duration.take().unwrap_or(target_duration);
        let discontinuity = std::mem::take(&mut pending_discontinuity);
        let sequence = next_seq.ok_or(RadioError::NotStation)?;
        next_seq = sequence.checked_add(1);
        if segments.len() >= MAX_HLS_SEGMENTS {
            segments.pop_front();
        }
        segments.push_back(HlsSegment {
            sequence,
            url,
            init: current_init.clone(),
            duration,
            discontinuity,
            discontinuity_seq: cur_disc_seq,
            from_public: false,
        });
    }

    if segments.is_empty() {
        return Err(RadioError::NotStation);
    }
    Ok(HlsMedia {
        target_duration,
        media_sequence,
        has_media_sequence: saw_media_sequence,
        discontinuity_sequence,
        end_list,
        segments: segments.into(),
    })
}

fn parse_byterange(raw: &str) -> Result<(u64, u64)> {
    let (len_s, off_s) = raw.split_once('@').unwrap_or((raw, "0"));
    let len = len_s.trim().parse::<u64>().map_err(|_| RadioError::NotStation)?;
    let offset = off_s.trim().parse::<u64>().map_err(|_| RadioError::NotStation)?;
    if len == 0 || len > MAX_HLS_SEGMENT_BYTES as u64 || offset.checked_add(len).is_none() {
        return Err(RadioError::NotStation);
    }
    Ok((offset, len))
}

fn check_url_allowed(raw: &str, public: bool) -> Result<()> {
    let host = Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(crate::bare_host))
        .ok_or(RadioError::BadUrl)?;
    if crate::refused_service(&host)
        || (public && (crate::name_blocked(&host) || crate::parse_ip(&host).is_some_and(crate::ip_blocked)))
    {
        return Err(RadioError::Refused);
    }
    Ok(())
}

/// Refuses service hosts and, when `public` is true, private or loopback hosts on every segment and init URL.
pub(crate) fn check_segments_allowed(media: &HlsMedia, public: bool) -> Result<()> {
    for seg in &media.segments {
        check_url_allowed(&seg.url, public)?;
        if let Some(init) = &seg.init {
            check_url_allowed(&init.url, public)?;
        }
    }
    Ok(())
}

/// Parses an RFC 8216 attribute list like `BANDWIDTH=128000,CODECS="mp4a.40.2"`.
fn parse_attrs(input: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() && out.len() < MAX_TAG_ATTRS {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t' || bytes[i] == b',') {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' && bytes[i] != b',' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            break;
        }
        let key = input[key_start..i].trim().to_ascii_uppercase();
        i += 1; // skip '='
        let val = if i < bytes.len() && bytes[i] == b'"' {
            i += 1; // skip opening '"'
            let val_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let s = input[val_start..i].to_string();
            if i < bytes.len() {
                i += 1; // skip closing '"'
            }
            while i < bytes.len() && bytes[i] != b',' {
                i += 1;
            }
            s
        } else {
            let val_start = i;
            while i < bytes.len() && bytes[i] != b',' {
                i += 1;
            }
            input[val_start..i].trim().to_string()
        };
        if !key.is_empty() {
            out.push((key, val));
        }
    }
    out
}

fn attr_val<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn classify_variant_codecs(codecs: Option<&str>) -> VariantCodec {
    let Some(raw) = codecs else { return VariantCodec::Unknown };
    let parts: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return VariantCodec::Unknown;
    }
    if parts.iter().any(|c| is_playable_hls_audio_codec(c)) {
        VariantCodec::Playable
    } else {
        VariantCodec::Unplayable
    }
}

fn has_only_video_codecs(codecs: Option<&str>) -> bool {
    let Some(raw) = codecs else { return false };
    let parts: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    !parts.is_empty() && parts.iter().all(|c| is_video_codec(c))
}

fn codecs_include_video(raw: &str) -> bool {
    raw.split(',').map(|s| s.trim().to_ascii_lowercase()).any(|c| is_video_codec(&c))
}

fn is_video_codec(codec: &str) -> bool {
    codec.starts_with("avc1")
        || codec.starts_with("avc3")
        || codec.starts_with("hvc1")
        || codec.starts_with("hev1")
        || codec.starts_with("vp09")
        || codec.starts_with("vp8")
        || codec.starts_with("vp9")
        || codec.starts_with("av01")
        || codec.starts_with("mp4v")
        || codec.starts_with("dvhe")
        || codec.starts_with("dvh1")
}

/// Codecs that carry AAC, MP3, or FLAC inside TS, packed, or fMP4 segments.
fn is_playable_hls_audio_codec(codec: &str) -> bool {
    matches!(
        codec,
        "mp4a.40.1"
            | "mp4a.40.2"
            | "mp4a.40.3"
            | "mp4a.40.4"
            | "mp4a.40.5"
            | "mp4a.40.29"
            | "mp4a.40.34"
            | "mp4a.69"
            | "mp4a.6b"
            | "mp3"
            | "aac"
            | "aac+"
            | "aacp"
            | "flac"
    )
}

/// True when a Radio Browser JSON entry represents an HLS station.
pub(crate) fn entry_is_hls(entry: &serde_json::Value, url: &str) -> bool {
    let flag = match entry.get("hls") {
        Some(serde_json::Value::Number(n)) => n.as_u64() == Some(1),
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => s.trim() == "1" || s.trim().eq_ignore_ascii_case("true"),
        _ => false,
    };
    flag || Url::parse(url).ok().is_some_and(|u| u.path().to_ascii_lowercase().ends_with(".m3u8"))
}

/// True when a Radio Browser JSON entry names a playable audio codec (and is not FLV).
pub(crate) fn directory_codec_playable(codec: Option<&str>, hls: bool, url: &str) -> bool {
    if Url::parse(url).ok().is_some_and(|u| u.path().to_ascii_lowercase().ends_with(".flv")) {
        return false;
    }
    let Some(raw) = codec else { return !hls };
    let tokens: Vec<String> = raw
        .split([',', ';', '/', ' '])
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() || tokens.iter().any(|t| t == "flv") {
        return false;
    }
    // The directory could not tell the format. Many of these play (Bayern 1, BR3), so they are shown.
    if tokens.iter().all(|t| t == "unknown") {
        return true;
    }
    if hls {
        tokens.iter().any(|t| {
            matches!(
                t.as_str(),
                "aac" | "aac+" | "aacp" | "mp3" | "mpeg" | "flac" | "mp4a.40.2" | "mp4a.40.5" | "mp4a.40.29"
            )
        })
    } else {
        tokens.iter().any(|t| {
            matches!(
                t.as_str(),
                "mp3" | "mpeg" | "aac" | "aac+" | "aacp" | "ogg" | "vorbis" | "opus"
                    | "flac" | "wav" | "pcm" | "m4a" | "mp4" | "webm"
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn master_playlist_prefers_highest_bitrate_playable_audio_and_skips_unplayable() {
        let base = Url::parse("https://radio.example/hls/master.m3u8").unwrap();
        let body = "\
#EXTM3U
#EXT-X-VERSION:4
#EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720,CODECS=\"avc1.64001f,mp4a.40.2\"
video_720.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=320000,CODECS=\"ac-3\"
ac3_320.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=128000,CODECS=\"avc1.4d401f\"
video_only.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.5\"
aac_64.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=192000,CODECS=\"mp4a.40.2\"
aac_192.m3u8
";
        let HlsPlaylist::Master(master) = parse_hls(body, &base).unwrap() else { panic!("expected master") };
        let ranked = master.ranked_media_urls().unwrap();
        assert_eq!(
            ranked,
            vec![
                "https://radio.example/hls/aac_192.m3u8",
                "https://radio.example/hls/aac_64.m3u8",
                "https://radio.example/hls/video_720.m3u8",
            ]
        );
    }

    #[test]
    fn master_playlist_uses_audio_rendition_uri_and_rejects_unplayable_only() {
        let base = Url::parse("https://radio.example/live/master.m3u8").unwrap();
        let body = "\
#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"Main\",DEFAULT=YES,AUTOSELECT=YES,URI=\"audio/hi.m3u8\"
#EXT-X-STREAM-INF:BANDWIDTH=1500000,RESOLUTION=1280x720,CODECS=\"avc1.4d401f,mp4a.40.2\",AUDIO=\"aud\"
video/hi.m3u8
";
        let HlsPlaylist::Master(master) = parse_hls(body, &base).unwrap() else { panic!("expected master") };
        assert_eq!(master.ranked_media_urls().unwrap(), vec!["https://radio.example/live/audio/hi.m3u8"]);

        let unplayable = "\
#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=500000,RESOLUTION=640x360,CODECS=\"avc1.4d401f\"
video_only.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=192000,CODECS=\"ec-3\"
eac3.m3u8
";
        let HlsPlaylist::Master(master2) = parse_hls(unplayable, &base).unwrap() else { panic!("expected master") };
        assert_eq!(master2.ranked_media_urls(), Err(RadioError::UnsupportedFormat));
    }

    #[test]
    fn media_playlist_parses_sequence_discontinuity_and_clamps_duration() {
        let base = Url::parse("https://radio.example/hls/live.m3u8").unwrap();
        let body = "\
#EXTM3U
#EXT-X-TARGETDURATION:999
#EXT-X-MEDIA-SEQUENCE:42
#EXT-X-DISCONTINUITY-SEQUENCE:3
#EXT-X-KEY:METHOD=NONE
#EXTINF:6.0,
seg42.ts
#EXT-X-DISCONTINUITY
#EXTINF:6.0,
seg43.ts
#EXT-X-ENDLIST
";
        let HlsPlaylist::Media(media) = parse_hls(body, &base).unwrap() else { panic!("expected media") };
        assert_eq!(media.target_duration, Duration::from_secs(MAX_TARGET_DURATION_SECS));
        assert_eq!(media.media_sequence, 42);
        assert_eq!(media.discontinuity_sequence, 3);
        assert!(media.end_list);
        assert_eq!(media.segments.len(), 2);
        assert_eq!(media.segments[0].sequence, 42);
        assert!(!media.segments[0].discontinuity);
        assert_eq!(media.segments[0].discontinuity_seq, 3);
        assert_eq!(media.segments[1].sequence, 43);
        assert!(media.segments[1].discontinuity);
        assert_eq!(media.segments[1].discontinuity_seq, 4);
    }

    #[test]
    fn media_playlist_refuses_encrypted_fmp4_and_byterange() {
        let base = Url::parse("https://radio.example/hls/live.m3u8").unwrap();
        let aes = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:6,\nseg0.ts\n";
        assert_eq!(parse_hls(aes, &base), Err(RadioError::HlsEncrypted));

        let sample_aes = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"key.bin\"\n#EXTINF:6,\nseg0.ts\n";
        assert_eq!(parse_hls(sample_aes, &base), Err(RadioError::HlsEncrypted));

        let fmp4_map = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"720@0\"\n#EXTINF:6,\nseg0.m4s\n";
        let HlsPlaylist::Media(media) = parse_hls(fmp4_map, &base).unwrap() else {
            panic!("expected fmp4 media playlist");
        };
        assert_eq!(media.segments[0].url, "https://radio.example/hls/seg0.m4s");
        assert_eq!(
            media.segments[0].init,
            Some(HlsInit {
                url: "https://radio.example/hls/init.mp4".into(),
                range: Some((0, 720)),
            })
        );

        let byterange = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-BYTERANGE:1000@0\n#EXTINF:6,\nseg0.ts\n";
        assert_eq!(parse_hls(byterange, &base), Err(RadioError::UnsupportedFormat));

        let ssrf_map = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MAP:URI=\"http://127.0.0.1:9/init.mp4\"\n#EXTINF:6,\nhttps://radio.example/hls/seg0.m4s\n";
        let HlsPlaylist::Media(ssrf_media) = parse_hls(ssrf_map, &base).unwrap() else {
            panic!("expected media");
        };
        assert_eq!(check_segments_allowed(&ssrf_media, true), Err(RadioError::Refused));
    }

    #[test]
    fn media_playlist_rejects_oversized_and_bad_scheme_entries() {
        let base = Url::parse("https://radio.example/hls/live.m3u8").unwrap();
        let huge = format!("#EXTM3U\n#EXT-X-TARGETDURATION:6\n{}", "a".repeat(MAX_HLS_PLAYLIST_BYTES + 1));
        assert_eq!(parse_hls(&huge, &base), Err(RadioError::NotStation));

        let bad_scheme = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nfile:///etc/passwd\n";
        assert_eq!(parse_hls(bad_scheme, &base), Err(RadioError::Refused));
    }

    #[test]
    fn media_playlist_rejects_overflowing_sequence_and_discontinuity_counts() {
        let base = Url::parse("https://radio.example/hls/live.m3u8").unwrap();
        let overflow_seq = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:{}\n#EXTINF:2,\ns0.ts\n#EXTINF:2,\ns1.ts\n",
            u64::MAX
        );
        assert_eq!(parse_hls(&overflow_seq, &base), Err(RadioError::NotStation));

        let overflow_disc = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-DISCONTINUITY-SEQUENCE:{}\n#EXTINF:2,\ns0.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:2,\ns1.ts\n",
            u64::MAX
        );
        assert_eq!(parse_hls(&overflow_disc, &base), Err(RadioError::NotStation));
    }

    #[test]
    fn master_playlist_ignores_empty_audio_rendition_uri() {
        let base = Url::parse("https://radio.example/live/master.m3u8").unwrap();
        let body = "\
#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"Muxed\",DEFAULT=YES,URI=\"\"
#EXT-X-STREAM-INF:BANDWIDTH=128000,CODECS=\"mp4a.40.2\",AUDIO=\"aud\"
muxed.m3u8
";
        let HlsPlaylist::Master(master) = parse_hls(body, &base).unwrap() else { panic!("expected master") };
        assert_eq!(master.ranked_media_urls().unwrap(), vec!["https://radio.example/live/muxed.m3u8"]);
    }

    #[test]
    fn directory_filter_checks_hls_and_codec_fields_and_drops_flv() {
        let json = br#"[
            {"name":"MP3 FM","url_resolved":"https://a.example/live","hls":0,"codec":"MP3"},
            {"name":"HLS AAC","url_resolved":"https://b.example/live.m3u8","hls":1,"codec":"AAC+"},
            {"name":"HLS Muxed","url_resolved":"https://c.example/live.m3u8","hls":1,"codec":"AAC,H.264"},
            {"name":"HLS MP3","url_resolved":"https://d.example/list","hls":"1","codec":"MP3"},
            {"name":"OGG Direct","url_resolved":"https://e.example/live.ogg","hls":0,"codec":"OGG"},
            {"name":"FLV Codec","url_resolved":"https://f.example/live","hls":0,"codec":"FLV"},
            {"name":"FLV Url","url_resolved":"https://g.example/live.flv","hls":0,"codec":"MP3"},
            {"name":"WMA","url_resolved":"https://h.example/live","hls":0,"codec":"WMA"},
            {"name":"Empty Codec","url_resolved":"https://i.example/live","hls":0,"codec":""},
            {"name":"Unknown Codec","url_resolved":"https://j.example/live","hls":0,"codec":"UNKNOWN"},
            {"name":"Video Only","url_resolved":"https://k.example/live.m3u8","hls":1,"codec":"H.264"},
            {"name":"HLS Ogg","url_resolved":"https://l.example/live.m3u8","hls":1,"codec":"OGG"},
            {"name":"HLS Missing Codec","url_resolved":"https://m.example/live.m3u8","hls":1}
        ]"#;
        let res = crate::parse_directory_results_with_skipped(crate::DIRECTORY_URL, json).unwrap();
        let names: Vec<_> = res.stations.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["MP3 FM", "HLS AAC", "HLS Muxed", "HLS MP3", "OGG Direct", "Unknown Codec"]);
        assert_eq!(res.skipped, 7);
    }

    /// The lists of the German public stations: hours of rewind, 4,575 segments, more than 400 KiB.
    fn long_live_list(first: u64) -> String {
        let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:7\n#EXT-X-MEDIA-SEQUENCE:{first}\n");
        for n in first..first + 4575 {
            text.push_str(&format!("#EXTINF:6.4,\nmaster-96000-20261227T000000-a-long-name-as-they-have-it-{n:010}.ts?sd=10&rebase=on\n"));
        }
        text
    }

    #[test]
    fn a_long_live_list_keeps_its_newest_segments_and_an_ended_one_its_first() {
        let base = Url::parse("https://radio.example/live/list.m3u8").unwrap();
        let text = long_live_list(9_000);
        assert!(text.len() > 425_000 && text.len() < MAX_HLS_PLAYLIST_BYTES, "{}", text.len());
        let HlsPlaylist::Media(live) = parse_hls(&text, &base).unwrap() else { panic!("a media list") };
        assert_eq!(live.segments.len(), MAX_HLS_SEGMENTS);
        let (first, last) = (&live.segments[0], live.segments.last().unwrap());
        assert_eq!((first.sequence, last.sequence), (9_000 + 4575 - MAX_HLS_SEGMENTS as u64, 9_000 + 4574));
        assert!(last.url.contains("0000013574.ts"), "{}", last.url);
        let HlsPlaylist::Media(ended) = parse_hls(&format!("{text}#EXT-X-ENDLIST\n"), &base).unwrap() else { panic!("a media list") };
        assert_eq!((ended.segments[0].sequence, ended.segments.len()), (9_000, MAX_HLS_SEGMENTS));
    }

    #[test]
    fn a_long_live_list_keeps_the_discontinuity_numbers_of_what_it_keeps() {
        let base = Url::parse("https://radio.example/live/list.m3u8").unwrap();
        let mut text = String::from("#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-DISCONTINUITY-SEQUENCE:5\n");
        for n in 0..2000 {
            if n == 10 || n == 1990 {
                text.push_str("#EXT-X-DISCONTINUITY\n");
            }
            text.push_str(&format!("#EXTINF:6,\ns{n}.ts\n"));
        }
        let HlsPlaylist::Media(live) = parse_hls(&text, &base).unwrap() else { panic!("a media list") };
        assert_eq!((live.segments[0].discontinuity_seq, live.segments.last().unwrap().discontinuity_seq), (6, 7));
        assert_eq!(live.segments.iter().filter(|s| s.discontinuity).map(|s| s.sequence).collect::<Vec<_>>(), [1990]);
    }
}
