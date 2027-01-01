//! Announced radio song parsing, strict matching normalization, and safe
//! station logo fetching.
//!
//! No audio or images are decoded here. Announced titles come from untrusted
//! stream metadata and logo addresses come from directory JSON, so text is
//! stripped of control characters, non-song announcements (ads, news, jingles,
//! station IDs) return `None`, and logo downloads reuse `net`'s pinned DNS,
//! hop-by-hop redirect checks, private-host blocking and bounded reads.

use crate::{
    candidate_allowed_text, check_station_url, is_local_or_private_host_with, net, plain,
    RadioError, Result, MAX_TEXT, PROBE_TIMEOUT,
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

/// Classification of an announced stream title from a live radio station.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Announcement {
    /// A real `Artist - Title` song. `allow_online` is `false` when the parsed
    /// artist equals the station name, so the station name or slogan is never
    /// sent to an online artist service (a local library match can still hit).
    Song { song: SongTitle, allow_online: bool },
    /// Advertisement, news, jingle, or station ID: must force the drawn radio
    /// and hide the station logo.
    Filler,
    /// Empty, URL, station name alone, or non-song programme text: makes no
    /// song lookup and falls through to the station logo, then the drawn radio.
    Other,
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
    "sports",
    "live radio",
    "on air",
    "stream",
    "announcement",
    "interlude",
];

