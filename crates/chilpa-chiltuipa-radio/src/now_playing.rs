//! Announced radio song parsing, strict matching normalization, and safe
//! station logo fetching.
//!
//! No audio or images are decoded here. Announced titles come from untrusted
//! stream metadata and logo addresses come from directory JSON, so text is
//! stripped of control characters, non-song announcements (ads, news, jingles,
//! station IDs) return `None`, and logo downloads reuse `net`'s pinned DNS,
//! hop-by-hop redirect checks, private-host blocking and bounded reads.

use crate::{
    candidate_allowed, check_station_url, is_local_or_private_host, net, plain, RadioError,
    Result, MAX_TEXT, PROBE_TIMEOUT,
};
use std::time::Duration;

/// Largest station logo download accepted (bytes).
pub const MAX_LOGO_BYTES: usize = 1024 * 1024;
/// Timeout for fetching a station logo.
pub const LOGO_TIMEOUT: Duration = PROBE_TIMEOUT;

/// A parsed `Artist - Title` announcement from a live radio stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongTitle {
    pub artist: String,
    pub title: String,
}

/// Normalizes text for strict equality checks: Unicode lowercase, keeping
/// alphanumeric runs separated by single ASCII spaces.
///
/// Rejects accidental partial matches (`"Iron Maiden"` vs `"Iron Maidens"`)
/// while ignoring harmless case, spacing and punctuation differences.
pub fn normalize_exact(text: &str) -> String {
    let mut out = String::new();
    let mut need_space = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            if need_space && !out.is_empty() {
                out.push(' ');
            }
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            need_space = false;
        } else if !out.is_empty() {
            need_space = true;
        }
    }
    out
}

/// Phrases that mark a whole announcement as a non-song (ad, news, jingle,
/// station ID, promo, weather/traffic/sports report, or generic stream text).
const NON_SONG_PHRASES: &[&str] = &[
    "[ad]",
    "(ad)",
    "[advert]",
    "(advert)",
    "[advertisement]",
    "(advertisement)",
    "[commercial]",
    "(commercial)",
    "[jingle]",
    "(jingle)",
    "[promo]",
    "(promo)",
    "[station id]",
    "(station id)",
    "[news]",
    "(news)",
    "[spot]",
    "(spot)",
    "[sponsor]",
    "(sponsor)",
    "commercial break",
    "ad break",
    "advert break",
    "advertisement",
    "news bulletin",
    "news update",
    "news summary",
    "news headlines",
    "breaking news",
    "top of the hour",
    "hourly news",
    "station identification",
    "station id",
    "weather forecast",
    "weather update",
    "weather report",
    "traffic update",
    "traffic report",
    "sports update",
    "sports report",
    "we'll be right back",
    "back after these",
    "back after the",
    "stay tuned",
    "you're listening to",
    "you are listening to",
    "now playing on",
    "coming up next",
    "live broadcast",
    "live stream",
];

/// Exact normalized artist names or whole titles that never represent a song.
const NON_SONG_LABELS: &[&str] = &[
    "ad",
    "ads",
    "advert",
    "advertisement",
    "commercial",
    "commercials",
    "jingle",
    "jingles",
    "promo",
    "promos",
    "promotion",
    "sponsor",
    "sponsored",
    "spot",
    "spots",
    "bumper",
    "sweeper",
    "liner",
    "idents",
    "ident",
    "id",
    "station id",
    "station",
    "news",
    "bbc news",
    "weather",
    "traffic",
    "sports",
    "sport",
    "announcement",
    "announcements",
    "interlude",
    "info",
    "system",
    "unknown",
    "untitled",
    "unknown artist",
    "various",
    "various artists",
    "live",
    "live radio",
    "on air",
    "radio",
    "stream",
    "offline",
    "paused",
    "pause",
    "stopped",
    "stop",
];

/// Exact normalized titles that are station filler even with a station name.
const NON_SONG_TITLES: &[&str] = &[
    "ad",
    "ads",
    "advert",
    "advertisement",
    "commercial",
    "commercial break",
    "jingle",
    "promo",
    "station id",
    "ident",
    "id",
    "news",
    "weather",
    "traffic",
    "sports",
    "live",
    "live radio",
    "on air",
    "stream",
    "announcement",
    "interlude",
];

