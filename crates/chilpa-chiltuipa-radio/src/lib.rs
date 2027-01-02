//! Internet radio as data: address checks, playlist files (`.m3u`, `.pls`),
//! saved stations, error wording, reconnect backoff, and optional search in
//! the Radio Browser open directory.
//!
//! No audio is decoded here; the caller plays the resolved address through
//! the facade. Addresses come from outside, so length, control characters,
//! invisible formatting characters, scheme (`http` / `https` only) and
//! embedded credentials are checked before anything connects. A public
//! playlist or stream may not send the client to a loopback or private
//! address, including through HTTP redirects and names that resolve there.
//! Playback of a public stream goes through a loopback relay that walks
//! those hops, because the shielded player follows redirects on its own.
//! No username, password or query token from an address is ever returned in
//! an error or notice.

use chilpa_chiltuipa_open::{plain, MAX_LINK};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use url::Url;

mod cover;
mod flac_mux;
mod flv;
mod fmp4;
mod he_aac;
mod hls;
mod hls_stream;
mod last;
mod net;
mod now_playing;
mod ogg;
mod relay;
mod title_probe;
mod ts;
pub use cover::{
    cover_user_agent, fetch_song_cover, fetch_song_cover_at, musicbrainz_next_allowed,
    musicbrainz_note_external_request, parse_and_rank_releases, split_artist_feat,
    strip_title_annotations, OnlineCoverHit, OnlineCoverOutcome, COVER_ART_URL, COVER_TIMEOUT,
    MAX_COVER_BYTES, MAX_COVER_RELEASES, MUSICBRAINZ_API, MUSICBRAINZ_PACE, REPOSITORY_URL,
};
#[doc(hidden)]
pub use flv::fuzz_relay_flv_stream;
#[doc(hidden)]
pub use fmp4::fuzz_relay_fmp4_segment;
#[doc(hidden)]
pub use he_aac::fuzz_relay_audio_stream;
#[doc(hidden)]
pub use ogg::fuzz_relay_ogg_stream;
pub use hls::{MAX_HLS_PLAYLIST_BYTES, MAX_HLS_SEGMENTS, MAX_HLS_SEGMENT_BYTES, MAX_HLS_VARIANTS};
pub use hls_stream::HlsCursor;
pub use last::{
    is_station_url, station_for, LastRadio, MAX_LAST_BYTES, MAX_RECENT,
};
pub use net::ResolveCancel;
pub use now_playing::{
    check_logo_url, classify_announcement, fetch_logo, normalize_exact, parse_announced_song,
    Announcement, SongTitle, LOGO_TIMEOUT, MAX_LOGO_BYTES,
};
pub use relay::{is_relay_address, PlayRelay};
pub use title_probe::{
    parse_hls_title, parse_icecast_json, parse_icy_stream_title, parse_shoutcast_seven,
    TitleProber, TITLE_POLL_ICY, TITLE_POLL_STATS,
};

/// Crate-level result: every failure is a [`RadioError`].
pub type Result<T> = std::result::Result<T, RadioError>;

/// Largest saved stations file read (bytes); far above what a full list takes.
pub const MAX_STATIONS_BYTES: u64 = 4 * 1024 * 1024;
/// Most stations kept in the saved stations file.
pub const MAX_STATIONS: usize = 500;
/// Longest station name, country or genre kept (characters).
pub const MAX_TEXT: usize = 120;
/// Largest `.m3u` or `.pls` file accepted (bytes).
pub const MAX_PLAYLIST_BYTES: usize = 64 * 1024;
/// Most stream candidates read from one playlist file.
pub const MAX_PLAYLIST_ENTRIES: usize = 50;
/// Largest Radio Browser reply accepted (bytes).
pub const MAX_SEARCH_BYTES: usize = 256 * 1024;
/// Most directory search results kept.
pub const MAX_SEARCH_RESULTS: usize = 50;
/// Longest search field accepted (characters).
pub const MAX_QUERY_FIELD: usize = 100;
/// How many times a dropped station is joined again before giving up.
pub const MAX_RETRIES: u8 = 3;
/// Wait before each reconnect attempt.
pub const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];
/// Timeout for fetching playlists or probing a candidate stream.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// Default open directory endpoint (Radio Browser).
pub const DIRECTORY_URL: &str = "https://de1.api.radio-browser.info/json/stations/search";
/// Optional override for the directory search endpoint (HTTPS, or loopback HTTP for tests).
pub const DIRECTORY_ENV: &str = "CHILTUIPA_RADIO_DIRECTORY";
/// Current saved stations file format version.
const FILE_VERSION: u64 = 1;
/// User-Agent sent to Radio Browser.
pub(crate) fn user_agent() -> String {
    format!("chiltuipa/{}", env!("CARGO_PKG_VERSION"))
}

/// Why a radio address, playlist, search or save failed. Every `Display` is one plain sentence
/// with no raw URL credentials or OS error codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioError {
    Empty,
    TooLong,
    BadUrl,
    BadScheme,
    HasCredentials,
    BadChars,
    NoNetwork,
    Timeout,
    Refused,
    /// The name has a private and a public address.
    MixedAddress,
    NotFound,
    NotStation,
    UnsupportedFormat,
    /// HLS manifest uses encryption (`#EXT-X-KEY` other than `METHOD=NONE`).
    HlsEncrypted,
    /// HLS manifest or segments use fragmented MP4 (`#EXT-X-MAP` / `.m4s` / ISOBMFF).
    HlsFmp4,
    Offline,
    EmptyQuery,
    SearchFailed,
    SaveFailed,
    /// The saved stations file is there but cannot be read; nothing is written over it.
    ListUnreadable,
    ListFull,
}

impl RadioError {
    /// True when the failure may pass on its own and reconnecting makes sense.
    pub fn is_retryable(self) -> bool {
        matches!(self, RadioError::NoNetwork | RadioError::Timeout)
    }
}

impl fmt::Display for RadioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            RadioError::Empty => chilpa_chiltuipa_lang::t("Enter a radio station address (http or https)."),
            RadioError::TooLong => chilpa_chiltuipa_lang::t("That station address is too long."),
            RadioError::BadUrl => chilpa_chiltuipa_lang::t("That is not a valid radio station address."),
            RadioError::BadScheme => chilpa_chiltuipa_lang::t("Only http and https radio addresses are supported."),
            RadioError::HasCredentials => chilpa_chiltuipa_lang::t("Station addresses with a name or password are not accepted."),
            RadioError::BadChars => chilpa_chiltuipa_lang::t("That station address contains characters that cannot be used."),
            RadioError::NoNetwork => chilpa_chiltuipa_lang::t("No network connection to reach that station."),
            RadioError::Timeout => chilpa_chiltuipa_lang::t("The station did not answer in time."),
            RadioError::Refused => chilpa_chiltuipa_lang::t("The station refused access."),
            RadioError::MixedAddress => chilpa_chiltuipa_lang::t("That station address leads both into your own network and to the internet, so it is not opened."),
            RadioError::NotFound => chilpa_chiltuipa_lang::t("That station address was not found."),
            RadioError::NotStation => chilpa_chiltuipa_lang::t("That address is not a radio station."),
            RadioError::UnsupportedFormat | RadioError::HlsFmp4 => chilpa_chiltuipa_lang::t("This station uses a format chiltuipa cannot play."),
            RadioError::HlsEncrypted => chilpa_chiltuipa_lang::t("This station uses encrypted HLS, which chiltuipa cannot play."),
            RadioError::Offline => chilpa_chiltuipa_lang::t("Network access is disabled in settings."),
            RadioError::EmptyQuery => chilpa_chiltuipa_lang::t("Enter a station name, country or kind to search."),
            RadioError::SearchFailed => chilpa_chiltuipa_lang::t("The radio directory could not be reached."),
            RadioError::SaveFailed => chilpa_chiltuipa_lang::t("The saved stations file could not be written."),
            RadioError::ListUnreadable => chilpa_chiltuipa_lang::t("The saved stations file cannot be read. It is left as it is, and nothing is saved."),
            RadioError::ListFull => chilpa_chiltuipa_lang::t("The saved stations list is full."),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for RadioError {}

/// A saved or discovered radio station.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub name: String,
    pub url: String,
    pub country: String,
    pub genre: String,
    /// Optional validated station logo URL (from Radio Browser `favicon`).
    pub logo: String,
    /// It came from a public directory, not from the listener: it never leads to a private address.
    pub public: bool,
}

impl Station {
    pub fn new(name: &str, url: &str, country: &str, genre: &str) -> Result<Station> {
        let url = check_station_url(url)?;
        Ok(Station {
            name: plain(name.trim(), MAX_TEXT),
            url,
            country: plain(country.trim(), MAX_TEXT),
            genre: plain(genre.trim(), MAX_TEXT),
            logo: String::new(),
            public: false,
        })
    }

    /// Creates a station with an optional logo URL checked against `endpoint`.
    pub fn with_logo(name: &str, url: &str, country: &str, genre: &str, endpoint: &str, raw_logo: &str) -> Result<Station> {
        let mut station = Self::new(name, url, country, genre)?;
        station.logo = now_playing::check_logo_url(endpoint, raw_logo).unwrap_or_default();
        Ok(station)
    }

    /// What to show as the station's title: its name, or the safe host of its address.
    pub fn display_name(&self) -> String {
        if self.name.is_empty() { station_host(&self.url) } else { self.name.clone() }
    }