fn contains_phrase(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let idx = start + pos;
        let end = idx + needle.len();
        let before_ok = !needle.chars().next().is_some_and(char::is_alphanumeric)
            || haystack[..idx].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after_ok = !needle.chars().last().is_some_and(char::is_alphanumeric)
            || haystack[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        start = idx + needle.chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn has_non_song_phrase(lower: &str) -> bool {
    NON_SONG_PHRASES.iter().any(|p| contains_phrase(lower, p))
}

fn is_non_song_label(norm: &str) -> bool {
    norm.is_empty() || NON_SONG_LABELS.contains(&norm)
}

fn is_non_song_title(norm: &str) -> bool {
    norm.is_empty() || NON_SONG_TITLES.contains(&norm)
}

/// Trims a trailing `" - <station_name>"` suffix when stations append their own name.
fn strip_station_suffix(song: &str, station_norm: &str) -> String {
    let text = song.trim();
    if !station_norm.is_empty() {
        for sep in [" - ", " \u{2013} ", " \u{2014} "] {
            if let Some((head, tail)) = text.rsplit_once(sep) {
                if normalize_exact(tail) == station_norm {
                    return head.trim().to_string();
                }
            }
        }
    }
    text.to_string()
}

/// Splits an announced title on `" - "`, `" – "`, or `" — "`.
fn split_artist_title(text: &str) -> Option<(String, String)> {
    let (artist, title) = [" - ", " \u{2013} ", " \u{2014} "]
        .into_iter()
        .find_map(|sep| text.split_once(sep))?;
    let (artist, title) = (artist.trim(), title.trim());
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    Some((artist.to_string(), title.to_string()))
}

/// Classifies a station's announced stream title into a song (noting whether
/// online artist lookup is allowed), explicit filler (ads, news, jingles,
/// station IDs), or other non-song text (programme names, URLs, station name)
/// that falls through to the station logo.
pub fn classify_announcement(station_name: &str, stream_title: &str, url: &str) -> Announcement {
    let station = plain(station_name.trim(), MAX_TEXT);
    let station_norm = normalize_exact(&station);
    let song = plain(stream_title.trim(), MAX_TEXT);
    if song.is_empty()
        || song == url
        || song.starts_with("http://")
        || song.starts_with("https://")
    {
        return Announcement::Other;
    }
    let song_norm = normalize_exact(&song);
    if song_norm.is_empty() || (!station_norm.is_empty() && song_norm == station_norm) {
        return Announcement::Other;
    }
    if is_non_song_label(&song_norm) || has_non_song_phrase(&song.to_lowercase()) {
        return Announcement::Filler;
    }
    let stripped = strip_station_suffix(&song, &station_norm);
    let stripped_norm = normalize_exact(&stripped);
    if is_non_song_label(&stripped_norm) {
        return Announcement::Filler;
    }
    let Some((artist, title)) = split_artist_title(&stripped) else {
        return Announcement::Other;
    };
    let artist_norm = normalize_exact(&artist);
    let title_norm = normalize_exact(&title);
    if artist.contains("://") || title.contains("://") {
        return Announcement::Other;
    }
    if is_non_song_label(&artist_norm) || is_non_song_title(&title_norm) {
        return Announcement::Filler;
    }
    if !station_norm.is_empty() && title_norm == station_norm {
        return Announcement::Other;
    }
    let allow_online = station_norm.is_empty() || artist_norm != station_norm;
    Announcement::Song { song: SongTitle { artist, title }, allow_online }
}

/// Parses a station's announced stream title into `(artist, title)` when it
/// looks like a real song. Returns `None` for empty strings, URLs, the station
/// name itself, ads, news, jingles, promos, or announcements without a clear
/// `Artist - Title` separator.
pub fn parse_announced_song(station_name: &str, stream_title: &str, url: &str) -> Option<SongTitle> {
    match classify_announcement(station_name, stream_title, url) {
        Announcement::Song { song, .. } => Some(song),
        _ => None,
    }
}

/// Validates a station logo URL from a directory response against `endpoint`
/// using text-only checks (no DNS lookup). Empty input returns `None`. Refuses
/// credentials, control characters, Chilpa's own services, and literal private
/// or local hosts for public endpoints.
pub fn check_logo_url(endpoint: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let checked = check_station_url(trimmed).ok()?;
    candidate_allowed_text(endpoint, &checked).then_some(checked)
}

/// Downloads a station logo image as raw bounded bytes (`<= MAX_LOGO_BYTES`),
/// reusing the radio transport's single-DNS-lookup pinning, hop-by-hop redirect
/// verification, private-host blocking and offline gate.
///
/// Does not send the station URL or announced song title. Caller must decode
/// and verify the bytes are a safe image before caching or showing them.
/// `public`: the station is from a public directory ([`crate::Station::public`]).
pub fn fetch_logo(origin_url: &str, logo_url: &str, public: bool) -> Result<Vec<u8>> {
    fetch_logo_with(origin_url, logo_url, public, net::system_lookup, net::open_once_pinned)
}

pub(crate) fn fetch_logo_with<F, O>(
    origin_url: &str,
    logo_url: &str,
    public: bool,
    mut lookup: F,
    open: O,
) -> Result<Vec<u8>>
where
    F: FnMut(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
    O: FnMut(&str, Vec<std::net::SocketAddr>, &net::RequestOptions<'_>) -> Result<net::OpenResponse>,
{
    if chilpa_stream::network::current().offline {
        return Err(RadioError::Offline);
    }
    let checked = check_logo_url(origin_url, logo_url).ok_or(RadioError::Refused)?;
    let mut public = public || !is_local_or_private_host_with(origin_url, &mut lookup);
    let opts = net::RequestOptions {
        accept: "image/png, image/jpeg, image/*;q=0.5",
        icy_metadata: false,
        body_read_timeout: Some(LOGO_TIMEOUT),
        stop: None,
        active_socket: None,
    };
    let reply = net::follow_redirects_with(&checked, &mut public, &opts, lookup, open)?;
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

    #[test]
    fn parsers_and_remember_do_no_dns_lookup() {
        let dir = std::env::temp_dir().join(format!("chilpa-radio-nodns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let stations_json = serde_json::json!({
            "version": 1,
            "stations": [
                {
                    "name": "One",
                    "url": "https://station-one.invalid/live",
                    "country": "US",
                    "genre": "jazz",
                    "logo": "https://logo-one.invalid/logo.png"
                },
                {
                    "name": "BadLogo",
                    "url": "https://station-two.invalid/live",
                    "logo": "http://127.0.0.1:8080/secret.png"
                }
            ]
        })
        .to_string();
        let last_path = dir.join("last-radio.json");
        let last_json = serde_json::json!({
            "version": 1,
            "on": "https://station-one.invalid/live",
            "recent": [
                {
                    "name": "Recent",
                    "url": "https://recent-station.invalid/live",
                    "logo": "https://recent-logo.invalid/logo.png"
                }
            ]
        })
        .to_string();
        std::fs::write(&last_path, last_json).unwrap();
        let dir_json = serde_json::json!([
            {
                "name": "Dir Private",
                "url_resolved": "https://dir-private.invalid/live.mp3",
                "country": "US",
                "tags": "jazz",
                "codec": "MP3",
                "favicon": "https://dir-logo.invalid/private.png"
            },
            {
                "name": "Dir Jazz",
                "url_resolved": "https://dir-station.invalid/live.mp3",
                "country": "US",
                "tags": "jazz",
                "codec": "MP3",
                "favicon": "https://dir-logo.invalid/logo.png"
            }
        ])
        .to_string();

        let ((stations, loaded), lookups) = crate::count_dns_lookups(|| {
            let stations = crate::Stations::parse(&stations_json);
            let loaded = crate::LastRadio::load_from(&last_path);
            let mut last = crate::LastRadio::default();
            let s = crate::Station::with_logo(
                "Remembered",
                "https://remember-station.invalid/live",
                "",
                "",
                "https://remember-station.invalid/live",
                "https://remember-logo.invalid/logo.png",
            )
            .unwrap();
            last.remember_station(&s);
            (stations, loaded)
        });
        assert_eq!(lookups, 0, "parsing, loading and remembering stations must do zero DNS lookups");
        assert_eq!(stations.items.len(), 2);
        assert_eq!(stations.items[0].logo, "https://logo-one.invalid/logo.png");
        assert_eq!(stations.items[1].logo, "");
        assert_eq!(loaded.recent[0].logo, "https://recent-logo.invalid/logo.png");

        let mut looked_up = Vec::new();
        let dir_res = crate::parse_directory_results_with_lookup(
            crate::DIRECTORY_URL,
            dir_json.as_bytes(),
            |host, port| {
                looked_up.push(host.to_string());
                let ip = if host == "dir-private.invalid" {
                    [127, 0, 0, 1]
                } else {
                    [93, 184, 216, 34]
                };
                Ok(vec![std::net::SocketAddr::from((ip, port))])
            },
        )
        .unwrap();
        assert_eq!(dir_res.stations.len(), 1, "row resolving to private IP must be dropped");
        assert_eq!(dir_res.stations[0].name, "Dir Jazz");
        assert_eq!(dir_res.stations[0].logo, "https://dir-logo.invalid/logo.png");
        assert!(!looked_up.iter().any(|h| h == "dir-logo.invalid"), "logo host must not be looked up: {looked_up:?}");

        // fetch_logo still refuses a logo host that resolves to a private IP for a public station.
        let mut opened = false;
        let err = fetch_logo_with(
            "https://public-station.invalid/live",
            "https://rebind-logo.invalid/logo.png",
            false,
            |host, port| {
                if host == "public-station.invalid" {
                    Ok(vec![std::net::SocketAddr::from(([93, 184, 216, 34], port))])
                } else {
                    Ok(vec![std::net::SocketAddr::from(([127, 0, 0, 1], port))])
                }
            },
            |_, _, _| {
                opened = true;
                unreachable!("private logo host must be refused before opening socket");
            },
        )
        .unwrap_err();
        assert_eq!(err, RadioError::Refused);
        assert!(!opened);

        // A station of the public directory is held to the same rule for its logo.
        let err = fetch_logo_with(
            "https://dir-station.invalid/live",
            "https://dir-logo.invalid/logo.png",
            true,
            |_, port| Ok(vec![std::net::SocketAddr::from(([192, 168, 1, 5], port))]),
            |_, _, _| unreachable!("refused before opening a socket"),
        )
        .unwrap_err();
        assert_eq!(err, RadioError::Refused);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classifies_station_artist_programme_and_filler_announcements() {
        let url = "https://jazz.example/live";
        assert_eq!(
            classify_announcement("Jazz FM", "Jazz FM - Smooth sounds all night", url),
            Announcement::Song {
                song: SongTitle { artist: "Jazz FM".into(), title: "Smooth sounds all night".into() },
                allow_online: false,
            }
        );
        assert_eq!(
            classify_announcement("Jazz FM", "Morning Show with Anna", url),
            Announcement::Other
        );
        for filler in [
            "Advertisement - Buy Now",
            "News - Top of the Hour",
            "Jingle - Jazz FM",
            "Jazz FM - Commercial Break",
            "Miles Davis - So What [ad]",
        ] {
            assert_eq!(classify_announcement("Jazz FM", filler, url), Announcement::Filler, "{filler}");
        }
    }

    #[test]
    fn bands_live_and_traffic_and_bad_break_are_songs() {
        let url = "https://rock.example/live";
        assert_eq!(
            parse_announced_song("Rock FM", "Live - Lightning Crashes", url),
            Some(SongTitle { artist: "Live".into(), title: "Lightning Crashes".into() })
        );
        assert_eq!(
            parse_announced_song("Rock FM", "Traffic - Dear Mr. Fantasy", url),
            Some(SongTitle { artist: "Traffic".into(), title: "Dear Mr. Fantasy".into() })
        );
        assert_eq!(
            parse_announced_song("Rock FM", "Artist - Bad Break", url),
            Some(SongTitle { artist: "Artist".into(), title: "Bad Break".into() })
        );
    }
}
