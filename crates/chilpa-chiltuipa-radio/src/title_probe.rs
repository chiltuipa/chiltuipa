//! Lightweight live-radio title probing when a speaker plays the stream.
//!
//! Speakers cast a direct stream URL without sending `StreamTitle` back to the
//! computer, so `chiltuipa` polls the smallest metadata source allowed by the
//! station's network rules (`net::follow_redirects`):
//! 1. Same-origin stats JSON/HTML (`/status-json.xsl`, `/7.html`, ~0.5-2 KB, 0 audio bytes)
//! 2. HLS media playlist tags (`#EXT-X-DATERANGE` / `#EXTINF`, ~0.5-4 KB, 0 audio segments)
//! 3. Bounded one-shot `Icy-MetaData: 1` read of a single `icy-metaint` chunk
//!    (at most 64 KiB + 4 KiB per ~20s poll) before closing the socket.

use crate::net::{self, RequestOptions, ResolveCancel};
use crate::{plain, RadioError, Resolved, Result, MAX_HLS_PLAYLIST_BYTES, MAX_TEXT, PROBE_TIMEOUT};
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use url::Url;

const MAX_STATS_BYTES: usize = 256 * 1024;
const MAX_PROBE_ICY_METAINT: usize = 65_536;
const MAX_ICY_META_BLOCK: usize = 255 * 16;
const ICY_BODY_TIMEOUT: Duration = Duration::from_secs(3);

/// Preferred polling interval when reading titles without full audio playback.
pub const TITLE_POLL_STATS: Duration = Duration::from_secs(15);
/// Polling interval for one-shot ICY chunk probes (kept gentler on bandwidth).
pub const TITLE_POLL_ICY: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq)]
enum ProbeSource {
    Unchecked,
    IcecastJson(String),
    ShoutcastSeven(String),
    HlsPlaylist,
    IcyOneShot,
    Unavailable,
}

/// Stateful, bounded title poller for a single resolved radio stream.
#[derive(Clone, Debug)]
pub struct TitleProber {
    stream_url: String,
    content_type: String,
    public: bool,
    source: ProbeSource,
}

impl TitleProber {
    /// Creates a title prober for `resolved`, keeping its public/private hop rule.
    pub fn new(resolved: &Resolved) -> Self {
        Self {
            stream_url: resolved.url.clone(),
            content_type: resolved.content_type.clone(),
            public: !resolved.private,
            source: ProbeSource::Unchecked,
        }
    }

    /// Suggested delay before the next poll based on the active metadata source.
    pub fn poll_interval(&self) -> Option<Duration> {
        match self.source {
            ProbeSource::Unavailable => None,
            ProbeSource::IcyOneShot => Some(TITLE_POLL_ICY),
            ProbeSource::Unchecked
            | ProbeSource::IcecastJson(_)
            | ProbeSource::ShoutcastSeven(_)
            | ProbeSource::HlsPlaylist => Some(TITLE_POLL_STATS),
        }
    }

    /// Polls once for the current announced stream title without buffering audio.
    pub fn poll(&mut self, cancel: &ResolveCancel) -> Result<Option<String>> {
        if cancel.stop_flag().load(Ordering::Acquire) {
            return Err(RadioError::Timeout);
        }
        if chilpa_stream::network::current().offline {
            return Err(RadioError::Offline);
        }
        match self.source.clone() {
            ProbeSource::Unavailable => Ok(None),
            ProbeSource::IcecastJson(url) => self.fetch_icecast(&url, cancel),
            ProbeSource::ShoutcastSeven(url) => self.fetch_shoutcast(&url, cancel),
            ProbeSource::HlsPlaylist => self.fetch_hls_title(cancel),
            ProbeSource::IcyOneShot => self.fetch_icy_oneshot(cancel),
            ProbeSource::Unchecked => self.discover_and_poll(cancel),
        }
    }