    /// Country and kind joined for a row's secondary text.
    pub fn detail(&self) -> String {
        [self.country.as_str(), self.genre.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// The saved stations list, kept in `chiltuipa/stations.json` inside the config folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stations {
    pub items: Vec<Station>,
}

impl Stations {
    pub fn path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(base.join("chiltuipa/stations.json"))
    }

    pub fn load() -> Stations {
        Self::path().map(|path| Self::load_from(&path)).unwrap_or_default()
    }

    /// The list in the file at `path`; empty when there is none or it cannot be read.
    pub fn load_from(path: &std::path::Path) -> Stations {
        Self::read_from(path).ok().flatten().unwrap_or_default()
    }

    /// The list in the file at `path`, or `None` when there is no file. A file that cannot be read, is no list of
    /// stations or is over [`MAX_STATIONS_BYTES`] is [`RadioError::ListUnreadable`], never an empty list.
    pub fn read_from(path: &std::path::Path) -> Result<Option<Stations>> {
        use std::io::Read;
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(RadioError::ListUnreadable),
        };
        let mut text = String::new();
        match file.take(MAX_STATIONS_BYTES + 1).read_to_string(&mut text) {
            Ok(n) if n as u64 <= MAX_STATIONS_BYTES => Self::try_parse(&text).map(Some).ok_or(RadioError::ListUnreadable),
            _ => Err(RadioError::ListUnreadable),
        }
    }

    /// Makes one change to the list as the file holds it now, so what another window saved stays, and saves it.
    /// Without a file the change is made to `self`. A file that cannot be read is not written over. On an error `self` is unchanged.
    pub fn change<T>(&mut self, path: &std::path::Path, change: impl FnOnce(&mut Stations) -> Result<T>) -> Result<T> {
        let mut list = Self::read_from(path)?.unwrap_or_else(|| self.clone());
        let done = change(&mut list)?;
        list.save_to(path)?;
        *self = list;
        Ok(done)
    }

    /// Where the station with this address stands.
    pub fn position(&self, url: &str) -> Option<usize> {
        self.items.iter().position(|s| s.url == url)
    }

    pub fn parse(text: &str) -> Stations {
        Self::try_parse(text).unwrap_or_default()
    }

    /// `None` when the text is no list of stations; a single entry that is not valid is left out.
    fn try_parse(text: &str) -> Option<Stations> {
        let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
        let list = value.get("stations").and_then(serde_json::Value::as_array)?;
        let mut items = Vec::new();
        for entry in list {
            if items.len() >= MAX_STATIONS {
                break;
            }
            let Some(raw_url) = entry.get("url").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let name = entry.get("name").and_then(serde_json::Value::as_str).unwrap_or_default();
            let country = entry.get("country").and_then(serde_json::Value::as_str).unwrap_or_default();
            let genre = entry.get("genre").and_then(serde_json::Value::as_str).unwrap_or_default();
            let logo = entry.get("logo").and_then(serde_json::Value::as_str).unwrap_or_default();
            let public = entry.get("public").and_then(serde_json::Value::as_bool).unwrap_or_default();
            if let Ok(station) = Station::with_logo(name, raw_url, country, genre, raw_url, logo) {
                items.push(Station { public, ..station });
            }
        }
        Some(Stations { items })
    }

    pub fn to_json(&self) -> String {
        let stations: Vec<serde_json::Value> = self
            .items
            .iter()
            .map(|s| {
                let mut obj = serde_json::json!({
                    "name": s.name,
                    "url": s.url,
                    "country": s.country,
                    "genre": s.genre,
                });
                if !s.logo.is_empty() {
                    obj["logo"] = serde_json::Value::String(s.logo.clone());
                }
                if s.public {
                    obj["public"] = serde_json::Value::Bool(true);
                }
                obj
            })
            .collect();
        let doc = serde_json::json!({
            "version": FILE_VERSION,
            "stations": stations,
        });
        let mut out = serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{\"version\":1,\"stations\":[]}".into());
        out.push('\n');
        out
    }

    /// Writes atomically to a file beside `stations.json` and renames it into place.
    pub fn save(&self) -> Result<()> {
        let path = Self::path().ok_or(RadioError::SaveFailed)?;
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &std::path::Path) -> Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|_| RadioError::SaveFailed)?;
        }
        let part = path.with_extension("json.part");
        let bytes = self.to_json();
        let write = write_private(&part, bytes.as_bytes()).and_then(|()| std::fs::rename(&part, path));
        if write.is_err() {
            let _ = std::fs::remove_file(&part);
            return Err(RadioError::SaveFailed);
        }
        Ok(())
    }

    /// Adds a station, or updates its metadata if the exact address is already saved.
    /// An address the listener gave stays theirs when the directory has it too, and becomes theirs when they add it.
    /// Returns `Ok(true)` if newly added, `Ok(false)` if updated.
    pub fn add(&mut self, station: Station) -> Result<bool> {
        if let Some(existing) = self.items.iter_mut().find(|s| s.url == station.url) {
            if !station.name.is_empty() {
                existing.name = station.name;
            }
            if !station.country.is_empty() {
                existing.country = station.country;
            }
            if !station.genre.is_empty() {
                existing.genre = station.genre;
            }
            if !station.logo.is_empty() {
                existing.logo = station.logo;
            }
            existing.public &= station.public;
            return Ok(false);
        }
        if self.items.len() >= MAX_STATIONS {
            return Err(RadioError::ListFull);
        }
        self.items.push(station);
        Ok(true)
    }

    pub fn rename(&mut self, index: usize, name: &str) -> bool {
        let Some(station) = self.items.get_mut(index) else { return false };
        station.name = plain(name.trim(), MAX_TEXT);
        true
    }

    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.items.len() || to >= self.items.len() {
            return false;
        }
        if from != to {
            self.items.swap(from, to);
        }
        true
    }

    pub fn remove(&mut self, index: usize) -> Option<Station> {
        if index < self.items.len() { Some(self.items.remove(index)) } else { None }
    }
}

#[cfg(unix)]
pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(not(unix))]
pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

/// Validates a radio station address: `http` or `https`, bounded length, host present,
/// no control or invisible format characters, and no embedded user name or password.
pub fn check_station_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RadioError::Empty);
    }
    if trimmed.len() > MAX_LINK {
        return Err(RadioError::TooLong);
    }
    if trimmed.chars().any(bad_char) {
        return Err(RadioError::BadChars);
    }
    let url = Url::parse(trimmed).map_err(|_| RadioError::BadUrl)?;
    match url.scheme() {
        "http" | "https" => {}
        _ => return Err(RadioError::BadScheme),
    }
    let Some(host) = url.host_str().filter(|h| !h.is_empty()) else {
        return Err(RadioError::BadUrl);
    };
    if refused_service(&bare_host(host)) {
        return Err(RadioError::Refused);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(RadioError::HasCredentials);
    }
    Ok(url.into())
}

/// Cuts any URL down to `scheme://host`, dropping userinfo, port, path and query.
pub fn redact_url(raw: &str) -> String {
    hide_addresses(raw)
}

/// Every address in `text` cut to its host, so a log line never keeps a token.
pub fn hide_addresses(text: &str) -> String {
    let ends = |c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        out.push_str(&rest[..at + 3]);
        let after = &rest[at + 3..];
        let end = after.find(ends).unwrap_or(after.len());
        let (address, tail) = after.split_at(end);
        let authority = address.split(['/', '?', '#']).next().unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        let host = if host.starts_with('[') {
            host.find(']').map_or(host, |i| &host[..=i])
        } else {
            host.split(':').next().unwrap_or_default()
        };
        out.push_str(host);
        rest = tail;
    }
    out.push_str(rest);
    out
}

fn bad_char(c: char) -> bool {
    c.is_control()
        || c == '\u{10EEEE}'
        || matches!(
            c,
            '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}'
        ) && !matches!(c, '\u{200C}' | '\u{200D}')
}

/// Safe host name of a URL for display when no station name is known.
pub fn station_host(raw: &str) -> String {
    Url::parse(raw.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .map(|h| plain(&h, MAX_TEXT))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| chilpa_chiltuipa_lang::t("Radio"))
}

/// Whether a URL points to a playlist file by its path extension.
pub fn is_playlist_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else { return false };
    let path = url.path().to_ascii_lowercase();
    path.ends_with(".m3u") || path.ends_with(".m3u8") || path.ends_with(".pls")
}

/// What an HTTP `Content-Type` header means for radio playback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    Audio,
    Playlist,
    Unsupported,
    NotStation,
    Unknown,
}

pub fn classify_content_type(header: &str) -> ContentKind {
    let mime = header.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    match mime.as_str() {
        "" | "application/octet-stream" => ContentKind::Unknown,
        "audio/mpeg" | "audio/mp3" | "audio/aac" | "audio/aacp" | "audio/ogg" | "application/ogg"
        | "audio/flac" | "audio/x-flac" | "audio/wav" | "audio/x-wav" | "audio/wave"
        | "audio/mp4" | "audio/x-m4a" | "audio/opus" | "audio/webm"
        | "video/x-flv" | "application/x-flv" | "flv-application/octet-stream" => ContentKind::Audio,
        "audio/x-mpegurl" | "audio/mpegurl" | "application/x-mpegurl"
        | "application/vnd.apple.mpegurl" | "audio/x-scpls" | "application/pls+xml" => ContentKind::Playlist,
        "audio/x-ms-wma" | "audio/x-pn-realaudio" | "application/x-shockwave-flash" => ContentKind::Unsupported,
        m if m.starts_with("video/") => ContentKind::Unsupported,
        m if m.starts_with("text/") || m.starts_with("image/") => ContentKind::NotStation,
        "application/json" | "application/xml" | "application/pdf" | "application/zip" => ContentKind::NotStation,
        _ => ContentKind::Unknown,
    }
}

