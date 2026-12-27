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

use chilpa_open::{plain, MAX_LINK};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use url::Url;

mod relay;
pub use relay::{needs_play_relay, PlayRelay};

/// Crate-level result: every failure is a [`RadioError`].
pub type Result<T> = std::result::Result<T, RadioError>;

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
    NotFound,
    NotStation,
    UnsupportedFormat,
    Offline,
    EmptyQuery,
    SearchFailed,
    SaveFailed,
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
            RadioError::Empty => chilpa_i18n::t("Enter a radio station address (http or https)."),
            RadioError::TooLong => chilpa_i18n::t("That station address is too long."),
            RadioError::BadUrl => chilpa_i18n::t("That is not a valid radio station address."),
            RadioError::BadScheme => chilpa_i18n::t("Only http and https radio addresses are supported."),
            RadioError::HasCredentials => chilpa_i18n::t("Station addresses with a name or password are not accepted."),
            RadioError::BadChars => chilpa_i18n::t("That station address contains characters that cannot be used."),
            RadioError::NoNetwork => chilpa_i18n::t("No network connection to reach that station."),
            RadioError::Timeout => chilpa_i18n::t("The station did not answer in time."),
            RadioError::Refused => chilpa_i18n::t("The station refused access."),
            RadioError::NotFound => chilpa_i18n::t("That station address was not found."),
            RadioError::NotStation => chilpa_i18n::t("That address is not a radio station."),
            RadioError::UnsupportedFormat => chilpa_i18n::t("This station uses a format chiltuipa cannot play."),
            RadioError::Offline => chilpa_i18n::t("Network access is disabled in settings."),
            RadioError::EmptyQuery => chilpa_i18n::t("Enter a station name, country or kind to search."),
            RadioError::SearchFailed => chilpa_i18n::t("The radio directory could not be reached."),
            RadioError::SaveFailed => chilpa_i18n::t("The saved stations file could not be written."),
            RadioError::ListFull => chilpa_i18n::t("The saved stations list is full."),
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
}