    fn discover_and_poll(&mut self, cancel: &ResolveCancel) -> Result<Option<String>> {
        if is_hls_stream(&self.stream_url, &self.content_type) {
            self.source = ProbeSource::HlsPlaylist;
            return self.fetch_hls_title(cancel);
        }
        if let Some(stats_url) = origin_stats_url(&self.stream_url, "status-json.xsl") {
            match self.try_icecast(&stats_url, cancel) {
                Ok(Some(title)) => {
                    self.source = ProbeSource::IcecastJson(stats_url);
                    return Ok(title);
                }
                Ok(None) => {}
                Err(err @ (RadioError::Refused | RadioError::MixedAddress | RadioError::Offline)) => {
                    return Err(err);
                }
                Err(_) => {}
            }
        }
        if let Some(seven_url) = origin_stats_url(&self.stream_url, "7.html") {
            match self.try_shoutcast(&seven_url, cancel) {
                Ok(Some(title)) => {
                    self.source = ProbeSource::ShoutcastSeven(seven_url);
                    return Ok(title);
                }
                Ok(None) => {}
                Err(err @ (RadioError::Refused | RadioError::MixedAddress | RadioError::Offline)) => {
                    return Err(err);
                }
                Err(_) => {}
            }
        }
        match self.try_icy_oneshot(cancel) {
            Ok(Some(title)) => {
                self.source = ProbeSource::IcyOneShot;
                Ok(title)
            }
            Ok(None) => {
                self.source = ProbeSource::Unavailable;
                Ok(None)
            }
            Err(err @ (RadioError::Refused | RadioError::MixedAddress | RadioError::Offline)) => Err(err),
            Err(_) => Ok(None),
        }
    }

    fn open_small(&mut self, url: &str, accept: &str, icy_metadata: bool, cancel: &ResolveCancel) -> Result<net::OpenResponse> {
        let mut public = self.public;
        let opts = RequestOptions {
            accept,
            icy_metadata,
            body_read_timeout: Some(if icy_metadata { ICY_BODY_TIMEOUT } else { PROBE_TIMEOUT }),
            stop: Some(cancel.stop_flag()),
            active_socket: Some(cancel.active_socket()),
        };
        let res = net::follow_redirects(url, &mut public, &opts);
        self.public |= public;
        res
    }

    fn fetch_text_endpoint(&mut self, url: &str, accept: &str, max_bytes: usize, cancel: &ResolveCancel) -> Result<Option<String>> {
        let reply = self.open_small(url, accept, false, cancel)?;
        if !(200..300).contains(&reply.status) {
            return Ok(None);
        }
        let bytes = net::read_bounded_body_stop(
            reply.body,
            max_bytes,
            PROBE_TIMEOUT,
            Some(cancel.stop_flag()),
            RadioError::NotStation,
        )?;
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// Returns `Ok(Some(title))` when the URL IS a matching Icecast stats document.
    fn try_icecast(&mut self, url: &str, cancel: &ResolveCancel) -> Result<Option<Option<String>>> {
        let Some(body) = self.fetch_text_endpoint(url, "application/json, */*;q=0.5", MAX_STATS_BYTES, cancel)? else {
            return Ok(None);
        };
        Ok(parse_icecast_json(&body, &self.stream_url))
    }

    fn fetch_icecast(&mut self, url: &str, cancel: &ResolveCancel) -> Result<Option<String>> {
        match self.try_icecast(url, cancel)? {
            Some(title) => Ok(title),
            None => Ok(None),
        }
    }

    fn try_shoutcast(&mut self, url: &str, cancel: &ResolveCancel) -> Result<Option<Option<String>>> {
        let Some(body) = self.fetch_text_endpoint(url, "text/html, text/plain, */*;q=0.5", MAX_STATS_BYTES, cancel)? else {
            return Ok(None);
        };
        Ok(parse_shoutcast_seven(&body))
    }

    fn fetch_shoutcast(&mut self, url: &str, cancel: &ResolveCancel) -> Result<Option<String>> {
        match self.try_shoutcast(url, cancel)? {
            Some(title) => Ok(title),
            None => Ok(None),
        }
    }

    fn fetch_hls_title(&mut self, cancel: &ResolveCancel) -> Result<Option<String>> {
        let url = self.stream_url.clone();
        let Some(body) = self.fetch_text_endpoint(
            &url,
            "application/vnd.apple.mpegurl, audio/mpegurl, audio/x-mpegurl, */*",
            MAX_HLS_PLAYLIST_BYTES,
            cancel,
        )? else {
            return Ok(None);
        };
        Ok(parse_hls_title(&body))
    }

    /// Returns `Ok(Some(title))` when the stream declared a bounded `icy-metaint`.
    fn try_icy_oneshot(&mut self, cancel: &ResolveCancel) -> Result<Option<Option<String>>> {
        let url = self.stream_url.clone();
        let reply = self.open_small(&url, "*/*", true, cancel)?;
        if !(200..300).contains(&reply.status) {
            return Ok(None);
        }
        let Some(metaint) = reply
            .headers
            .get("icy-metaint")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| (1..=MAX_PROBE_ICY_METAINT).contains(&n))
        else {
            return Ok(None);
        };
        let mut reader = reply.body.into_reader();
        let deadline = Instant::now() + ICY_BODY_TIMEOUT;
        // Skip exactly one audio block, then read the 1-byte length + ICY block and close.
        if !discard_exact(&mut reader, metaint, deadline, cancel)? {
            return Ok(Some(None));
        }
        let mut len_buf = [0u8; 1];
        if !read_exact_stop(&mut reader, &mut len_buf, deadline, cancel)? {
            return Ok(Some(None));
        }
        let meta_len = usize::from(len_buf[0]) * 16;
        if meta_len == 0 || meta_len > MAX_ICY_META_BLOCK {
            return Ok(Some(None));
        }
        let mut meta = vec![0u8; meta_len];
        if !read_exact_stop(&mut reader, &mut meta, deadline, cancel)? {
            return Ok(Some(None));
        }
        Ok(Some(parse_icy_stream_title(&meta)))
    }