/// Whether playlist text is an HLS manifest rather than a plain station list.
pub fn is_hls(body: &str) -> bool {
    body.lines().any(|line| {
        let line = line.trim();
        line.starts_with("#EXT-X-TARGETDURATION")
            || line.starts_with("#EXT-X-STREAM-INF")
            || line.starts_with("#EXT-X-MEDIA-SEQUENCE")
            || line.starts_with("#EXT-X-MAP:")
            || line.starts_with("#EXT-X-KEY:")
    })
}

/// A candidate stream URL extracted from a `.m3u` or `.pls` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub url: String,
    pub title: String,
}

fn resolve_entry(raw: &str, base: &Url) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > MAX_LINK {
        return None;
    }
    if raw.chars().any(bad_char) {
        return None;
    }
    let joined = if raw.contains("://") {
        raw.to_string()
    } else {
        base.join(raw).ok()?.into()
    };
    check_station_url(&joined).ok()
}

/// Parses an `.m3u` or `.m3u8` station list into validated candidates.
pub fn parse_m3u(text: &str, base: &Url) -> Result<Vec<Candidate>> {
    if is_hls(text) {
        return Err(RadioError::UnsupportedFormat);
    }
    let mut out = Vec::new();
    let mut pending_title = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            pending_title = rest
                .split_once(',')
                .map(|(_, title)| plain(title.trim(), MAX_TEXT))
                .unwrap_or_default();
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(url) = resolve_entry(line, base) {
            out.push(Candidate { url, title: std::mem::take(&mut pending_title) });
            if out.len() >= MAX_PLAYLIST_ENTRIES {
                break;
            }
        } else {
            pending_title.clear();
        }
    }
    if out.is_empty() {
        return Err(RadioError::NotStation);
    }
    Ok(out)
}

/// Parses a `.pls` station list into validated candidates ordered by index.
pub fn parse_pls(text: &str, base: &Url) -> Result<Vec<Candidate>> {
    let mut files: std::collections::BTreeMap<usize, String> = std::collections::BTreeMap::new();
    let mut titles: std::collections::BTreeMap<usize, String> = std::collections::BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let key_lower = key.trim().to_ascii_lowercase();
        if let Some(num) = key_lower.strip_prefix("file").and_then(|n| n.parse::<usize>().ok()) {
            if files.len() < MAX_PLAYLIST_ENTRIES * 2 {
                files.insert(num, value.trim().to_string());
            }
        } else if let Some(num) = key_lower.strip_prefix("title").and_then(|n| n.parse::<usize>().ok()) {
            if titles.len() < MAX_PLAYLIST_ENTRIES * 2 {
                titles.insert(num, plain(value.trim(), MAX_TEXT));
            }
        }
    }
    let mut out = Vec::new();
    for (num, raw) in files {
        if let Some(url) = resolve_entry(&raw, base) {
            let title = titles.remove(&num).unwrap_or_default();
            out.push(Candidate { url, title });
            if out.len() >= MAX_PLAYLIST_ENTRIES {
                break;
            }
        }
    }
    if out.is_empty() {
        return Err(RadioError::NotStation);
    }
    Ok(out)
}

/// Parses playlist text as `.pls` or `.m3u` based on URL extension, content type, or body header.
pub fn parse_playlist(url: &str, content_type: &str, body: &str) -> Result<Vec<Candidate>> {
    let base = Url::parse(url).map_err(|_| RadioError::BadUrl)?;
    let path = base.path().to_ascii_lowercase();
    let mime = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let is_pls = path.ends_with(".pls")
        || matches!(mime.as_str(), "audio/x-scpls" | "application/pls+xml")
        || body.trim_start().to_ascii_lowercase().starts_with("[playlist]");
    if is_pls { parse_pls(body, &base) } else { parse_m3u(body, &base) }
}

/// Maps a low-level network or decoder error message to a single user-facing sentence.
pub fn classify_error(raw: &str) -> RadioError {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("disabled in settings") || lower.contains("offline") {
        RadioError::Offline
    } else if lower.contains("401") || lower.contains("403") || lower.contains("forbidden") || lower.contains("unauthorized") {
        RadioError::Refused
    } else if lower.contains("404") || lower.contains("410") || lower.contains("not found") {
        RadioError::NotFound
    } else if lower.contains("timed out") || lower.contains("timeout") || lower.contains("went quiet") {
        RadioError::Timeout
    } else if lower.contains("no audio") || lower.contains("not audio") || lower.contains("text/html") || lower.contains("html") {
        RadioError::NotStation
    } else if lower.contains("encrypted hls") {
        RadioError::HlsEncrypted
    } else if lower.contains("fragmented mp4") {
        RadioError::HlsFmp4
    } else if lower.contains("415") || lower.contains("unsupported") || lower.contains("codec") || lower.contains("decode") || lower.contains("format") {
        RadioError::UnsupportedFormat
    } else {
        // DNS, refused, reset, EOF, socket and any other transport failure.
        RadioError::NoNetwork
    }
}

/// Reconnect backoff state machine for a live radio stream.
#[derive(Clone, Debug, Default)]
pub struct Reconnect {
    pub attempts: u8,
    pub next_at: Option<Instant>,
    pub user_stopped: bool,
    pub exhausted: bool,
}

impl Reconnect {
    pub fn reset(&mut self) {
        *self = Reconnect::default();
    }

    pub fn on_user_stop(&mut self) {
        self.user_stopped = true;
        self.next_at = None;
    }

    /// Called when an active stream fails or ends unexpectedly.
    /// Returns `Some(attempt_number)` (1..=MAX_RETRIES) if a retry was scheduled, or `None` if exhausted/stopped.
    pub fn on_drop(&mut self, now: Instant) -> Option<u8> {
        if self.user_stopped || self.next_at.is_some() {
            return None;
        }
        if self.attempts >= MAX_RETRIES {
            self.exhausted = true;
            return None;
        }
        let delay = RETRY_DELAYS[usize::from(self.attempts).min(RETRY_DELAYS.len() - 1)];
        self.attempts += 1;
        self.next_at = Some(now + delay);
        Some(self.attempts)
    }

    /// True once when a scheduled retry is ready to run.
    pub fn take_due(&mut self, now: Instant) -> bool {
        if self.next_at.is_some_and(|at| now >= at) {
            self.next_at = None;
            return true;
        }
        false
    }
}

/// Formats `(title, subtitle)` for the player bar while a radio station is active.
pub fn format_now_playing(station_name: &str, stream_title: &str, url: &str) -> (String, String) {
    let station = plain(station_name.trim(), MAX_TEXT);
    let station = if station.is_empty() { station_host(url) } else { station };
    let song = plain(stream_title.trim(), MAX_TEXT);
    if song.is_empty() || song == url || song == station || song.starts_with("http://") || song.starts_with("https://") {
        (station, chilpa_chiltuipa_lang::t("Live radio"))
    } else {
        (song, station)
    }
}

/// Result of resolving a station address (direct stream or `.m3u` / `.pls` list).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub url: String,
    pub name: String,
    pub content_type: String,
    /// The station and every hop up to its stream are inside the listener's own network, so the stream may be too.
    pub private: bool,
}

pub(crate) fn is_loopback_http(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else { return false };
    if parsed.scheme() != "http" {
        return false;
    }
    parsed.host_str().is_some_and(host_is_loopback_name)
}

fn host_is_loopback_name(host: &str) -> bool {
    let bare = bare_host(host);
    if bare == "localhost" || bare.ends_with(".localhost") {
        return true;
    }
    parse_ip(&bare).is_some_and(ip_is_loopback)
}

pub(crate) fn bare_host(host: &str) -> String {
    host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase()
}

pub(crate) fn parse_ip(bare: &str) -> Option<IpAddr> {
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Some(unmap(ip));
    }
    None
}

fn unmap(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
        other => other,
    }
}

fn ip_is_loopback(ip: IpAddr) -> bool {
    match unmap(ip) {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

fn ipv4_blocked(v4: Ipv4Addr) -> bool {
    // 100.64.0.0/10 is shared address space (RFC 6598), used as an inside network.
    let shared = v4.octets()[0] == 100 && v4.octets()[1] & 0xc0 == 64;
    shared || v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified() || v4.is_broadcast()
}

fn ipv6_blocked(v6: Ipv6Addr) -> bool {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return ipv4_blocked(v4);
    }
    let segs = v6.segments();
    let octets = v6.octets();
    // NAT64 well-known prefix (64:ff9b::/96, RFC 6052) carries an IPv4 address in the last 32 bits.
    if segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2..6] == [0, 0, 0, 0] {
        return ipv4_blocked(Ipv4Addr::new(octets[12], octets[13], octets[14], octets[15]));
    }
    // NAT64 local-use prefix (64:ff9b:1::/48, RFC 8215) is inside the local network.
    if segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001 {
        return true;
    }
    // 6to4 (2002::/16, RFC 3056) embeds an IPv4 address in bits 16..48.
    if segs[0] == 0x2002 {
        return ipv4_blocked(Ipv4Addr::new(octets[2], octets[3], octets[4], octets[5]));
    }
    // IPv4-compatible (::/96, RFC 4291, deprecated) carries an IPv4 address too; `::` and `::1` are in this range.
    if segs[..6] == [0; 6] {
        return v6.is_unspecified() || v6.is_loopback() || ipv4_blocked(Ipv4Addr::new(octets[12], octets[13], octets[14], octets[15]));
    }
    let first = segs[0];
    // Link-local (fe80::/10), deprecated site-local (fec0::/10), and ULA (fc00::/7).
    (first & 0xffc0) == 0xfe80
        || (first & 0xffc0) == 0xfec0
        || (first & 0xfe00) == 0xfc00
}