impl Station {
    pub fn new(name: &str, url: &str, country: &str, genre: &str) -> Result<Station> {
        let url = check_station_url(url)?;
        Ok(Station {
            name: plain(name.trim(), MAX_TEXT),
            url,
            country: plain(country.trim(), MAX_TEXT),
            genre: plain(genre.trim(), MAX_TEXT),
        })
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
        Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn parse(text: &str) -> Stations {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Stations::default();
        };
        let Some(list) = value.get("stations").and_then(serde_json::Value::as_array) else {
            return Stations::default();
        };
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
            if let Ok(station) = Station::new(name, raw_url, country, genre) {
                items.push(station);
            }
        }
        Stations { items }
    }

    pub fn to_json(&self) -> String {
        let stations: Vec<serde_json::Value> = self
            .items
            .iter()
            .map(|s| {
                serde_json::json!({
                    "name": s.name,
                    "url": s.url,
                    "country": s.country,
                    "genre": s.genre,
                })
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
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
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
    if url.host_str().is_none_or(str::is_empty) {
        return Err(RadioError::BadUrl);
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
    let ends = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | '`');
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
        .unwrap_or_else(|| chilpa_i18n::t("Radio"))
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
        | "audio/mp4" | "audio/x-m4a" | "audio/opus" | "audio/webm" => ContentKind::Audio,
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
    } else if lower.contains("unsupported") || lower.contains("codec") || lower.contains("decode") || lower.contains("format") {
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
        (station, chilpa_i18n::t("Live radio"))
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

fn bare_host(host: &str) -> String {
    host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase()
}

fn parse_ip(bare: &str) -> Option<IpAddr> {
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
    v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified() || v4.is_broadcast()
}

fn ipv6_blocked(v6: Ipv6Addr) -> bool {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return ipv4_blocked(v4);
    }
    let first = v6.segments()[0];
    v6.is_loopback() || v6.is_unspecified() || (first & 0xffc0) == 0xfe80 || (first & 0xfe00) == 0xfc00
}

fn ip_blocked(ip: IpAddr) -> bool {
    match unmap(ip) {
        IpAddr::V4(v4) => ipv4_blocked(v4),
        IpAddr::V6(v6) => ipv6_blocked(v6),
    }
}

fn name_blocked(bare: &str) -> bool {
    bare == "localhost" || bare.ends_with(".localhost") || bare.ends_with(".local")
}

fn refused_service(bare: &str) -> bool {
    bare == "api.chilpa.app" || bare.ends_with(".api.chilpa.app") || bare == "lyrics.chilpa.app" || bare.ends_with(".lyrics.chilpa.app")
}

/// True when the host is loopback, private, link-local, unspecified, or a
/// name that resolves to any of those. A name that does not resolve is not
/// treated as private: the later connect fails on its own.
pub fn is_local_or_private_host(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else { return true };
    let Some(host) = parsed.host_str() else { return true };
    let bare = bare_host(host);
    if refused_service(&bare) || name_blocked(&bare) {
        return true;
    }
    if let Some(ip) = parse_ip(&bare) {
        return ip_blocked(ip);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    let Ok(addrs) = (bare.as_str(), port).to_socket_addrs() else { return false };
    addrs.into_iter().any(|addr| ip_blocked(addr.ip()))
}

/// Blocks playlist redirects from a public station list to loopback/LAN addresses (SSRF guard).
pub fn candidate_allowed(playlist_url: &str, candidate_url: &str) -> bool {
    is_local_or_private_host(playlist_url) || !is_local_or_private_host(candidate_url)
}

pub(crate) const MAX_HOPS: usize = 5;

pub(crate) fn hop_allowed(origin: &str, hop: &str) -> bool {
    check_station_url(hop).is_ok() && candidate_allowed(origin, hop)
}

/// Follows redirects of `url` with the private-host rule on every hop.
/// Returns the final address the player should open.
pub fn final_play_url(origin: &str, url: &str) -> Result<String> {
    let (current, reply) = follow(origin, url, MAX_PLAYLIST_BYTES.max(1024))?;
    if (200..400).contains(&reply.status) {
        Ok(current)
    } else {
        Err(status_error(reply.status))
    }
}

/// Walks redirects one hop at a time and returns the last address and its reply.
fn follow(origin: &str, url: &str, max_bytes: usize) -> Result<(String, Once)> {
    let mut current = check_station_url(url)?;
    if !hop_allowed(origin, &current) {
        return Err(RadioError::Refused);
    }
    for _ in 0..=MAX_HOPS {
        let reply = get_once(&current, max_bytes)?;
        if !(300..400).contains(&reply.status) {
            return Ok((current, reply));
        }
        let Some(location) = reply.location else { return Err(RadioError::NotStation) };
        let next = Url::parse(&current).ok().and_then(|base| base.join(&location).ok()).map(|u| u.to_string()).ok_or(RadioError::BadUrl)?;
        if current.starts_with("https://") && next.starts_with("http://") && !is_loopback_http(&next) {
            return Err(RadioError::BadScheme);
        }
        if !hop_allowed(origin, &next) {
            return Err(RadioError::Refused);
        }
        current = check_station_url(&next)?;
    }
    Err(RadioError::NotStation)
}

pub(crate) fn status_error(status: u16) -> RadioError {
    match status {
        401 | 403 => RadioError::Refused,
        404 | 410 => RadioError::NotFound,
        _ => RadioError::NoNetwork,
    }
}

struct Once {
    status: u16,
    headers: std::collections::BTreeMap<String, String>,
    body: Vec<u8>,
    location: Option<String>,
}

fn get_once(url: &str, max_bytes: usize) -> Result<Once> {
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let local = is_loopback_http(url) || url.starts_with("https://");
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(RadioError::BadScheme);
    }
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(PROBE_TIMEOUT))
        .http_status_as_error(false)
        .https_only(!local && url.starts_with("https://"))
        .max_redirects(0)
        .build()
        .new_agent();
    let reply = agent
        .get(url)
        .header("User-Agent", &user_agent())
        .header("Accept", "*/*")
        .call()
        .map_err(|e| classify_error(&e.to_string()))?;
    let status = reply.status().as_u16();
    let headers: std::collections::BTreeMap<String, String> = reply
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_ascii_lowercase(), v.to_str().ok()?.to_string())))
        .collect();
    let location = headers.get("location").cloned();
    let body = reply.into_body().with_config().limit(max_bytes as u64).read_to_vec().map_err(|_| RadioError::NotStation)?;
    Ok(Once { status, headers, body, location })
}