fn has_non_song_phrase(lower: &str) -> bool {
    NON_SONG_PHRASES.iter().any(|p| lower.contains(p))
}

fn is_non_song_label(norm: &str) -> bool {
    norm.is_empty() || NON_SONG_LABELS.contains(&norm)
}

fn is_non_song_title(norm: &str) -> bool {
    norm.is_empty() || NON_SONG_TITLES.contains(&norm)
}

/// Splits an announced title on `" - "`, `" – "`, or `" — "`, trimming a
/// trailing `" - <station_name>"` suffix when stations append their own name.
fn split_artist_title(song: &str, station_norm: &str) -> Option<(String, String)> {
    let mut text = song.trim().to_string();
    for sep in [" - ", " \u{2013} ", " \u{2014} "] {
        if let Some((head, tail)) = text.rsplit_once(sep) {
            if !station_norm.is_empty() && normalize_exact(tail) == station_norm {
                text = head.trim().to_string();
                break;
            }
        }
    }
    let (artist, title) = [" - ", " \u{2013} ", " \u{2014} "]
        .into_iter()
        .find_map(|sep| text.split_once(sep))?;
    let (artist, title) = (artist.trim(), title.trim());
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    Some((artist.to_string(), title.to_string()))
}

/// Parses a station's announced stream title into `(artist, title)` when it
/// looks like a real song. Returns `None` for empty strings, URLs, the station
/// name itself, ads, news, jingles, promos, or announcements without a clear
/// `Artist - Title` separator.
pub fn parse_announced_song(station_name: &str, stream_title: &str, url: &str) -> Option<SongTitle> {
    let station = plain(station_name.trim(), MAX_TEXT);
    let station_norm = normalize_exact(&station);
    let song = plain(stream_title.trim(), MAX_TEXT);
    if song.is_empty()
        || song == url
        || song.starts_with("http://")
        || song.starts_with("https://")
    {
        return None;
    }
    let song_norm = normalize_exact(&song);
    if song_norm.is_empty()
        || (!station_norm.is_empty() && song_norm == station_norm)
        || is_non_song_label(&song_norm)
    {
        return None;
    }
    let lower = song.to_lowercase();
    if has_non_song_phrase(&lower) {
        return None;
    }
    let (artist, title) = split_artist_title(&song, &station_norm)?;
    let artist_norm = normalize_exact(&artist);
    let title_norm = normalize_exact(&title);
    if is_non_song_label(&artist_norm) || is_non_song_title(&title_norm) {
        return None;
    }
    if !station_norm.is_empty() && title_norm == station_norm {
        return None;
    }
    // Reject obvious URLs inside either field.
    if artist.contains("://") || title.contains("://") {
        return None;
    }
    Some(SongTitle { artist, title })
}

/// Validates a station logo URL from a directory response against `endpoint`.
/// Empty input returns `None`. Refuses credentials, control characters,
/// Chilpa's own services, and private/loopback hosts for public endpoints.
pub fn check_logo_url(endpoint: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let checked = check_station_url(trimmed).ok()?;
    candidate_allowed(endpoint, &checked).then_some(checked)
}