pub(crate) fn ip_blocked(ip: IpAddr) -> bool {
    match unmap(ip) {
        IpAddr::V4(v4) => ipv4_blocked(v4),
        IpAddr::V6(v6) => ipv6_blocked(v6),
    }
}

pub(crate) fn name_blocked(bare: &str) -> bool {
    bare == "localhost" || bare.ends_with(".localhost") || bare.ends_with(".local")
}

pub(crate) fn refused_service(bare: &str) -> bool {
    bare == "api.chilpa.app" || bare.ends_with(".api.chilpa.app") || bare == "lyrics.chilpa.app" || bare.ends_with(".lyrics.chilpa.app")
}

fn url_is_refused_service(url: &str) -> bool {
    Url::parse(url.trim())
        .ok()
        .and_then(|u| u.host_str().map(bare_host))
        .is_some_and(|bare| refused_service(&bare))
}

#[cfg(test)]
thread_local! {
    static DNS_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn note_dns_lookup() {
    DNS_LOOKUPS.with(|c| c.set(c.get() + 1));
}

#[cfg(test)]
pub(crate) fn count_dns_lookups<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = DNS_LOOKUPS.with(|c| c.get());
    let res = f();
    let after = DNS_LOOKUPS.with(|c| c.get());
    (res, after - before)
}

/// True when the host is literally a loopback, private, link-local,
/// unspecified address or `.localhost`/`.local` name, with no DNS lookup.
pub(crate) fn is_literal_private_host(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else { return true };
    let Some(host) = parsed.host_str() else { return true };
    let bare = bare_host(host);
    if name_blocked(&bare) {
        return true;
    }
    parse_ip(&bare).is_some_and(ip_blocked)
}

/// Text-only private/service guard for parsing saved lists, remembered
/// stations, and logo URLs without performing DNS lookups.
pub(crate) fn candidate_allowed_text(endpoint: &str, candidate_url: &str) -> bool {
    !url_is_refused_service(endpoint)
        && !url_is_refused_service(candidate_url)
        && (is_literal_private_host(endpoint) || !is_literal_private_host(candidate_url))
}

/// True when the host is loopback, private, link-local, unspecified, or a
/// name that resolves to any of those. A name that does not resolve is not
/// treated as private: the later connect fails on its own.
pub fn is_local_or_private_host(url: &str) -> bool {
    is_local_or_private_host_with(url, net::system_lookup)
}