/// Downloads a bounded text response (`.m3u` / `.pls`), checking every redirect hop.
fn fetch_playlist_text(origin: &str, url: &str) -> Result<(String, String, String)> {
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let (current, reply) = follow(origin, url, MAX_PLAYLIST_BYTES)?;
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
    if reply.body.len() > MAX_PLAYLIST_BYTES {
        return Err(RadioError::NotStation);
    }
    let ct = reply.headers.get("content-type").cloned().unwrap_or_default();
    let body = String::from_utf8_lossy(&reply.body).into_owned();
    Ok((current, ct, body))
}

/// Reads the content type and ICY name of a reply that already passed the hop checks.
fn probe_reply(reply: &Once) -> Result<(ContentKind, String, String)> {
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
    let ct = reply.headers.get("content-type").cloned().unwrap_or_default();
    let name = reply
        .headers
        .get("icy-name")
        .map(|n| plain(n.trim(), MAX_TEXT))
        .unwrap_or_default();
    match classify_content_type(&ct) {
        ContentKind::NotStation => Err(RadioError::NotStation),
        ContentKind::Unsupported => Err(RadioError::UnsupportedFormat),
        other => Ok((other, ct, name)),
    }
}

/// Follows redirects of `url` and probes the final hop (one GET, no automatic redirects).
fn probe_stream(origin: &str, url: &str) -> Result<(String, ContentKind, String, String)> {
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let (play, reply) = follow(origin, url, MAX_PLAYLIST_BYTES.max(1024))?;
    let (kind, ct, name) = probe_reply(&reply)?;
    Ok((play, kind, ct, name))
}

/// Validates and resolves a radio address (direct stream or `.m3u` / `.pls` list) to the
/// first stream address that answers.
pub fn resolve_address(raw: &str, hint_name: &str) -> Result<Resolved> {
    let url = check_station_url(raw)?;
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let hint = plain(hint_name.trim(), MAX_TEXT);
    if is_playlist_url(&url) {
        let (final_list, ct, body) = fetch_playlist_text(&url, &url)?;
        let candidates = parse_playlist(&final_list, &ct, &body)?;
        return pick_first_working(&url, &candidates, &hint);
    }
    let (play, kind, ct, icy_name) = probe_stream(&url, &url)?;
    if kind == ContentKind::Playlist {
        let (final_list, pct, body) = fetch_playlist_text(&url, &play)?;
        let candidates = parse_playlist(&final_list, &pct, &body)?;
        return pick_first_working(&url, &candidates, &hint);
    }
    let name = if !hint.is_empty() {
        hint
    } else if !icy_name.is_empty() {
        icy_name
    } else {
        station_host(&play)
    };
    Ok(Resolved { url: play, name, content_type: ct })
}