    fn fetch_icy_oneshot(&mut self, cancel: &ResolveCancel) -> Result<Option<String>> {
        match self.try_icy_oneshot(cancel)? {
            Some(title) => Ok(title),
            None => {
                self.source = ProbeSource::Unavailable;
                Ok(None)
            }
        }
    }
}

fn is_hls_stream(url: &str, content_type: &str) -> bool {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if matches!(
        ct.as_str(),
        "application/vnd.apple.mpegurl" | "application/x-mpegurl" | "audio/x-mpegurl" | "audio/mpegurl"
    ) {
        return true;
    }
    Url::parse(url)
        .ok()
        .is_some_and(|u| u.path().to_ascii_lowercase().ends_with(".m3u8"))
}

fn origin_stats_url(stream_url: &str, endpoint: &str) -> Option<String> {
    let parsed = Url::parse(stream_url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    parsed.join(&format!("/{endpoint}")).ok().map(String::from)
}

fn read_exact_or_discard(
    reader: &mut dyn Read,
    mut target_len: usize,
    mut collect: Option<&mut Vec<u8>>,
    deadline: Instant,
    cancel: &ResolveCancel,
) -> Result<bool> {
    let mut scratch = [0u8; 4096];
    while target_len > 0 {
        if cancel.stop_flag().load(Ordering::Acquire) {
            return Err(RadioError::Timeout);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let take = target_len.min(scratch.len());
        match reader.read(&mut scratch[..take]) {
            Ok(0) => return Ok(false),
            Ok(n) => {
                if let Some(buf) = collect.as_deref_mut() {
                    buf.extend_from_slice(&scratch[..n]);
                }
                target_len -= n;
            }
            Err(err) => return Err(crate::classify_error(&err.to_string())),
        }
    }
    Ok(true)
}

fn discard_exact(reader: &mut dyn Read, remaining: usize, deadline: Instant, cancel: &ResolveCancel) -> Result<bool> {
    read_exact_or_discard(reader, remaining, None, deadline, cancel)
}

fn read_exact_stop(reader: &mut dyn Read, buf: &mut [u8], deadline: Instant, cancel: &ResolveCancel) -> Result<bool> {
    let mut out = Vec::with_capacity(buf.len());
    if !read_exact_or_discard(reader, buf.len(), Some(&mut out), deadline, cancel)? {
        return Ok(false);
    }
    buf.copy_from_slice(&out);
    Ok(true)
}

/// Parses an Icecast `/status-json.xsl` payload for `stream_url`.
/// Returns `None` when the body is not valid Icecast stats or none of several
/// listed mounts match `stream_url`; `Some(title)` when matched.
pub fn parse_icecast_json(body: &str, stream_url: &str) -> Option<Option<String>> {
    let value: Value = serde_json::from_str(body).ok()?;
    let sources = value.get("icestats")?.get("source")?;
    let wanted_path = Url::parse(stream_url).ok().map(|u| u.path().to_string()).unwrap_or_default();
    let entries: Vec<&Value> = match sources {
        Value::Array(items) => items.iter().collect(),
        obj @ Value::Object(_) => vec![obj],
        _ => return None,
    };
    if entries.is_empty() {
        return None;
    }
    let matched = entries.iter().copied().find(|entry| {
        entry
            .get("listenurl")
            .and_then(Value::as_str)
            .and_then(|u| Url::parse(u).ok())
            .is_some_and(|u| u.path() == wanted_path)
    });
    let source = match matched {
        Some(item) => item,
        None if entries.len() == 1 && (wanted_path.is_empty() || wanted_path == "/" || entries[0].get("listenurl").is_none()) => entries[0],
        None => return None,
    };
    let title = source.get("title").and_then(Value::as_str).unwrap_or("").trim();
    let artist = source.get("artist").and_then(Value::as_str).unwrap_or("").trim();
    let combined = if !artist.is_empty() && !title.is_empty() {
        format!("{artist} - {title}")
    } else if !title.is_empty() {
        title.to_string()
    } else if let Some(yp) = source.get("yp_currently_playing").and_then(Value::as_str) {
        yp.trim().to_string()
    } else {
        String::new()
    };
    let cleaned = plain(&combined, MAX_TEXT);
    Some((!cleaned.is_empty()).then_some(cleaned))
}

/// Parses a Shoutcast `/7.html` CSV line (`listeners,status,peak,max,reported,bitrate,title`).
/// Returns `None` if the payload is not Shoutcast `/7.html`; `Some(title)` otherwise.
pub fn parse_shoutcast_seven(body: &str) -> Option<Option<String>> {
    let lower = body.to_ascii_lowercase();
    let slice = if let Some(start) = lower.find("<body") {
        let after_tag = body[start..].find('>')? + start + 1;
        let end = lower[after_tag..].find("</body>").map(|e| after_tag + e).unwrap_or(body.len());
        &body[after_tag..end]
    } else {
        body
    };
    let line = slice.trim();
    let mut parts = line.splitn(7, ',');
    let listeners = parts.next()?.trim();
    let status = parts.next()?.trim();
    let _peak = parts.next()?.trim();
    let _max = parts.next()?.trim();
    let _reported = parts.next()?.trim();
    let _bitrate = parts.next()?.trim();
    let raw_title = parts.next()?;
    if listeners.is_empty()
        || !listeners.chars().all(|c| c.is_ascii_digit())
        || !matches!(status, "0" | "1")
    {
        return None;
    }
    let cleaned = plain(raw_title.trim(), MAX_TEXT);
    Some((!cleaned.is_empty()).then_some(cleaned))
}

/// Extracts the latest title from `#EXT-X-DATERANGE` (`TITLE`/`X-TITLE`) or `#EXTINF:<dur>,<title>`.
pub fn parse_hls_title(playlist: &str) -> Option<String> {
    let mut latest = None;
    for raw in playlist.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("#EXT-X-DATERANGE:") {
            if let Some(title) = extract_hls_daterange_title(rest) {
                latest = Some(title);
            }
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            if let Some((_, tail)) = rest.split_once(',') {
                let candidate = plain(tail.trim(), MAX_TEXT);
                if !candidate.is_empty() && !candidate.chars().all(|c| c.is_ascii_digit()) {
                    latest = Some(candidate);
                }
            }
        }
    }
    latest
}

fn extract_hls_daterange_title(attrs: &str) -> Option<String> {
    let title = find_hls_attr(attrs, "X-TITLE").or_else(|| find_hls_attr(attrs, "TITLE")).unwrap_or_default();
    let artist = find_hls_attr(attrs, "X-ARTIST").or_else(|| find_hls_attr(attrs, "ARTIST")).unwrap_or_default();
    let combined = if !artist.is_empty() && !title.is_empty() {
        format!("{artist} - {title}")
    } else {
        title
    };
    let cleaned = plain(&combined, MAX_TEXT);
    (!cleaned.is_empty()).then_some(cleaned)
}

fn find_hls_attr(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while !rest.is_empty() {
        let (key, after_eq) = rest.split_once('=')?;
        let key = key.trim_start_matches([',', ' ']);
        if let Some(quoted) = after_eq.strip_prefix('"') {
            let end = quoted.find('"')?;
            let val = &quoted[..end];
            if key.eq_ignore_ascii_case(name) {
                return Some(val.to_string());
            }
            rest = quoted[end + 1..].trim_start_matches(',');
        } else {
            let end = after_eq.find(',').unwrap_or(after_eq.len());
            let val = after_eq[..end].trim();
            if key.eq_ignore_ascii_case(name) {
                return Some(val.to_string());
            }
            rest = if end < after_eq.len() { &after_eq[end + 1..] } else { "" };
        }
    }
    None
}

/// Parses `StreamTitle='...';` from raw ICY metadata bytes.
pub fn parse_icy_stream_title(meta: &[u8]) -> Option<String> {
    let raw = String::from_utf8_lossy(meta);
    let trimmed = raw.trim_end_matches('\0');
    let lower = trimmed.to_ascii_lowercase();
    let pos = lower.find("streamtitle=")?;
    let after = &trimmed[pos + "streamtitle=".len()..];
    let extracted = if let Some(rest) = after.strip_prefix('\'') {
        if let Some(end) = rest.find("';") {
            &rest[..end]
        } else {
            rest.trim_end_matches([';', '\''])
        }
    } else if let Some(rest) = after.strip_prefix('"') {
        if let Some(end) = rest.find("\";") {
            &rest[..end]
        } else {
            rest.trim_end_matches([';', '"'])
        }
    } else {
        after.split(';').next().unwrap_or("")
    };
    let cleaned = plain(extracted.trim(), MAX_TEXT);
    (!cleaned.is_empty()).then_some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn parses_icecast_json_matching_mount() {
        let json = r#"{
            "icestats": {
                "source": [
                    { "listenurl": "http://example.com:8000/other.mp3", "title": "Wrong Song" },
                    { "listenurl": "http://example.com:8000/jazz.mp3", "artist": "Miles Davis", "title": "So What" }
                ]
            }
        }"#;
        assert_eq!(
            parse_icecast_json(json, "https://example.com/jazz.mp3"),
            Some(Some("Miles Davis - So What".to_string()))
        );
        assert_eq!(parse_icecast_json(json, "https://example.com/missing.mp3"), None);
    }

    #[test]
    fn parses_shoutcast_seven_csv() {
        let html = "<html><body>42,1,90,200,42,128,Bill Evans - Peace Piece</body></html>";
        assert_eq!(parse_shoutcast_seven(html), Some(Some("Bill Evans - Peace Piece".to_string())));
        assert_eq!(parse_shoutcast_seven("not shoutcast"), None);
    }

    #[test]
    fn parses_hls_titles_and_icy_apostrophe() {
        let playlist = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,First Track\n0.ts\n#EXT-X-DATERANGE:ID=\"1\",TITLE=\"Live Aria\",X-ARTIST=\"Maria Callas\"\n#EXTINF:6,\n1.ts\n";
        assert_eq!(parse_hls_title(playlist).as_deref(), Some("Maria Callas - Live Aria"));

        let icy = b"StreamTitle='Bobby's Trio - Don't Stop';StreamUrl='';\0\0\0";
        assert_eq!(parse_icy_stream_title(icy).as_deref(), Some("Bobby's Trio - Don't Stop"));
    }

    #[test]
    fn icecast_stats_reads_title_without_touching_audio_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stream_hits = Arc::new(AtomicUsize::new(0));
        let hits = Arc::clone(&stream_hits);
        let handle = thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                let _ = reader.read_line(&mut req_line);
                while let Ok(n) = {
                    let mut h = String::new();
                    reader.read_line(&mut h).map(|n| (n, h))
                } {
                    if n.0 == 0 || n.1 == "\r\n" || n.1 == "\n" {
                        break;
                    }
                }
                if req_line.starts_with("GET /status-json.xsl") {
                    let body = format!(
                        r#"{{"icestats":{{"source":{{"listenurl":"http://127.0.0.1:{port}/live.mp3","title":"Artist - Zero Audio"}}}}}}"#
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    hits.fetch_add(1, Ordering::Relaxed);
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                }
            }
        });

        let resolved = Resolved {
            url: format!("http://127.0.0.1:{port}/live.mp3"),
            name: "Local Radio".into(),
            content_type: "audio/mpeg".into(),
            private: true,
        };
        let cancel = ResolveCancel::new();
        let mut prober = TitleProber::new(&resolved);
        assert_eq!(prober.poll(&cancel).unwrap().as_deref(), Some("Artist - Zero Audio"));
        assert_eq!(prober.poll(&cancel).unwrap().as_deref(), Some("Artist - Zero Audio"));
        assert_eq!(stream_hits.load(Ordering::Relaxed), 0);
        let _ = handle.join();
    }

    #[test]
    fn icy_oneshot_reads_single_metadata_block_and_closes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let bytes_sent = Arc::new(AtomicUsize::new(0));
        let sent_ref = Arc::clone(&bytes_sent);
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut saw_icy = false;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" || h == "\n" {
                    break;
                }
                if h.to_ascii_lowercase().starts_with("icy-metadata: 1") {
                    saw_icy = true;
                }
            }
            if saw_icy {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-metaint: 32\r\nConnection: close\r\n\r\n",
                );
                let _ = stream.write_all(&[0u8; 32]);
                let raw_meta = b"StreamTitle='Track One - Example';";
                let blocks = raw_meta.len().div_ceil(16);
                let mut meta_frame = vec![u8::try_from(blocks).unwrap()];
                meta_frame.extend_from_slice(raw_meta);
                meta_frame.resize(1 + blocks * 16, 0);
                let _ = stream.write_all(&meta_frame);
                sent_ref.store(32 + meta_frame.len(), Ordering::Relaxed);
            }
        });

        let resolved = Resolved {
            url: format!("http://127.0.0.1:{port}/stream"),
            name: "ICY Station".into(),
            content_type: "audio/mpeg".into(),
            private: true,
        };
        let cancel = ResolveCancel::new();
        let mut prober = TitleProber::new(&resolved);
        prober.source = ProbeSource::IcyOneShot;
        assert_eq!(prober.poll(&cancel).unwrap().as_deref(), Some("Track One - Example"));
        assert!(bytes_sent.load(Ordering::Relaxed) <= 128);
        let _ = handle.join();
    }

    #[test]
    fn hls_prober_reads_playlist_tags_without_touching_segments() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seg_hits = Arc::new(AtomicUsize::new(0));
        let hits = Arc::clone(&seg_hits);
        let handle = thread::spawn(move || {
            for stream in listener.incoming().take(1) {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                let _ = reader.read_line(&mut req_line);
                while let Ok(n) = {
                    let mut h = String::new();
                    reader.read_line(&mut h).map(|n| (n, h))
                } {
                    if n.0 == 0 || n.1 == "\r\n" || n.1 == "\n" {
                        break;
                    }
                }
                if req_line.starts_with("GET /live.m3u8") {
                    let body = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,Radio Artist - HLS Track\nseg0.ts\n";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    hits.fetch_add(1, Ordering::Relaxed);
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                }
            }
        });
        let resolved = Resolved {
            url: format!("http://127.0.0.1:{port}/live.m3u8"),
            name: "HLS Station".into(),
            content_type: "application/vnd.apple.mpegurl".into(),
            private: true,
        };
        let mut prober = TitleProber::new(&resolved);
        assert_eq!(prober.poll(&ResolveCancel::new()).unwrap().as_deref(), Some("Radio Artist - HLS Track"));
        assert_eq!(seg_hits.load(Ordering::Relaxed), 0);
        let _ = handle.join();
    }
}