pub(crate) fn is_local_or_private_host_with<F>(url: &str, lookup: F) -> bool
where
    F: FnOnce(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
{
    let Ok(parsed) = Url::parse(url) else { return true };
    let Some(host) = parsed.host_str() else { return true };
    let bare = bare_host(host);
    if name_blocked(&bare) {
        return true;
    }
    if let Some(ip) = parse_ip(&bare) {
        return ip_blocked(ip);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    let Ok(addrs) = lookup(&bare, port) else { return false };
    addrs.into_iter().any(|addr| ip_blocked(addr.ip()))
}

pub(crate) fn candidate_allowed_with<F>(playlist_url: &str, candidate_url: &str, mut lookup: F) -> bool
where
    F: FnMut(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
{
    !url_is_refused_service(playlist_url)
        && !url_is_refused_service(candidate_url)
        && (is_local_or_private_host_with(playlist_url, &mut lookup)
            || !is_local_or_private_host_with(candidate_url, &mut lookup))
}

/// Blocks playlist redirects from a public station list to loopback/LAN addresses (SSRF guard)
/// and always refuses Chilpa's own online services.
pub fn candidate_allowed(playlist_url: &str, candidate_url: &str) -> bool {
    candidate_allowed_with(playlist_url, candidate_url, net::system_lookup)
}

pub(crate) const MAX_HOPS: usize = 5;

pub(crate) fn hop_allowed(origin: &str, hop: &str) -> bool {
    check_station_url(origin).is_ok() && check_station_url(hop).is_ok() && candidate_allowed(origin, hop)
}

/// Follows redirects of `url` with the private-host rule on every hop.
/// Returns the final address the player should open.
pub fn final_play_url(origin: &str, url: &str) -> Result<String> {
    if !hop_allowed(origin, url) {
        return Err(RadioError::Refused);
    }
    net::check_final_url(origin, url)
}

pub(crate) fn status_error(status: u16) -> RadioError {
    match status {
        401 | 403 => RadioError::Refused,
        404 | 410 => RadioError::NotFound,
        _ => RadioError::NoNetwork,
    }
}

/// Classifies the content type and ICY name from an already-opened response.
fn inspect_response(headers: &std::collections::BTreeMap<String, String>) -> Result<(ContentKind, String, String)> {
    let ct = headers.get("content-type").cloned().unwrap_or_default();
    let name = headers
        .get("icy-name")
        .map(|n| plain(n.trim(), MAX_TEXT))
        .unwrap_or_default();
    match classify_content_type(&ct) {
        ContentKind::NotStation => Err(RadioError::NotStation),
        ContentKind::Unsupported => Err(RadioError::UnsupportedFormat),
        other => Ok((other, ct, name)),
    }
}

/// Validates and resolves a radio address (direct stream or `.m3u` / `.pls` list) to the
/// first stream address that answers.
pub fn resolve_address(raw: &str, hint_name: &str) -> Result<Resolved> {
    resolve_address_again(raw, hint_name, &mut false)
}

/// [`resolve_address`] for a station that is joined again. `public` true: it was public before and may not be a
/// private one now. It is set when the station turns out to be public, also when it then fails.
pub fn resolve_address_again(raw: &str, hint_name: &str, public: &mut bool) -> Result<Resolved> {
    resolve_with(raw, hint_name, public, None, |url, public| {
        let opts = net::RequestOptions { accept: "*/*", icy_metadata: false, body_read_timeout: Some(PROBE_TIMEOUT), stop: None, active_socket: None };
        net::follow_redirects(url, public, &opts)
    })
}

/// [`resolve_address_again`] with a [`ResolveCancel`] handle so a stop aborts in-flight playlist and variant fetches.
pub fn resolve_address_stoppable(raw: &str, hint_name: &str, public: &mut bool, cancel: &ResolveCancel) -> Result<Resolved> {
    let (stop, socket) = (cancel.stop_flag(), cancel.active_socket());
    resolve_with(raw, hint_name, public, Some(stop), |url, public| {
        let opts = net::RequestOptions { accept: "*/*", icy_metadata: false, body_read_timeout: Some(Duration::from_millis(250)), stop: Some(stop), active_socket: Some(socket) };
        net::follow_redirects(url, public, &opts)
    })
}

fn resolve_with<G>(raw: &str, hint_name: &str, public: &mut bool, stop: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>, mut get: G) -> Result<Resolved>
where
    G: FnMut(&str, &mut bool) -> Result<net::OpenResponse>,
{
    let url = check_station_url(raw)?;
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let hint = plain(hint_name.trim(), MAX_TEXT);
    let reply = get(&url, public)?;
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
    let (kind, ct, icy_name) = inspect_response(&reply.headers)?;
    if is_playlist_url(&reply.final_url) || kind == ContentKind::Playlist {
        let bytes = net::read_bounded_body_stop(reply.body, MAX_HLS_PLAYLIST_BYTES, hls::PLAYLIST_TIMEOUT, stop, RadioError::NotStation)?;
        let body = String::from_utf8_lossy(&bytes);
        if is_hls(&body) {
            let (media_url, _, media_private) = hls_stream::fetch_media_playlist_with(
                &reply.final_url,
                &body,
                reply.private,
                public,
                |u, p| hls_stream::fetch_playlist_via(u, p, stop, &mut get),
            )?;
            let name = if !hint.is_empty() { hint } else if !icy_name.is_empty() { icy_name } else { station_host(&media_url) };
            return Ok(Resolved { url: media_url, name, content_type: "application/vnd.apple.mpegurl".into(), private: media_private });
        }
        if bytes.len() > MAX_PLAYLIST_BYTES {
            return Err(RadioError::NotStation);
        }
        let candidates = parse_playlist(&reply.final_url, &ct, &body)?;
        return pick_first_working(reply.private && !*public, &candidates, &hint, stop, get);
    }
    // Live audio or unknown stream: inspect headers only and drop the unread body immediately.
    drop(reply.body);
    let name = if !hint.is_empty() {
        hint
    } else if !icy_name.is_empty() {
        icy_name
    } else {
        station_host(&reply.final_url)
    };
    Ok(Resolved { url: reply.final_url, name, content_type: ct, private: reply.private })
}

/// Total wall-clock limit for resolving a playlist across all candidate entries.
const PLAYLIST_TOTAL_TIMEOUT: Duration = Duration::from_secs(30);

/// `inside`: the list itself came from the listener's own network, so its entries may be there too.
fn pick_first_working<G>(inside: bool, candidates: &[Candidate], hint: &str, stop: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>, get: G) -> Result<Resolved>
where
    G: FnMut(&str, &mut bool) -> Result<net::OpenResponse>,
{
    pick_first_working_within(PLAYLIST_TOTAL_TIMEOUT, inside, candidates, hint, stop, get)
}

fn pick_first_working_within<G>(limit: Duration, inside: bool, candidates: &[Candidate], hint: &str, stop: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>, mut get: G) -> Result<Resolved>
where
    G: FnMut(&str, &mut bool) -> Result<net::OpenResponse>,
{
    let deadline = Instant::now() + limit;
    let mut last_err = RadioError::NotStation;
    for candidate in candidates {
        if stop.is_some_and(|s| s.load(std::sync::atomic::Ordering::Acquire)) || Instant::now() >= deadline {
            return Err(RadioError::Timeout);
        }
        if check_station_url(&candidate.url).is_err() {
            last_err = RadioError::Refused;
            continue;
        }
        let reply = match get(&candidate.url, &mut !inside) {
            Ok(reply) => reply,
            Err(err) => {
                last_err = err;
                continue;
            }
        };
        if !(200..300).contains(&reply.status) {
            last_err = status_error(reply.status);
            continue;
        }
        match inspect_response(&reply.headers) {
            Ok((kind, _, icy_name)) if kind == ContentKind::Playlist || (kind == ContentKind::Unknown && is_playlist_url(&reply.final_url)) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(RadioError::Timeout);
                }
                let bytes = match net::read_bounded_body_stop(reply.body, MAX_HLS_PLAYLIST_BYTES, hls::PLAYLIST_TIMEOUT.min(left), stop, RadioError::NotStation) {
                    Ok(bytes) => bytes,
                    Err(err) => { last_err = err; continue; }
                };
                let body = String::from_utf8_lossy(&bytes);
                if is_hls(&body) {
                    let mut cand_public = !inside;
                    match hls_stream::fetch_media_playlist_with(&reply.final_url, &body, reply.private, &mut cand_public, |u, p| hls_stream::fetch_playlist_via(u, p, stop, &mut get)) {
                        Ok((media_url, _, media_private)) => {
                            let name = if !hint.is_empty() { hint.to_string() } else if !icy_name.is_empty() { icy_name } else if !candidate.title.is_empty() { candidate.title.clone() } else { station_host(&media_url) };
                            return Ok(Resolved { url: media_url, name, content_type: "application/vnd.apple.mpegurl".into(), private: media_private });
                        }
                        Err(err) => { last_err = err; continue; }
                    }
                }
                last_err = RadioError::NotStation;
            }
            Ok((ContentKind::Audio | ContentKind::Unknown, ct, icy_name)) => {
                drop(reply.body);
                let name = if !hint.is_empty() {
                    hint.to_string()
                } else if !icy_name.is_empty() {
                    icy_name
                } else if !candidate.title.is_empty() {
                    candidate.title.clone()
                } else {
                    station_host(&reply.final_url)
                };
                return Ok(Resolved { url: reply.final_url, name, content_type: ct, private: reply.private });
            }
            Ok((ContentKind::Unsupported, _, _)) => last_err = RadioError::UnsupportedFormat,
            Ok((ContentKind::NotStation | ContentKind::Playlist, _, _)) => last_err = RadioError::NotStation,
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

/// Query parameters for searching the open radio directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectoryQuery {
    pub name: String,
    pub country: String,
    pub genre: String,
}

impl DirectoryQuery {
    pub fn is_empty(&self) -> bool {
        self.name.trim().is_empty() && self.country.trim().is_empty() && self.genre.trim().is_empty()
    }

    pub fn summary(&self) -> String {
        [
            (!self.name.trim().is_empty()).then(|| self.name.trim().to_string()),
            (!self.country.trim().is_empty()).then(|| chilpa_chiltuipa_lang::t_args("country: {}", &[self.country.trim()])),
            (!self.genre.trim().is_empty()).then(|| chilpa_chiltuipa_lang::t_args("kind: {}", &[self.genre.trim()])),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// The directory endpoint URL: `CHILTUIPA_RADIO_DIRECTORY` when valid, else Radio Browser.
pub fn directory_endpoint() -> String {
    if let Ok(raw) = std::env::var(DIRECTORY_ENV) {
        let trimmed = raw.trim();
        if (trimmed.starts_with("https://") || is_loopback_http(trimmed))
            && !url_is_refused_service(trimmed)
            && check_station_url(trimmed).is_ok()
        {
            return trimmed.to_string();
        }
    }
    DIRECTORY_URL.to_string()
}

/// The host name shown in the line that tells who is asked during directory search.
pub fn directory_host() -> String {
    station_host(&directory_endpoint())
}

/// Capital on each word of a country name, keeping spaces and hyphens.
fn title_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = true;
    for c in text.chars() {
        if c.is_whitespace() || c == '-' {
            start = true;
            out.push(c);
        } else if start {
            out.extend(c.to_uppercase());
            start = false;
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// Appends a normalised `country` or `countrycode` query parameter for Radio Browser.
fn append_country(pairs: &mut url::form_urlencoded::Serializer<'_, url::UrlQuery<'_>>, country: &str) {
    match country.to_ascii_lowercase().as_str() {
        "usa" | "u.s.a." => { pairs.append_pair("countrycode", "US"); }
        "uk" | "u.k." => { pairs.append_pair("countrycode", "GB"); }
        "uae" => { pairs.append_pair("countrycode", "AE"); }
        "us virgin islands" => { pairs.append_pair("country", "US Virgin Islands"); }
        _ if country.len() == 2 && country.bytes().all(|b| b.is_ascii_alphabetic()) => {
            pairs.append_pair("countrycode", &country.to_ascii_uppercase());
        }
        _ => { pairs.append_pair("country", &title_words(country)); }
    }
}

/// Builds the full Radio Browser search URL from `endpoint` and `query`.
pub fn build_search_url(endpoint: &str, query: &DirectoryQuery) -> Result<String> {
    if query.is_empty() {
        return Err(RadioError::EmptyQuery);
    }
    let checked = check_station_url(endpoint)?;
    let mut url = Url::parse(&checked).map_err(|_| RadioError::SearchFailed)?;
    if url.scheme() != "https" && !is_loopback_http(&checked) {
        return Err(RadioError::BadScheme);
    }
    {
        let mut pairs = url.query_pairs_mut();
        let name = plain(query.name.trim(), MAX_QUERY_FIELD);
        let country = plain(query.country.trim(), MAX_QUERY_FIELD);
        let genre = plain(query.genre.trim(), MAX_QUERY_FIELD);
        if !name.is_empty() {
            pairs.append_pair("name", &name);
        }
        if !country.is_empty() {
            append_country(&mut pairs, &country);
        }
        if !genre.is_empty() {
            pairs.append_pair("tag", &genre.to_lowercase());
        }
        pairs.append_pair("hidebroken", "true");
        pairs.append_pair("order", "votes");
        pairs.append_pair("reverse", "true");
        pairs.append_pair("limit", &MAX_SEARCH_RESULTS.to_string());
    }
    Ok(url.into())
}

/// Directory search results together with how many stations were left out
/// because they use FLV or have no playable audio codec.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub stations: Vec<Station>,
    pub skipped: usize,
}

/// Parses a Radio Browser JSON response into validated `Station` entries,
/// dropping loopback/private/link-local hosts as for the public directory.
pub fn parse_directory_results(body: &[u8]) -> Result<Vec<Station>> {
    parse_directory_results_for(DIRECTORY_URL, body)
}

/// Parses a Radio Browser JSON response from `endpoint`, dropping loopback/private/link-local
/// stations when `endpoint` is public, plus FLV and unplayable codecs. The stations of a public `endpoint` are
/// marked [`Station::public`], so the same rule holds each time one is played.
pub fn parse_directory_results_for(endpoint: &str, body: &[u8]) -> Result<Vec<Station>> {
    Ok(parse_directory_results_with_skipped(endpoint, body)?.stations)
}

/// Parses a Radio Browser JSON response from `endpoint`, returning playable stations
/// and the count left out for FLV or missing/unplayable audio codec.
pub fn parse_directory_results_with_skipped(endpoint: &str, body: &[u8]) -> Result<SearchResults> {
    parse_directory_results_with_lookup(endpoint, body, net::system_lookup)
}

pub(crate) fn parse_directory_results_with_lookup<F>(endpoint: &str, body: &[u8], mut lookup: F) -> Result<SearchResults>
where
    F: FnMut(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
{
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| RadioError::SearchFailed)?;
    let list = value.as_array().ok_or(RadioError::SearchFailed)?;
    let mut stations = Vec::new();
    let mut skipped = 0usize;
    let endpoint_refused = url_is_refused_service(endpoint);
    let mut endpoint_private: Option<bool> = None;
    for entry in list.iter().take(MAX_SEARCH_RESULTS * 4) {
        let raw_url = entry
            .get("url_resolved")
            .and_then(serde_json::Value::as_str)
            .filter(|u| !u.trim().is_empty())
            .or_else(|| entry.get("url").and_then(serde_json::Value::as_str));
        let Some(raw_url) = raw_url else { continue };
        let name = entry.get("name").and_then(serde_json::Value::as_str).unwrap_or_default();
        let country = entry.get("country").and_then(serde_json::Value::as_str).unwrap_or_default();
        let genre = entry
            .get("tags")
            .and_then(serde_json::Value::as_str)
            .map(|tags| tags.split(',').take(3).map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        let favicon = entry.get("favicon").and_then(serde_json::Value::as_str).unwrap_or_default();
        let Ok(station) = Station::with_logo(name, raw_url, country, &genre, endpoint, favicon) else { continue };
        let allowed = !endpoint_refused && !url_is_refused_service(&station.url) && {
            let ep_private = *endpoint_private
                .get_or_insert_with(|| is_local_or_private_host_with(endpoint, &mut lookup));
            ep_private || !is_local_or_private_host_with(&station.url, &mut lookup)
        };
        if !allowed {
            continue;
        }
        let hls = hls::entry_is_hls(entry, &station.url);
        let codec = entry.get("codec").and_then(serde_json::Value::as_str);
        if !hls::directory_codec_playable(codec, hls, &station.url) {
            skipped += 1;
            continue;
        }
        if stations.len() < MAX_SEARCH_RESULTS {
            stations.push(Station { public: endpoint_private == Some(false), ..station });
        }
    }
    Ok(SearchResults { stations, skipped })
}

/// Searches the open radio directory once, only when the listener asks.
pub fn search_directory(query: &DirectoryQuery) -> Result<Vec<Station>> {
    Ok(search_directory_with_skipped(query)?.stations)
}

/// Searches the open radio directory once, returning playable stations and how many were left out.
pub fn search_directory_with_skipped(query: &DirectoryQuery) -> Result<SearchResults> {
    search_directory_at_with_skipped(&directory_endpoint(), query)
}

/// Searches `endpoint` once with `query`.
pub fn search_directory_at(endpoint: &str, query: &DirectoryQuery) -> Result<Vec<Station>> {
    Ok(search_directory_at_with_skipped(endpoint, query)?.stations)
}

/// Searches `endpoint` once with `query`, returning playable stations and how many were left out.
pub fn search_directory_at_with_skipped(endpoint: &str, query: &DirectoryQuery) -> Result<SearchResults> {
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let url = build_search_url(endpoint, query)?;
    let opts = net::RequestOptions {
        accept: "application/json",
        icy_metadata: false,
        body_read_timeout: Some(PROBE_TIMEOUT),
        stop: None,
        active_socket: None,
    };
    let reply = net::follow_redirects(&url, &mut false, &opts).map_err(|_| RadioError::SearchFailed)?;
    if !(200..300).contains(&reply.status) {
        return Err(RadioError::SearchFailed);
    }
    let bytes = net::read_bounded_body(reply.body, MAX_SEARCH_BYTES, PROBE_TIMEOUT, RadioError::SearchFailed)
        .map_err(|_| RadioError::SearchFailed)?;
    parse_directory_results_with_skipped(endpoint, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_validation_accepts_http_and_https_and_rejects_bad_input() {
        assert!(check_station_url("https://stream.example/live.mp3").is_ok());
        assert!(check_station_url("http://radio.example:8000/stream").is_ok());
        assert_eq!(check_station_url(""), Err(RadioError::Empty));
        assert_eq!(check_station_url("ftp://radio.example/stream"), Err(RadioError::BadScheme));
        assert_eq!(check_station_url("file:///etc/passwd"), Err(RadioError::BadScheme));
        assert_eq!(check_station_url("https://user:secret@radio.example/live"), Err(RadioError::HasCredentials));
        assert_eq!(check_station_url("http://radio.example/\nX-Evil: 1"), Err(RadioError::BadChars));
        assert_eq!(check_station_url("https://radio.example/a\u{202e}b"), Err(RadioError::BadChars));
        assert_eq!(check_station_url(&format!("https://radio.example/{}", "a".repeat(MAX_LINK))), Err(RadioError::TooLong));
        assert_eq!(check_station_url("not a url"), Err(RadioError::BadUrl));
    }

    #[test]
    fn redact_url_strips_credentials_and_query() {
        let raw = "https://alice:hunter2@radio.example:8443/live?token=secret123";
        let redacted = redact_url(raw);
        assert_eq!(redacted, "https://radio.example");
        assert!(!redacted.contains("alice") && !redacted.contains("hunter2") && !redacted.contains("secret123"));
    }

    #[test]
    fn m3u_and_pls_parsers_handle_relative_urls_and_reject_hls() {
        let base = Url::parse("https://radio.example/lists/station.m3u").unwrap();
        let m3u = "#EXTM3U\n#EXTINF:-1,Example FM\n/stream/one.mp3\nhttps://user:pw@bad/stream\nhttps://backup.example/two.ogg\n";
        let parsed = parse_m3u(m3u, &base).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], Candidate { url: "https://radio.example/stream/one.mp3".into(), title: "Example FM".into() });
        assert_eq!(parsed[1].url, "https://backup.example/two.ogg");

        let hls = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nseg0.ts\n";
        assert_eq!(parse_m3u(hls, &base), Err(RadioError::UnsupportedFormat));

        let pls = "[playlist]\nFile2=http://two.example/live\nTitle2=Two FM\nFile1=https://one.example/live\nTitle1=One\u{1b}[31m FM\nNumberOfEntries=2\n";
        let parsed = parse_pls(pls, &base).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].url, "https://one.example/live");
        assert_eq!(parsed[0].title, "One[31m FM");
        assert_eq!(parsed[1].url, "http://two.example/live");
    }

    #[test]
    fn stations_round_trip_reorder_rename_and_drop_bad_entries() {
        let mut s = Stations::default();
        assert!(s.add(Station::new("Jazz", "https://jazz.example/live", "US", "jazz").unwrap()).unwrap());
        assert!(s.add(Station::new("News", "https://news.example/live", "UK", "news").unwrap()).unwrap());
        assert!(!s.add(Station::new("Jazz FM", "https://jazz.example/live", "", "").unwrap()).unwrap());
        assert_eq!(s.items[0].name, "Jazz FM");
        assert!(s.rename(1, "World News"));
        assert!(s.move_item(0, 1));
        assert_eq!(s.items[0].name, "World News");
        let parsed = Stations::parse(&s.to_json());
        assert_eq!(parsed, s);
        let messy = r#"{"version":1,"stations":[{"name":"Ok","url":"https://ok.example/a"},{"name":"Bad","url":"https://u:p@bad/a"},{"name":"Local","url":"file:///x"}]}"#;
        assert_eq!(Stations::parse(messy).items.len(), 1);
    }

    #[test]
    fn a_change_keeps_what_another_window_saved_and_never_writes_over_a_file_it_cannot_read() {
        let folder = std::env::temp_dir().join(format!("chilpa-radio-change-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join("stations.json");
        let station = |n: &str| Station::new(n, &format!("https://{n}.example/live"), "", "").unwrap();
        let (mut one, mut two) = (Stations::default(), Stations::default());
        assert_eq!(Stations::read_from(&path), Ok(None));
        assert_eq!(one.change(&path, |s| s.add(station("a"))), Ok(true));
        assert_eq!(two.change(&path, |s| s.add(station("b"))), Ok(true));
        assert_eq!(one.change(&path, |s| s.add(station("c"))), Ok(true));
        let names = |s: &Stations| s.items.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&Stations::load_from(&path)), ["a", "b", "c"]);
        assert_eq!(names(&one), ["a", "b", "c"]);
        for broken in ["", "{\"stations\": [", "[]", "{\"stations\": 1}"] {
            std::fs::write(&path, broken).unwrap();
            assert_eq!(one.change(&path, |s| s.add(station("d"))), Err(RadioError::ListUnreadable), "{broken}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
            assert_eq!(names(&one), ["a", "b", "c"], "nothing changed in the window either");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn reconnect_schedules_three_retries_then_exhausts() {
        let mut r = Reconnect::default();
        let t0 = Instant::now();
        assert_eq!(r.on_drop(t0), Some(1));
        assert!(!r.take_due(t0 + Duration::from_secs(1)));
        assert!(r.take_due(t0 + Duration::from_secs(2)));
        assert_eq!(r.on_drop(t0 + Duration::from_secs(3)), Some(2));
        assert!(r.take_due(t0 + Duration::from_secs(7)));
        assert_eq!(r.on_drop(t0 + Duration::from_secs(8)), Some(3));
        assert!(r.take_due(t0 + Duration::from_secs(16)));
        assert_eq!(r.on_drop(t0 + Duration::from_secs(17)), None);
        assert!(r.exhausted);
    }

    #[test]
    fn directory_search_url_and_results_are_sanitised() {
        let q = DirectoryQuery { name: "groove".into(), country: "US".into(), genre: "ambient".into() };
        let url = build_search_url("https://de1.api.radio-browser.info/json/stations/search", &q).unwrap();
        assert!(url.contains("name=groove") && url.contains("countrycode=US") && !url.contains("country=") && url.contains("tag=ambient"), "{url}");
        let json = br#"[
            {"name":"Groove \u001b[31mFM","url_resolved":"https://g.example/live","country":"US","tags":"ambient, chill, electronic, extra","favicon":"https://g.example/logo.png"},
            {"name":"Creds","url_resolved":"https://a:b@g.example/live","country":"US","tags":"ambient"},
            {"name":"File","url":"file:///etc/passwd","country":"US","tags":"ambient"}
        ]"#;
        let rows = parse_directory_results(json).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Groove [31mFM");
        assert_eq!(rows[0].genre, "ambient, chill, electronic");
        assert_eq!(rows[0].logo, "https://g.example/logo.png");
    }

    #[test]
    fn directory_search_url_normalises_country_and_kind_case() {
        let base = "https://de1.api.radio-browser.info/json/stations/search";
        let q = DirectoryQuery {
            name: "Seoul Beat".into(),
            country: "the republic of korea".into(),
            genre: "Jazz".into(),
        };
        let url = build_search_url(base, &q).unwrap();
        let parsed = Url::parse(&url).unwrap();
        let pairs: std::collections::BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("name").map(String::as_str), Some("Seoul Beat"));
        assert_eq!(pairs.get("country").map(String::as_str), Some("The Republic Of Korea"));
        assert!(!pairs.contains_key("countrycode"));
        assert_eq!(pairs.get("tag").map(String::as_str), Some("jazz"));

        let upper = DirectoryQuery { name: String::new(), country: "KOREA".into(), genre: "CLASSIC ROCK".into() };
        let parsed = Url::parse(&build_search_url(base, &upper).unwrap()).unwrap();
        let pairs: std::collections::BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("country").map(String::as_str), Some("Korea"));
        assert_eq!(pairs.get("tag").map(String::as_str), Some("classic rock"));

        let hyphen = DirectoryQuery { name: String::new(), country: "timor-leste".into(), genre: "Lo-Fi".into() };
        let parsed = Url::parse(&build_search_url(base, &hyphen).unwrap()).unwrap();
        let pairs: std::collections::BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("country").map(String::as_str), Some("Timor-Leste"));
        assert_eq!(pairs.get("tag").map(String::as_str), Some("lo-fi"));

        let code = DirectoryQuery { name: String::new(), country: "kr".into(), genre: String::new() };
        let parsed = Url::parse(&build_search_url(base, &code).unwrap()).unwrap();
        let pairs: std::collections::BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("countrycode").map(String::as_str), Some("KR"));
        assert!(!pairs.contains_key("country"));

        // US Virgin Islands keeps uppercase "US" in any spelling.
        let expected_vi = build_search_url(base, &DirectoryQuery { name: String::new(), country: "US Virgin Islands".into(), genre: String::new() }).unwrap();
        for variant in ["us virgin islands", "US VIRGIN ISLANDS", "uS vIrGiN iSlAnDs"] {
            let url = build_search_url(base, &DirectoryQuery { name: String::new(), country: variant.into(), genre: String::new() }).unwrap();
            assert_eq!(url, expected_vi, "{variant}");
            assert!(url.contains("country=US+Virgin+Islands") && !url.contains("countrycode="), "{url}");
        }

        // Common short country names map to countrycode in any case.
        for (expected_code, variants) in [
            ("US", ["usa", "USA", "Usa", "u.s.a.", "U.S.A.", "U.s.a."].as_slice()),
            ("GB", ["uk", "UK", "Uk", "u.k.", "U.K.", "U.k."].as_slice()),
            ("AE", ["uae", "UAE", "Uae"].as_slice()),
        ] {
            let first = build_search_url(base, &DirectoryQuery { name: String::new(), country: variants[0].into(), genre: String::new() }).unwrap();
            let param = format!("countrycode={expected_code}");
            assert!(first.contains(&param) && !first.contains("country="), "{first}");
            for variant in variants {
                let url = build_search_url(base, &DirectoryQuery { name: String::new(), country: (*variant).into(), genre: String::new() }).unwrap();
                assert_eq!(url, first, "{variant}");
            }
        }

        // Regular country names and kinds produce the exact same URL in lower, upper, and mixed case.
        let c_first = build_search_url(base, &DirectoryQuery { name: String::new(), country: "the republic of korea".into(), genre: String::new() }).unwrap();
        for variant in ["THE REPUBLIC OF KOREA", "The Republic of Korea"] {
            assert_eq!(build_search_url(base, &DirectoryQuery { name: String::new(), country: variant.into(), genre: String::new() }).unwrap(), c_first, "{variant}");
        }
        let g_first = build_search_url(base, &DirectoryQuery { name: String::new(), country: String::new(), genre: "classic rock".into() }).unwrap();
        for variant in ["CLASSIC ROCK", "Classic Rock"] {
            assert_eq!(build_search_url(base, &DirectoryQuery { name: String::new(), country: String::new(), genre: variant.into() }).unwrap(), g_first, "{variant}");
        }
        // Name stays as typed (the directory itself matches name case-insensitively).
        let n_base = Url::parse(&build_search_url(base, &DirectoryQuery { name: "bbc".into(), country: String::new(), genre: String::new() }).unwrap()).unwrap();
        for variant in ["BBC", "Bbc"] {
            let n_url = Url::parse(&build_search_url(base, &DirectoryQuery { name: variant.into(), country: String::new(), genre: String::new() }).unwrap()).unwrap();
            let p1: std::collections::BTreeMap<String, String> = n_base.query_pairs().into_owned().collect();
            let p2: std::collections::BTreeMap<String, String> = n_url.query_pairs().into_owned().collect();
            assert_eq!(p1.get("name").map(|s| s.to_ascii_lowercase()), p2.get("name").map(|s| s.to_ascii_lowercase()), "{variant}");
            assert_eq!(p1.iter().filter(|(k, _)| *k != "name").collect::<Vec<_>>(), p2.iter().filter(|(k, _)| *k != "name").collect::<Vec<_>>());
        }
    }

    #[test]
    fn format_now_playing_keeps_station_name_and_announced_song() {
        assert_eq!(format_now_playing("Jazz FM", "", "https://jazz.example/live"), ("Jazz FM".into(), "Live radio".into()));
        assert_eq!(format_now_playing("Jazz FM", "https://jazz.example/live", "https://jazz.example/live"), ("Jazz FM".into(), "Live radio".into()));
        assert_eq!(format_now_playing("Jazz FM", "Miles Davis - So What", "https://jazz.example/live"), ("Miles Davis - So What".into(), "Jazz FM".into()));
    }

    #[test]
    fn public_playlist_cannot_redirect_to_loopback_or_private_host() {
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://100.64.0.1/x"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://100.127.255.254/x"));
        assert!(candidate_allowed("https://radio.example/list.m3u", "http://100.128.0.1/x"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://127.0.0.1:8080/secret"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://192.168.1.5/admin"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://localhost:9000/x"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://[::1]:8000/x"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://[::ffff:127.0.0.1]/secret"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://[::ffff:192.168.1.1]/admin"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://localhost./x"));
        assert!(!candidate_allowed("https://radio.example/list.m3u", "http://127.0.0.1./x"));
        assert!(candidate_allowed("https://radio.example/list.m3u", "https://stream.example/live.mp3"));
        assert!(candidate_allowed("http://127.0.0.1:8000/list.m3u", "http://127.0.0.1:8000/stream.mp3"));
        assert!(is_local_or_private_host("http://[::ffff:127.0.0.1]/"));
        assert!(is_local_or_private_host("http://[::ffff:192.168.1.5]/"));
        assert!(is_local_or_private_host("http://localhost./"));
        assert!(is_local_or_private_host("http://127.0.0.1./"));
        assert_eq!(final_play_url("https://radio.example/list.m3u", "http://127.0.0.1/secret").unwrap_err(), RadioError::Refused);
        assert_eq!(final_play_url("https://radio.example/live", "http://[::ffff:192.168.1.5]/admin").unwrap_err(), RadioError::Refused);
    }

    #[test]
    fn only_transient_network_errors_are_retryable() {
        assert!(RadioError::NoNetwork.is_retryable());
        assert!(RadioError::Timeout.is_retryable());
        assert!(!RadioError::Refused.is_retryable());
        assert!(!RadioError::NotFound.is_retryable());
        assert!(!RadioError::NotStation.is_retryable());
        assert!(!RadioError::UnsupportedFormat.is_retryable());
        assert!(!RadioError::Offline.is_retryable());
    }

    #[test]
    fn chilpa_services_are_refused_and_not_treated_as_private() {
        for bad in [
            "https://api.chilpa.app/v1/x",
            "https://sub.api.chilpa.app/v1/x",
            "https://lyrics.chilpa.app/song",
            "https://api.chilpa.app./v1/x",
        ] {
            assert_eq!(check_station_url(bad), Err(RadioError::Refused), "{bad}");
            assert!(!is_local_or_private_host(bad), "must not be treated as private: {bad}");
            assert!(!candidate_allowed(bad, "http://127.0.0.1:8080/x"), "{bad}");
            assert!(!hop_allowed(bad, bad), "{bad}");
            assert_eq!(PlayRelay::start(bad, bad, false).err(), Some(RadioError::Refused), "{bad}");
            assert_eq!(build_search_url(bad, &DirectoryQuery { name: "jazz".into(), ..Default::default() }), Err(RadioError::Refused));
        }
    }

    #[test]
    fn public_directory_results_drop_private_loopback_and_service_hosts() {
        let json = br#"[
            {"name":"Public FM","url_resolved":"https://pub.example/live","country":"US","tags":"jazz"},
            {"name":"Loopback","url_resolved":"http://127.0.0.1:8000/live"},
            {"name":"LAN","url_resolved":"http://192.168.1.10/live"},
            {"name":"LinkLocal","url_resolved":"http://169.254.169.254/latest"},
            {"name":"Localhost","url_resolved":"http://localhost:9000/live"},
            {"name":"V6Loop","url_resolved":"http://[::1]:8000/live"},
            {"name":"Service","url_resolved":"https://api.chilpa.app/live"},
            {"name":"Lyrics","url_resolved":"https://lyrics.chilpa.app/live"}
        ]"#;
        let rows = parse_directory_results(json).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].url, "https://pub.example/live");
    }

    #[test]
    fn dns_is_resolved_once_per_hop_and_pinned_to_the_checked_address() {
        use std::io::{Read, Write};
        use std::net::{SocketAddr, TcpListener};
        use std::sync::atomic::{AtomicUsize, Ordering};

        // Public origin pointing to a host whose single lookup returns loopback must be refused
        // without a second lookup or connect.
        let lookups = AtomicUsize::new(0);
        let opts = net::RequestOptions {
            accept: "*/*",
            icy_metadata: false,
            body_read_timeout: Some(PROBE_TIMEOUT),
            stop: None,
            active_socket: None,
        };
        let err = net::follow_redirects_with(
            "https://rebind.example/stream",
            &mut true,
            &opts,
            |_host, port| {
                lookups.fetch_add(1, Ordering::SeqCst);
                Ok(vec![SocketAddr::from(([127, 0, 0, 1], port))])
            },
            net::open_once_pinned,
        )
        .err()
        .unwrap();
        assert_eq!(err, RadioError::Refused);
        assert_eq!(lookups.load(Ordering::SeqCst), 1);

        // When allowed (e.g. .localhost / local origin), lookup happens once and connects to the pinned
        // address while keeping the original Host header.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = vec![0u8; 2048];
            let n = stream.read(&mut req).unwrap();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n");
            String::from_utf8_lossy(&req[..n]).into_owned()
        });
        let lookup_count = AtomicUsize::new(0);
        let url = format!("http://pinned.localhost:{port}/live");
        let reply = net::follow_redirects_with(&url, &mut false, &opts, |_host, p| {
            let n = lookup_count.fetch_add(1, Ordering::SeqCst);
            assert_eq!(n, 0, "resolver must be called only once");
            Ok(vec![SocketAddr::from(([127, 0, 0, 1], p))])
        }, net::open_once_pinned)
        .unwrap();
        assert_eq!(reply.status, 200);
        let seen_req = server.join().unwrap().to_ascii_lowercase();
        assert!(seen_req.contains(&format!("host: pinned.localhost:{port}\r\n")), "{seen_req}");
        assert_eq!(lookup_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_list_that_came_from_outside_names_no_private_stream_whatever_its_name_resolved_to_before() {
        let (list, stream) = ("http://rebind.example/list.m3u", "http://192.168.1.1/admin");
        // `inside`: what the addresses the list was fetched from were.
        let resolve = |inside: bool, asked: &mut Vec<String>| resolve_with(list, "", &mut false, None, |url, public| {
            asked.push(url.to_string());
            if url == list {
                *public |= !inside;
                return Ok(net::OpenResponse { private: inside, ..net::tests::made_up(url, None, "audio/x-mpegurl", stream) });
            }
            if *public { Err(RadioError::Refused) } else { Ok(net::OpenResponse { private: true, ..net::tests::made_up(url, None, "audio/mpeg", "") }) }
        });
        assert_eq!(resolve(false, &mut Vec::new()), Err(RadioError::Refused));
        let mut asked = Vec::new();
        assert!(resolve(true, &mut asked).unwrap().private, "a list at home may name a stream at home");
        assert_eq!(asked, [list, stream]);
    }

    #[test]
    fn live_stream_over_64kib_and_single_fetch_playlist_succeed() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicUsize, Ordering};

        // 1. Live audio stream sending >128 KiB without closing.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let stream_srv = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-name: Endless FM\r\n\r\n");
                let chunk = vec![0xAAu8; 32 * 1024];
                for _ in 0..4 {
                    if stream.write_all(&chunk).is_err() {
                        break;
                    }
                }
                let _ = done_rx.recv_timeout(Duration::from_secs(2));
            }
        });
        let resolved = resolve_address(&format!("http://127.0.0.1:{port}/stream"), "").unwrap();
        assert_eq!(resolved.name, "Endless FM");
        let _ = done_tx.send(());
        stream_srv.join().unwrap();

        // 2. Playlist without .m3u extension is fetched only once.
        let audio_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let audio_port = audio_listener.local_addr().unwrap().port();
        let audio_srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = audio_listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\n\r\nID3");
            }
        });
        let list_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let list_port = list_listener.local_addr().unwrap().port();
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let list_srv = std::thread::spawn(move || {
            list_listener.set_nonblocking(true).unwrap();
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until {
                match list_listener.accept() {
                    Ok((mut s, _)) => {
                        // On macOS an accepted connection takes over the listener's non-blocking mode.
                        let _ = s.set_nonblocking(false);
                        hits_srv.fetch_add(1, Ordering::SeqCst);
                        let mut buf = [0u8; 1024];
                        let _ = s.read(&mut buf);
                        let body = format!("#EXTM3U\nhttp://127.0.0.1:{audio_port}/live.mp3\n");
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/x-mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = s.write_all(reply.as_bytes());
                        break;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        let resolved2 = resolve_address(&format!("http://127.0.0.1:{list_port}/station"), "").unwrap();
        assert_eq!(resolved2.url, format!("http://127.0.0.1:{audio_port}/live.mp3"));
        assert_eq!(hits.load(Ordering::SeqCst), 1, "playlist without extension must be fetched only once");
        list_srv.join().unwrap();
        audio_srv.join().unwrap();
    }

    #[test]
    fn oversized_playlist_is_rejected_without_reading_unbounded_body() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/x-mpegurl\r\n\r\n");
                let big = vec![b'a'; MAX_PLAYLIST_BYTES + 4096];
                let _ = s.write_all(&big);
            }
        });
        assert_eq!(resolve_address(&format!("http://127.0.0.1:{port}/big.m3u"), ""), Err(RadioError::NotStation));
        srv.join().unwrap();
    }

    #[test]
    fn a_stop_and_the_one_time_limit_end_the_search_through_a_playlist() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let list: Vec<Candidate> = (0..5).map(|n| Candidate { url: format!("https://radio.example/{n}"), title: String::new() }).collect();

        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let mut asked = 0;
        let found = pick_first_working(false, &list, "", Some(&stop), |_, _| {
            asked += 1;
            stop.store(true, Ordering::Release);
            Err(RadioError::NoNetwork)
        });
        assert_eq!((found, asked), (Err(RadioError::Timeout), 1), "no address is asked after the stop");

        let mut asked = 0;
        let found = pick_first_working_within(Duration::from_millis(50), false, &list, "", None, |_, _| {
            asked += 1;
            std::thread::sleep(Duration::from_millis(60));
            Err(RadioError::NoNetwork)
        });
        assert_eq!((found, asked), (Err(RadioError::Timeout), 1), "the limit is for the whole list, not for each address");
    }

    #[test]
    fn hide_addresses_keeps_brackets_and_apostrophes_inside_url() {
        let log = "failed https://radio.example/live(hq)?token=secret123 and https://a.example/it's?key=xyz";
        let clean = hide_addresses(log);
        assert_eq!(clean, "failed https://radio.example and https://a.example");
        assert!(!clean.contains("secret123") && !clean.contains("key=xyz"));
        assert_eq!(hide_addresses("see <https://h.example/a(b)?t=1> done"), "see <https://h.example> done");
    }

    #[test]
    fn ipv6_blocked_covers_nat64_6to4_and_site_local() {
        // NAT64 well-known prefix (64:ff9b::/96)
        assert!(ip_blocked(Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0x0a00, 0x0001).into()));
        assert!(ip_blocked("64:ff9b::127.0.0.1".parse().unwrap()));
        assert!(ip_blocked("64:ff9b::100.64.0.1".parse().unwrap()));
        assert!(!ip_blocked("64:ff9b::8.8.8.8".parse().unwrap()));
        // NAT64 local-use prefix (64:ff9b:1::/48)
        assert!(ip_blocked("64:ff9b:1::1".parse().unwrap()));
        // 6to4 (2002::/16)
        assert!(ip_blocked("2002:0a00:0001::1".parse().unwrap()));
        assert!(ip_blocked("2002:7f00:0001::1".parse().unwrap()));
        assert!(!ip_blocked("2002:0808:0808::1".parse().unwrap()));
        // Deprecated site-local (fec0::/10)
        assert!(ip_blocked("fec0::1".parse().unwrap()));
        assert!(ip_blocked("feff::1".parse().unwrap()));
        // IPv4-compatible (::/96), with the unspecified and the loopback address in it
        for (high, low) in [(0x7f00, 1), (0xc0a8, 0x0105), (0x0a00, 1), (0, 1), (0, 0)] {
            let inside = Ipv6Addr::new(0, 0, 0, 0, 0, 0, high, low);
            assert!(ip_blocked(inside.into()), "{inside}");
        }
        assert!(!ip_blocked("::8.8.8.8".parse().unwrap()));
        assert!(!ip_blocked("2606:4700::7f00:1".parse().unwrap()));
    }

    #[test]
    fn a_station_from_the_search_keeps_its_mark_in_the_saved_list_until_the_listener_adds_it() {
        let outside = |_: &str, port: u16| Ok(vec![std::net::SocketAddr::from(([93, 184, 216, 34], port))]);
        let body = br#"[{"name":"One","url":"https://one.example/live","codec":"MP3"}]"#;
        let found = parse_directory_results_with_lookup(DIRECTORY_URL, body, outside).unwrap().stations.remove(0);
        assert!(found.public, "from the public directory");
        let own = parse_directory_results_with_lookup("http://127.0.0.1:9000/search", body, outside).unwrap().stations.remove(0);
        assert!(!own.public, "from a directory of the listener's own");

        let typed = Station::new("One", "https://one.example/live", "", "").unwrap();
        let mut list = Stations::default();
        assert_eq!(list.add(found.clone()), Ok(true));
        assert!(Stations::parse(&list.to_json()).items[0].public, "kept in the file");
        assert_eq!(list.add(found.clone()), Ok(false));
        assert!(list.items[0].public);
        assert_eq!(list.add(typed), Ok(false));
        assert!(!list.items[0].public, "the listener's own now");
        assert_eq!(list.add(found), Ok(false));
        assert!(!list.items[0].public, "a later search does not put it back");
        assert!(!list.to_json().contains("public"), "nothing new in the file of the listener's own stations");
        let old = r#"{"version":1,"stations":[{"name":"Old","url":"https://old.example/live"}]}"#;
        assert!(!Stations::parse(old).items[0].public, "a file from before");
    }
}