fn pick_first_working(source_url: &str, candidates: &[Candidate], hint: &str) -> Result<Resolved> {
    let mut last_err = RadioError::NotStation;
    for candidate in candidates {
        if !candidate_allowed(source_url, &candidate.url) {
            last_err = RadioError::Refused;
            continue;
        }
        match probe_stream(source_url, &candidate.url) {
            Ok((play, ContentKind::Audio | ContentKind::Unknown, ct, icy_name)) => {
                let name = if !hint.is_empty() {
                    hint.to_string()
                } else if !icy_name.is_empty() {
                    icy_name
                } else if !candidate.title.is_empty() {
                    candidate.title.clone()
                } else {
                    station_host(&play)
                };
                return Ok(Resolved { url: play, name, content_type: ct });
            }
            Ok((_, ContentKind::Unsupported, _, _)) => last_err = RadioError::UnsupportedFormat,
            Ok((_, ContentKind::NotStation | ContentKind::Playlist, _, _)) => last_err = RadioError::NotStation,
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
            (!self.country.trim().is_empty()).then(|| chilpa_i18n::t_args("country: {}", &[self.country.trim()])),
            (!self.genre.trim().is_empty()).then(|| chilpa_i18n::t_args("kind: {}", &[self.genre.trim()])),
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
        if (trimmed.starts_with("https://") || is_loopback_http(trimmed)) && check_station_url(trimmed).is_ok() {
            return trimmed.to_string();
        }
    }
    DIRECTORY_URL.to_string()
}

/// The host name shown in the line that tells who is asked during directory search.
pub fn directory_host() -> String {
    station_host(&directory_endpoint())
}

/// Builds the full Radio Browser search URL from `endpoint` and `query`.
pub fn build_search_url(endpoint: &str, query: &DirectoryQuery) -> Result<String> {
    if query.is_empty() {
        return Err(RadioError::EmptyQuery);
    }
    let mut url = Url::parse(endpoint).map_err(|_| RadioError::SearchFailed)?;
    if url.scheme() != "https" && !is_loopback_http(endpoint) {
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
            pairs.append_pair("country", &country);
        }
        if !genre.is_empty() {
            pairs.append_pair("tag", &genre);
        }
        pairs.append_pair("hidebroken", "true");
        pairs.append_pair("order", "votes");
        pairs.append_pair("reverse", "true");
        pairs.append_pair("limit", &MAX_SEARCH_RESULTS.to_string());
    }
    Ok(url.into())
}

/// Parses a Radio Browser JSON response into validated `Station` entries.
pub fn parse_directory_results(body: &[u8]) -> Result<Vec<Station>> {
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| RadioError::SearchFailed)?;
    let list = value.as_array().ok_or(RadioError::SearchFailed)?;
    let mut out = Vec::new();
    for entry in list {
        if out.len() >= MAX_SEARCH_RESULTS {
            break;
        }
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
        if let Ok(station) = Station::new(name, raw_url, country, &genre) {
            out.push(station);
        }
    }
    Ok(out)
}

/// Searches the open radio directory once, only when the listener asks.
pub fn search_directory(query: &DirectoryQuery) -> Result<Vec<Station>> {
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let url = build_search_url(&directory_endpoint(), query)?;
    let (_final, reply) = follow(&url, &url, MAX_SEARCH_BYTES).map_err(|_| RadioError::SearchFailed)?;
    if !(200..300).contains(&reply.status) {
        return Err(RadioError::SearchFailed);
    }
    parse_directory_results(&reply.body)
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
        assert!(url.contains("name=groove") && url.contains("country=US") && url.contains("tag=ambient"));
        let json = br#"[
            {"name":"Groove \u001b[31mFM","url_resolved":"https://g.example/live","country":"US","tags":"ambient, chill, electronic, extra"},
            {"name":"Creds","url_resolved":"https://a:b@g.example/live","country":"US","tags":"ambient"},
            {"name":"File","url":"file:///etc/passwd","country":"US","tags":"ambient"}
        ]"#;
        let rows = parse_directory_results(json).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Groove [31mFM");
        assert_eq!(rows[0].genre, "ambient, chill, electronic");
    }

    #[test]
    fn format_now_playing_keeps_station_name_and_announced_song() {
        assert_eq!(format_now_playing("Jazz FM", "", "https://jazz.example/live"), ("Jazz FM".into(), "Live radio".into()));
        assert_eq!(format_now_playing("Jazz FM", "https://jazz.example/live", "https://jazz.example/live"), ("Jazz FM".into(), "Live radio".into()));
        assert_eq!(format_now_playing("Jazz FM", "Miles Davis - So What", "https://jazz.example/live"), ("Miles Davis - So What".into(), "Jazz FM".into()));
    }

    #[test]
    fn public_playlist_cannot_redirect_to_loopback_or_private_host() {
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
}