/// Downloads a station logo image as raw bounded bytes (`<= MAX_LOGO_BYTES`),
/// reusing the radio transport's single-DNS-lookup pinning, hop-by-hop redirect
/// verification, private-host blocking and offline gate.
///
/// Does not send the station URL or announced song title. Caller must decode
/// and verify the bytes are a safe image before caching or showing them.
pub fn fetch_logo(origin_url: &str, logo_url: &str) -> Result<Vec<u8>> {
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let checked = check_logo_url(origin_url, logo_url).ok_or(RadioError::Refused)?;
    let mut public = !is_local_or_private_host(origin_url);
    let opts = net::RequestOptions {
        accept: "image/png, image/jpeg, image/*;q=0.5",
        icy_metadata: false,
        body_read_timeout: Some(LOGO_TIMEOUT),
        stop: None,
        active_socket: None,
    };
    let reply = net::follow_redirects(&checked, &mut public, &opts)?;
    if !(200..300).contains(&reply.status) {
        return Err(crate::status_error(reply.status));
    }
    if let Some(ct) = reply.headers.get("content-type") {
        let mime = ct.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        if !mime.is_empty() && !mime.starts_with("image/") && mime != "application/octet-stream" {
            return Err(RadioError::NotStation);
        }
        if mime == "image/svg+xml" {
            return Err(RadioError::NotStation);
        }
    }
    net::read_bounded_body(reply.body, MAX_LOGO_BYTES, LOGO_TIMEOUT, RadioError::NotStation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_artist_title_announcements() {
        assert_eq!(
            parse_announced_song("Jazz FM", "Miles Davis - So What", "https://jazz.example/live"),
            Some(SongTitle { artist: "Miles Davis".into(), title: "So What".into() })
        );
        assert_eq!(
            parse_announced_song("Jazz FM", "Miles Davis \u{2013} So What", "https://jazz.example/live"),
            Some(SongTitle { artist: "Miles Davis".into(), title: "So What".into() })
        );
        assert_eq!(
            parse_announced_song("Jazz FM", "A-Ha - Take On Me - Jazz FM", "https://jazz.example/live"),
            Some(SongTitle { artist: "A-Ha".into(), title: "Take On Me".into() })
        );
        assert_eq!(
            parse_announced_song("Rock FM", "Queen - Radio Ga Ga", "https://rock.example/live"),
            Some(SongTitle { artist: "Queen".into(), title: "Radio Ga Ga".into() })
        );
        assert_eq!(
            parse_announced_song("Winter FM", "Bing Crosby - Jingle Bells", "https://winter.example/live"),
            Some(SongTitle { artist: "Bing Crosby".into(), title: "Jingle Bells".into() })
        );
        assert_eq!(
            parse_announced_song("Indie FM", "AC/DC - Back in Black", "https://indie.example/live"),
            Some(SongTitle { artist: "AC/DC".into(), title: "Back in Black".into() })
        );
    }

    #[test]
    fn rejects_ads_news_jingles_station_ids_and_urls() {
        let url = "https://jazz.example/live";
        for bad in [
            "",
            "   ",
            url,
            "https://other.example/stream",
            "Jazz FM",
            "jazz fm",
            "Miles Davis",
            "Advertisement - Buy Now",
            "Commercial - Big Sale",
            "News - Top of the Hour",
            "BBC News - Headlines",
            "Jingle - Jazz FM",
            "Promo - Listen Tomorrow",
            "Jazz FM - Commercial Break",
            "Jazz FM - Station ID",
            "Miles Davis - So What [ad]",
            "Miles Davis - So What (commercial)",
            "Various Artists - Greatest Hits",
            "Weather Forecast",
            "Traffic Update - Highway 1",
            "You're listening to Jazz FM",
            "Station Identification",
            "ad",
            "news",
            "jingle",
            "https://example.com - Title",
        ] {
            assert_eq!(parse_announced_song("Jazz FM", bad, url), None, "must reject: {bad:?}");
        }
    }

    #[test]
    fn normalize_exact_handles_case_and_punctuation_without_partial_matches() {
        assert_eq!(normalize_exact("Miles Davis"), normalize_exact("  miles   davis! "));
        assert_ne!(normalize_exact("Iron Maiden"), normalize_exact("Iron Maidens"));
        assert_ne!(normalize_exact("Blue"), normalize_exact("Blues"));
        assert_eq!(normalize_exact("AC/DC"), "ac dc");
    }

    #[test]
    fn check_logo_url_blocks_private_credentials_and_chilpa_services() {
        let pub_ep = "https://de1.api.radio-browser.info/json/stations/search";
        assert_eq!(check_logo_url(pub_ep, ""), None);
        assert_eq!(
            check_logo_url(pub_ep, "https://cdn.example/logo.png").as_deref(),
            Some("https://cdn.example/logo.png")
        );
        assert_eq!(check_logo_url(pub_ep, "http://127.0.0.1:8000/logo.png"), None);
        assert_eq!(check_logo_url(pub_ep, "http://192.168.1.1/logo.png"), None);
        assert_eq!(check_logo_url(pub_ep, "https://user:pw@cdn.example/logo.png"), None);
        assert_eq!(check_logo_url(pub_ep, "https://api.chilpa.app/logo.png"), None);
        assert_eq!(check_logo_url(pub_ep, "file:///etc/passwd"), None);
        // Local test server endpoint may serve a loopback logo.
        assert_eq!(
            check_logo_url("http://127.0.0.1:9000/live", "http://127.0.0.1:9001/logo.png").as_deref(),
            Some("http://127.0.0.1:9001/logo.png")
        );
    }
}
