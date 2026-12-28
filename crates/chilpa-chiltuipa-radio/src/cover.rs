//! Online cover lookup for live radio announcements via MusicBrainz and the
//! Cover Art Archive (#375).
//!
//! Sends only the cleaned artist and song title directly to `musicbrainz.org`
//! (never the station name, URL, ads, news, or Chilpa's own services), keeps
//! a process-wide one-request-per-second limit on MusicBrainz, ranks matching
//! releases (official album by that artist, then single or EP, then compilation),
//! and fetches the 500 px front cover from `coverartarchive.org` (trying up to
//! three releases) with pinned DNS and hop-by-hop redirect checks.

use crate::{
    check_station_url, is_local_or_private_host_with, is_loopback_http, net, normalize_exact,
    plain, url_is_refused_service, RadioError, Result, SongTitle, MAX_TEXT,
};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// MusicBrainz web service v2 base URL.
pub const MUSICBRAINZ_API: &str = "https://musicbrainz.org/ws/2";
/// Cover Art Archive base URL.
pub const COVER_ART_URL: &str = "https://coverartarchive.org";
/// Project repository URL included in the non-personal User-Agent.
pub const REPOSITORY_URL: &str = "https://github.com/chiltuipa/chiltuipa";
/// Largest MusicBrainz recording search response accepted (bytes).
pub const MAX_MB_BYTES: usize = 2 * 1024 * 1024;
/// Largest cover image download accepted from the Cover Art Archive (bytes).
pub const MAX_COVER_BYTES: usize = 4 * 1024 * 1024;
/// Most candidate releases tried against the Cover Art Archive for one song.
pub const MAX_COVER_RELEASES: usize = 3;
/// Timeout for MusicBrainz and Cover Art Archive HTTP requests.
pub const COVER_TIMEOUT: Duration = Duration::from_secs(10);
/// Minimum spacing between MusicBrainz requests across the whole program.
pub const MUSICBRAINZ_PACE: Duration = Duration::from_millis(1_100);

/// Builds the non-personal User-Agent required by MusicBrainz:
/// `chiltuipa/<version> ( https://github.com/chiltuipa/chiltuipa )`.
pub fn cover_user_agent(program_version: &str) -> String {
    let ver = program_version.trim();
    let ver = if ver.is_empty() { env!("CARGO_PKG_VERSION") } else { ver };
    format!("chiltuipa/{ver} ( {REPOSITORY_URL} )")
}

/// Result of resolving an online cover for a radio song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnlineCoverHit {
    pub path: String,
    pub album: String,
    pub year: Option<i32>,
}

/// Outcome of an online cover search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnlineCoverOutcome {
    /// A cover was found and stored (or reused from disk cache).
    Found(OnlineCoverHit),
    /// Definitive miss: no matching recording or up to three releases had no front picture.
    Miss,
    /// Service unavailable, offline, cancelled, or network failure: do not cache as a miss.
    Transient(RadioError),
}

struct Pace {
    every: Duration,
    last: Mutex<Option<Instant>>,
}

impl Pace {
    const fn new(every: Duration) -> Self {
        Self { every, last: Mutex::new(None) }
    }

    fn wait(&self, stop: Option<&AtomicBool>) -> bool {
        loop {
            if stop.is_some_and(|s| s.load(Ordering::Acquire)) {
                return false;
            }
            let wait = {
                let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
                match *last {
                    Some(at) => {
                        let elapsed = at.elapsed();
                        if elapsed < self.every {
                            Some(self.every - elapsed)
                        } else {
                            *last = Some(Instant::now());
                            None
                        }
                    }
                    None => {
                        *last = Some(Instant::now());
                        None
                    }
                }
            };
            match wait {
                None => return true,
                Some(rem) => std::thread::sleep(rem.min(Duration::from_millis(50))),
            }
        }
    }

    fn note_finished(&self) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        *last = Some(Instant::now());
    }

    fn next_allowed(&self) -> Option<Instant> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.map(|at| at + self.every)
    }

    fn delay_for(&self, dur: Duration) {
        let now = Instant::now();
        let target = now + dur.max(self.every);
        let shifted = target.checked_sub(self.every).unwrap_or(now);
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        *last = Some(match *last {
            Some(prev) if prev > shifted => prev,
            _ => shifted,
        });
    }
}

static MUSICBRAINZ_LIMIT: Pace = Pace::new(MUSICBRAINZ_PACE);

/// Earliest instant when the next MusicBrainz request may start under the
/// cover lookup's 1.1 s pace (`None` if no MusicBrainz cover request ran yet).
pub fn musicbrainz_next_allowed() -> Option<Instant> {
    MUSICBRAINZ_LIMIT.next_allowed()
}

/// Records that another MusicBrainz caller (such as artist portrait lookup)
/// just started a request, so cover lookups also respect the 1.1 s pace.
pub fn musicbrainz_note_external_request() {
    MUSICBRAINZ_LIMIT.note_finished();
}

fn online_allowed_now() -> bool {
    let policy = chilpa_stream::network::current();
    !policy.offline && policy.musicbrainz
}

fn sleep_stoppable(dur: Duration, stop: Option<&AtomicBool>) -> bool {
    let deadline = Instant::now() + dur;
    loop {
        if stop.is_some_and(|s| s.load(Ordering::Acquire)) || !online_allowed_now() {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(50)));
    }
}

fn is_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(b),
        })
}

fn query_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '"' | ':' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '~' | '*' | '?' | '!' | '+' | '-' | '&' | '|' | '/'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn percent_encode(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            other => {
                let _ = write!(out, "%{other:02X}");
            }
        }
    }
    out
}

/// True when a parenthetical/bracketed/dashed suffix describes an edition,
/// mix, live performance, or featured guest rather than part of the song's name.
fn is_edition_or_feat_tag(tag: &str, allow_with: bool) -> bool {
    let norm = normalize_exact(tag);
    if norm.is_empty() {
        return false;
    }
    let mut words = norm.split_ascii_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    if matches!(first, "feat" | "ft" | "featuring") || (allow_with && first == "with") {
        return true;
    }
    let has_re_recorded = norm == "re recorded" || norm.contains(" re recorded");
    if has_re_recorded {
        return true;
    }
    norm.split_ascii_whitespace().any(|w| {
        matches!(
            w,
            "remaster"
                | "remastered"
                | "remastering"
                | "live"
                | "acoustic"
                | "unplugged"
                | "instrumental"
                | "mono"
                | "stereo"
                | "explicit"
                | "clean"
                | "demo"
                | "reissue"
                | "rerecorded"
                | "edit"
                | "mix"
                | "version"
                | "remix"
                | "remixes"
                | "deluxe"
                | "bonus"
                | "anniversary"
                | "edition"
        )
    })
}

fn find_inline_feat(text: &str) -> Option<(usize, usize)> {
    let lower = text.to_ascii_lowercase();
    for marker in [", feat. ", ", feat ", ", ft. ", ", ft ", " feat. ", " feat ", " ft. ", " ft ", " featuring "] {
        if let Some(pos) = lower.find(marker) {
            if pos > 0 {
                return Some((pos, pos + marker.len()));
            }
        }
    }
    None
}

/// Strips trailing edition/live/mix/feat annotations from a song title while
/// preserving meaningful subtitles like `(Part 2)`.
pub fn strip_title_annotations(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        let mut stripped = false;
        if s.ends_with(')') {
            if let Some(open) = s.rfind('(') {
                let prefix = s[..open].trim_end();
                let inner = &s[open + 1..s.len() - 1];
                if !prefix.is_empty() && is_edition_or_feat_tag(inner, true) {
                    s = prefix.to_string();
                    stripped = true;
                }
            }
        }
        if !stripped && s.ends_with(']') {
            if let Some(open) = s.rfind('[') {
                let prefix = s[..open].trim_end();
                let inner = &s[open + 1..s.len() - 1];
                if !prefix.is_empty() && is_edition_or_feat_tag(inner, true) {
                    s = prefix.to_string();
                    stripped = true;
                }
            }
        }
        if !stripped {
            for sep in [" - ", " \u{2013} ", " \u{2014} "] {
                if let Some((head, tail)) = s.rsplit_once(sep) {
                    let prefix = head.trim_end();
                    if !prefix.is_empty() && is_edition_or_feat_tag(tail, false) {
                        s = prefix.to_string();
                        stripped = true;
                        break;
                    }
                }
            }
        }
        if !stripped {
            if let Some((pos, _)) = find_inline_feat(&s) {
                let prefix = s[..pos].trim_end();
                if !prefix.is_empty() {
                    s = prefix.to_string();
                    stripped = true;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    s
}

/// Strips trailing `(feat. ...)` / `[feat. ...]` and inline `feat.` / `ft.` / `featuring`
/// from an artist name, returning `(primary, featured_remainder)`.
pub fn split_artist_feat(raw: &str) -> (String, Option<String>) {
    let mut s = raw.trim().to_string();
    let mut feat: Option<String> = None;
    loop {
        let mut stripped = false;
        if s.ends_with(')') {
            if let Some(open) = s.rfind('(') {
                let prefix = s[..open].trim_end();
                let inner = &s[open + 1..s.len() - 1];
                let norm = normalize_exact(inner);
                if !prefix.is_empty()
                    && matches!(norm.split_ascii_whitespace().next(), Some("feat" | "ft" | "featuring"))
                {
                    feat = Some(inner.to_string());
                    s = prefix.to_string();
                    stripped = true;
                }
            }
        }
        if !stripped && s.ends_with(']') {
            if let Some(open) = s.rfind('[') {
                let prefix = s[..open].trim_end();
                let inner = &s[open + 1..s.len() - 1];
                let norm = normalize_exact(inner);
                if !prefix.is_empty()
                    && matches!(norm.split_ascii_whitespace().next(), Some("feat" | "ft" | "featuring"))
                {
                    feat = Some(inner.to_string());
                    s = prefix.to_string();
                    stripped = true;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    if let Some((pos, end)) = find_inline_feat(&s) {
        let prefix = s[..pos].trim_end().to_string();
        let rest = s[end..].trim().to_string();
        if !prefix.is_empty() {
            return (prefix, (!rest.is_empty()).then_some(rest).or(feat));
        }
    }
    (s, feat)
}

#[derive(Clone, Debug)]
struct CreditPart {
    credit_name: String,
    artist_name: String,
    artist_id: String,
    join: String,
}

fn parse_credits(value: &Value) -> Vec<CreditPart> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let artist_name = c["artist"]["name"].as_str().unwrap_or_default().trim().to_string();
            let credit_name = c["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&artist_name)
                .to_string();
            if credit_name.is_empty() && artist_name.is_empty() {
                return None;
            }
            let artist_id = c["artist"]["id"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
            let join = c["joinphrase"].as_str().unwrap_or_default().to_string();
            Some(CreditPart { credit_name, artist_name, artist_id, join })
        })
        .collect()
}

fn join_credits(parts: &[CreditPart], canonical: bool) -> String {
    let mut out = String::new();
    for part in parts {
        let name = if canonical && !part.artist_name.is_empty() {
            &part.artist_name
        } else {
            &part.credit_name
        };
        out.push_str(name);
        out.push_str(&part.join);
    }
    out
}

/// Checks whether a MusicBrainz recording title matches the announced title
/// using strict `normalize_exact` equality, allowing trailing edition/live/feat
/// annotations.
pub fn title_matches(want_title: &str, got_title: &str) -> bool {
    let want_exact = normalize_exact(want_title);
    let got_exact = normalize_exact(got_title);
    if want_exact.is_empty() || got_exact.is_empty() {
        return false;
    }
    if want_exact == got_exact {
        return true;
    }
    let want_base = normalize_exact(&strip_title_annotations(want_title));
    let got_base = normalize_exact(&strip_title_annotations(got_title));
    !want_base.is_empty() && want_base == got_base
}

fn artist_matches_credits(want_artist: &str, credits: &[CreditPart]) -> bool {
    if credits.is_empty() {
        return false;
    }
    let want_exact = normalize_exact(want_artist);
    if want_exact.is_empty() {
        return false;
    }
    let (want_primary_raw, want_feat) = split_artist_feat(want_artist);
    let want_primary = normalize_exact(&want_primary_raw);

    for canonical in [false, true] {
        let joined = join_credits(credits, canonical);
        let got_exact = normalize_exact(&joined);
        if got_exact == want_exact {
            return true;
        }
        let (got_primary_raw, _) = split_artist_feat(&joined);
        let got_primary = normalize_exact(&got_primary_raw);
        if !want_primary.is_empty() && got_primary == want_primary {
            return true;
        }
    }

    // If the station announced `Primary feat. Guest` and MusicBrainz joined
    // the two credits with ` & ` or `, `, require the first credit to match
    // `Primary` and another credit to match `Guest`.
    if let Some(feat_raw) = want_feat {
        let feat_norm = normalize_exact(&feat_raw);
        if !want_primary.is_empty() && !feat_norm.is_empty() && credits.len() >= 2 {
            let first = &credits[0];
            let first_ok = normalize_exact(&first.credit_name) == want_primary
                || normalize_exact(&first.artist_name) == want_primary;
            let guest_ok = credits[1..].iter().any(|c| {
                normalize_exact(&c.credit_name) == feat_norm
                    || normalize_exact(&c.artist_name) == feat_norm
            });
            if first_ok && guest_ok {
                return true;
            }
        }
    }

    false
}

/// Checks whether a MusicBrainz artist credit matches the announced artist name.
#[cfg(test)]
pub fn artist_matches(want_artist: &str, mb_artist_credit: &Value) -> bool {
    let credits = parse_credits(mb_artist_credit);
    artist_matches_credits(want_artist, &credits)
}

/// Builds the MusicBrainz recording search URL for `song` at `mb_api`.
pub fn build_recording_search_url(mb_api: &str, song: &SongTitle) -> Option<String> {
    let checked = check_station_url(mb_api).ok()?;
    if (!checked.starts_with("https://") && !is_loopback_http(&checked))
        || url_is_refused_service(&checked)
    {
        return None;
    }
    let (primary_artist, _) = split_artist_feat(&song.artist);
    let base_title = strip_title_annotations(&song.title);
    if normalize_exact(&primary_artist).is_empty() || normalize_exact(&base_title).is_empty() {
        return None;
    }
    let query = format!(
        "recording:\"{}\" AND artist:\"{}\" AND status:official",
        query_escape(&base_title),
        query_escape(&primary_artist)
    );
    let base = checked.trim_end_matches('/');
    Some(format!("{base}/recording?query={}&fmt=json&limit=50", percent_encode(&query)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateRelease {
    pub id: String,
    pub release_group_id: Option<String>,
    pub album: String,
    pub year: Option<i32>,
    rank: (u8, bool, u8, bool, bool, String, u8, usize),
}

fn parse_year(date: &str) -> Option<i32> {
    let prefix = date.trim().get(..4)?;
    if !prefix.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y: i32 = prefix.parse().ok()?;
    (1850..=2100).contains(&y).then_some(y)
}

fn is_various_artists(credits: &[CreditPart]) -> bool {
    credits.iter().any(|c| {
        c.artist_id == "89ad4ac3-39f7-470e-963a-56509c546377"
            || normalize_exact(&c.artist_name) == "various artists"
            || normalize_exact(&c.credit_name) == "various artists"
    })
}

/// Filters MusicBrainz recording search JSON to exact artist+title matches and
/// ranks candidate releases: Official studio/album by that artist > Single/EP >
/// Compilation > non-official. Returns at most all unique ranked releases (caller
/// caps Cover Art Archive attempts at [`MAX_COVER_RELEASES`]).
pub fn parse_and_rank_releases(song: &SongTitle, mb_json: &[u8]) -> Result<Vec<CandidateRelease>> {
    let doc: Value = serde_json::from_slice(mb_json).map_err(|_| RadioError::SearchFailed)?;
    let recordings = doc["recordings"].as_array().ok_or(RadioError::SearchFailed)?;
    let title_wants_live = normalize_exact(&song.title)
        .split_ascii_whitespace()
        .any(|w| w == "live");

    let mut best_by_id: HashMap<String, CandidateRelease> = HashMap::new();
    let mut seq = 0usize;

    for rec in recordings {
        let rec_title = rec["title"].as_str().unwrap_or_default();
        if !title_matches(&song.title, rec_title) {
            continue;
        }
        let rec_credits = parse_credits(&rec["artist-credit"]);
        if !artist_matches_credits(&song.artist, &rec_credits) {
            continue;
        }
        let rec_score = rec["score"].as_u64().unwrap_or(0).min(100) as u8;

        for rel in rec["releases"].as_array().into_iter().flatten() {
            let id = rel["id"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
            if !is_uuid(&id) {
                continue;
            }
            let status = rel["status"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
            if matches!(status.as_str(), "bootleg" | "withdrawn" | "cancelled" | "pseudo-release") {
                continue;
            }
            let is_official = status == "official";

            let rg = &rel["release-group"];
            let primary_type = rg["primary-type"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
            let secondary_types: Vec<String> = rg["secondary-types"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_ascii_lowercase()))
                .collect();

            let is_compilation = secondary_types
                .iter()
                .any(|s| matches!(s.as_str(), "compilation" | "dj-mix" | "mixtape/street"));
            let is_non_studio = secondary_types.iter().any(|s| {
                matches!(
                    s.as_str(),
                    "live" | "remix" | "soundtrack" | "spokenword" | "interview" | "audiobook" | "audio drama" | "demo"
                )
            });

            let rel_credits = parse_credits(&rel["artist-credit"]);
            let is_va = is_various_artists(&rel_credits);
            let by_artist = !is_va
                && (rel_credits.is_empty() || artist_matches_credits(&song.artist, &rel_credits));

            let tier = if is_official && by_artist && !is_compilation && primary_type == "album" && (!is_non_studio || title_wants_live) {
                0
            } else if is_official && by_artist && !is_compilation && primary_type == "album" {
                1
            } else if is_official && by_artist && !is_compilation && matches!(primary_type.as_str(), "single" | "ep") {
                2
            } else if is_official && (is_compilation || is_va || !by_artist) {
                3
            } else if is_official {
                4
            } else {
                5
            };

            let type_order = match primary_type.as_str() {
                "album" => 0,
                "ep" => 1,
                "single" => 2,
                "other" => 3,
                "broadcast" => 4,
                _ => 5,
            };

            let rg_id = rg["id"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
            let release_group_id = is_uuid(&rg_id).then_some(rg_id);
            let date_raw = rel["date"].as_str().unwrap_or_default().trim();
            let first_date = rg["first-release-date"].as_str().unwrap_or_default().trim();
            // Release `date` can be a reissue pressing; only use `first-release-date`
            // when present so a pressing date is never shown as the album's year.
            let year = parse_year(first_date);
            let undated = date_raw.is_empty();
            let date_key = if undated { String::from("9999") } else { date_raw.to_string() };

            let album_raw = rel["title"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| rg["title"].as_str())
                .unwrap_or_default();
            let album = plain(album_raw.trim(), MAX_TEXT);

            let rank = (
                tier,
                !by_artist,
                type_order,
                if title_wants_live { false } else { is_non_studio },
                undated,
                date_key,
                u8::MAX - rec_score,
                seq,
            );
            seq += 1;

            let cand = CandidateRelease { id: id.clone(), release_group_id, album, year, rank };
            match best_by_id.get(&id) {
                Some(prev) if prev.rank <= cand.rank => {}
                _ => {
                    best_by_id.insert(id, cand);
                }
            }
        }
    }

    let mut list: Vec<CandidateRelease> = best_by_id.into_values().collect();
    list.sort_by(|a, b| a.rank.cmp(&b.rank));
    Ok(list)
}

fn check_endpoint_allowed(endpoint: &str) -> Result<bool> {
    let checked = check_station_url(endpoint)?;
    if (!checked.starts_with("https://") && !is_loopback_http(&checked))
        || url_is_refused_service(&checked)
    {
        return Err(RadioError::Refused);
    }
    Ok(checked.starts_with("https://"))
}

fn retry_after_secs(reply: &net::OpenResponse, default_secs: u64, max_secs: u64) -> Duration {
    let secs = reply
        .headers
        .get("retry-after")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|s| *s > 0)
        .unwrap_or(default_secs)
        .min(max_secs);
    Duration::from_secs(secs)
}

/// Fetches an online cover for `song` from MusicBrainz and the Cover Art Archive
/// using the default public services (`musicbrainz.org` and `coverartarchive.org`).
pub fn fetch_song_cover(
    song: &SongTitle,
    program_version: &str,
    stop: Option<&AtomicBool>,
    cache_lookup: impl FnMut(&str) -> Option<String>,
    cache_store: impl FnMut(&str, &[u8]) -> Option<String>,
) -> OnlineCoverOutcome {
    fetch_song_cover_at(
        MUSICBRAINZ_API,
        COVER_ART_URL,
        song,
        program_version,
        stop,
        cache_lookup,
        cache_store,
    )
}

/// Fetches an online cover for `song` from `mb_api` and `caa_url`, checking
/// `cache_lookup` before downloading cover bytes and calling `cache_store` to
/// validate and persist downloaded images.
pub fn fetch_song_cover_at(
    mb_api: &str,
    caa_url: &str,
    song: &SongTitle,
    program_version: &str,
    stop: Option<&AtomicBool>,
    cache_lookup: impl FnMut(&str) -> Option<String>,
    cache_store: impl FnMut(&str, &[u8]) -> Option<String>,
) -> OnlineCoverOutcome {
    let ua = cover_user_agent(program_version);
    fetch_song_cover_with(
        mb_api,
        caa_url,
        song,
        stop,
        net::system_lookup,
        |url, addrs, opts| net::open_once_pinned_with(url, addrs, opts, Some(&ua), COVER_TIMEOUT),
        cache_lookup,
        cache_store,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fetch_song_cover_with<F, O>(
    mb_api: &str,
    caa_url: &str,
    song: &SongTitle,
    stop: Option<&AtomicBool>,
    mut lookup: F,
    mut open: O,
    mut cache_lookup: impl FnMut(&str) -> Option<String>,
    mut cache_store: impl FnMut(&str, &[u8]) -> Option<String>,
) -> OnlineCoverOutcome
where
    F: FnMut(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
    O: FnMut(&str, Vec<std::net::SocketAddr>, &net::RequestOptions<'_>) -> Result<net::OpenResponse>,
{
    if !online_allowed_now() {
        return OnlineCoverOutcome::Transient(RadioError::Offline);
    }
    if stop.is_some_and(|s| s.load(Ordering::Acquire)) {
        return OnlineCoverOutcome::Transient(RadioError::Timeout);
    }
    if check_endpoint_allowed(mb_api).is_err() || check_endpoint_allowed(caa_url).is_err() {
        return OnlineCoverOutcome::Transient(RadioError::Refused);
    }
    let Some(mb_url) = build_recording_search_url(mb_api, song) else {
        return OnlineCoverOutcome::Miss;
    };

    let mb_json = match fetch_musicbrainz_json(&mb_url, stop, &mut lookup, &mut open) {
        Ok(bytes) => bytes,
        Err(RadioError::NotFound) => return OnlineCoverOutcome::Miss,
        Err(err) => return OnlineCoverOutcome::Transient(err),
    };

    let Ok(candidates) = parse_and_rank_releases(song, &mb_json) else {
        return OnlineCoverOutcome::Transient(RadioError::SearchFailed);
    };
    if candidates.is_empty() {
        return OnlineCoverOutcome::Miss;
    }

    let caa_base = caa_url.trim_end_matches('/');
    let mut saw_transient = false;
    let mut transient_err = RadioError::NoNetwork;

    for cand in candidates.into_iter().take(MAX_COVER_RELEASES) {
        if stop.is_some_and(|s| s.load(Ordering::Acquire)) {
            return OnlineCoverOutcome::Transient(RadioError::Timeout);
        }
        let front_url = format!("{caa_base}/release/{}/front-500", cand.id);
        if let Some(path) = cache_lookup(&front_url) {
            let year = cand.year.or_else(|| {
                cand.release_group_id
                    .as_deref()
                    .and_then(|rg_id| fetch_release_group_first_year(mb_api, rg_id, stop, &mut lookup, &mut open))
            });
            return OnlineCoverOutcome::Found(OnlineCoverHit {
                path,
                album: cand.album,
                year,
            });
        }
        if !online_allowed_now() {
            return OnlineCoverOutcome::Transient(RadioError::Offline);
        }
        match fetch_caa_image(&front_url, &mut lookup, &mut open) {
            Ok(Some(bytes)) => {
                if let Some(path) = cache_store(&front_url, &bytes) {
                    let year = cand.year.or_else(|| {
                        cand.release_group_id.as_deref().and_then(|rg_id| {
                            fetch_release_group_first_year(mb_api, rg_id, stop, &mut lookup, &mut open)
                        })
                    });
                    return OnlineCoverOutcome::Found(OnlineCoverHit {
                        path,
                        album: cand.album,
                        year,
                    });
                }
                saw_transient = true;
                transient_err = RadioError::SaveFailed;
            }
            Ok(None) => {}
            Err(err) => {
                if err == RadioError::Offline {
                    return OnlineCoverOutcome::Transient(err);
                }
                saw_transient = true;
                transient_err = err;
            }
        }
    }

    if saw_transient {
        OnlineCoverOutcome::Transient(transient_err)
    } else {
        OnlineCoverOutcome::Miss
    }
}

fn build_release_group_url(mb_api: &str, rg_id: &str) -> Option<String> {
    if !is_uuid(rg_id) {
        return None;
    }
    let checked = check_station_url(mb_api).ok()?;
    if (!checked.starts_with("https://") && !is_loopback_http(&checked))
        || url_is_refused_service(&checked)
    {
        return None;
    }
    let base = checked.trim_end_matches('/');
    Some(format!("{base}/release-group/{rg_id}?fmt=json"))
}

/// Fetches the release group's `first-release-date` via one paced MusicBrainz request.
/// Failure leaves the year as `None` rather than guessing from a reissue pressing.
fn fetch_release_group_first_year<F, O>(
    mb_api: &str,
    rg_id: &str,
    stop: Option<&AtomicBool>,
    lookup: &mut F,
    open: &mut O,
) -> Option<i32>
where
    F: FnMut(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
    O: FnMut(&str, Vec<std::net::SocketAddr>, &net::RequestOptions<'_>) -> Result<net::OpenResponse>,
{
    let url = build_release_group_url(mb_api, rg_id)?;
    if !online_allowed_now() || !MUSICBRAINZ_LIMIT.wait(stop) || !online_allowed_now() {
        return None;
    }
    let opts = net::RequestOptions {
        accept: "application/json",
        icy_metadata: false,
        body_read_timeout: Some(COVER_TIMEOUT),
        stop: None,
        active_socket: None,
    };
    let mut public = !is_local_or_private_host_with(&url, &mut *lookup);
    let reply = net::follow_redirects_with(&url, &mut public, &opts, &mut *lookup, &mut *open);
    MUSICBRAINZ_LIMIT.note_finished();
    let reply = reply.ok()?;
    if !(200..300).contains(&reply.status) {
        return None;
    }
    let bytes = net::read_bounded_body(reply.body, MAX_MB_BYTES, COVER_TIMEOUT, RadioError::SearchFailed).ok()?;
    let doc: Value = serde_json::from_slice(&bytes).ok()?;
    parse_year(doc["first-release-date"].as_str().unwrap_or_default())
}

fn fetch_musicbrainz_json<F, O>(
    mb_url: &str,
    stop: Option<&AtomicBool>,
    lookup: &mut F,
    open: &mut O,
) -> Result<Vec<u8>>
where
    F: FnMut(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
    O: FnMut(&str, Vec<std::net::SocketAddr>, &net::RequestOptions<'_>) -> Result<net::OpenResponse>,
{
    let opts = net::RequestOptions {
        accept: "application/json",
        icy_metadata: false,
        body_read_timeout: Some(COVER_TIMEOUT),
        stop: None,
        active_socket: None,
    };
    let mut attempts = 0usize;
    loop {
        if !online_allowed_now() {
            return Err(RadioError::Offline);
        }
        if !MUSICBRAINZ_LIMIT.wait(stop) {
            return Err(RadioError::Timeout);
        }
        if !online_allowed_now() {
            return Err(RadioError::Offline);
        }
        let mut public = !is_local_or_private_host_with(mb_url, &mut *lookup);
        let reply = net::follow_redirects_with(mb_url, &mut public, &opts, &mut *lookup, &mut *open);
        MUSICBRAINZ_LIMIT.note_finished();
        let reply = match reply {
            Ok(r) => r,
            Err(err) => {
                attempts += 1;
                if attempts >= 2 || err == RadioError::Offline || err == RadioError::Refused {
                    return Err(err);
                }
                if !sleep_stoppable(Duration::from_secs(1), stop) {
                    return Err(RadioError::Timeout);
                }
                continue;
            }
        };
        if (200..300).contains(&reply.status) {
            return net::read_bounded_body(reply.body, MAX_MB_BYTES, COVER_TIMEOUT, RadioError::SearchFailed);
        }
        if reply.status == 404 {
            return Err(RadioError::NotFound);
        }
        if reply.status == 429 || reply.status == 503 {
            attempts += 1;
            let wait = retry_after_secs(&reply, attempts as u64, 5);
            if attempts >= 3 {
                MUSICBRAINZ_LIMIT.delay_for(wait);
                return Err(RadioError::NoNetwork);
            }
            drop(reply);
            if !sleep_stoppable(wait, stop) {
                return Err(RadioError::Timeout);
            }
            continue;
        }
        return Err(crate::status_error(reply.status));
    }
}

fn fetch_caa_image<F, O>(url: &str, lookup: &mut F, open: &mut O) -> Result<Option<Vec<u8>>>
where
    F: FnMut(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
    O: FnMut(&str, Vec<std::net::SocketAddr>, &net::RequestOptions<'_>) -> Result<net::OpenResponse>,
{
    let opts = net::RequestOptions {
        accept: "image/jpeg, image/png, image/*;q=0.5",
        icy_metadata: false,
        body_read_timeout: Some(COVER_TIMEOUT),
        stop: None,
        active_socket: None,
    };
    let mut public = !is_local_or_private_host_with(url, &mut *lookup);
    let reply = net::follow_redirects_with(url, &mut public, &opts, &mut *lookup, &mut *open)?;
    if reply.status == 404 || reply.status == 410 {
        return Ok(None);
    }
    if !(200..300).contains(&reply.status) {
        return Err(crate::status_error(reply.status));
    }
    if let Some(ct) = reply.headers.get("content-type") {
        let mime = ct.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        if (!mime.is_empty() && !mime.starts_with("image/") && mime != "application/octet-stream")
            || mime == "image/svg+xml"
        {
            return Ok(None);
        }
    }
    let bytes = net::read_bounded_body(reply.body, MAX_COVER_BYTES, COVER_TIMEOUT, RadioError::NotStation)?;
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::net::SocketAddr;

    #[test]
    fn user_agent_has_name_version_and_repo_without_personal_info() {
        let ua = cover_user_agent("0.5.0");
        assert_eq!(ua, "chiltuipa/0.5.0 ( https://github.com/chiltuipa/chiltuipa )");
    }

    #[test]
    fn strips_edition_and_feat_annotations_without_dropping_real_subtitles() {
        assert_eq!(strip_title_annotations("Bohemian Rhapsody (Remastered 2011)"), "Bohemian Rhapsody");
        assert_eq!(strip_title_annotations("Get Lucky (Radio Edit)"), "Get Lucky");
        assert_eq!(strip_title_annotations("Get Lucky (feat. Pharrell Williams) [Radio Edit]"), "Get Lucky");
        assert_eq!(strip_title_annotations("Smells Like Teen Spirit - Live"), "Smells Like Teen Spirit");
        assert_eq!(strip_title_annotations("Hotel California (Live at the Forum, 1976)"), "Hotel California");
        assert_eq!(strip_title_annotations("Billie Jean - 2008 Remaster"), "Billie Jean");
        assert_eq!(strip_title_annotations("Get Lucky feat. Pharrell Williams"), "Get Lucky");
        // Meaningful subtitles stay intact.
        assert_eq!(strip_title_annotations("Another Brick in the Wall (Part 2)"), "Another Brick in the Wall (Part 2)");
        assert_eq!(strip_title_annotations("(I Can't Get No) Satisfaction"), "(I Can't Get No) Satisfaction");
        assert_eq!(strip_title_annotations("Live and Let Die"), "Live and Let Die");
    }

    #[test]
    fn strict_matching_allows_feat_and_remastered_and_refuses_other_artists() {
        assert!(title_matches("Bohemian Rhapsody (Remastered 2011)", "Bohemian Rhapsody"));
        assert!(title_matches("Get Lucky (Radio Edit)", "Get Lucky"));
        assert!(!title_matches("Hurt", "Hurt Me"));
        assert!(!title_matches("Another Brick in the Wall (Part 2)", "Another Brick in the Wall"));

        let daft = serde_json::json!([
            {"name": "Daft Punk", "joinphrase": " feat. ", "artist": {"id": "1", "name": "Daft Punk"}},
            {"name": "Pharrell Williams", "joinphrase": "", "artist": {"id": "2", "name": "Pharrell Williams"}}
        ]);
        assert!(artist_matches("Daft Punk", &daft));
        assert!(artist_matches("Daft Punk feat. Pharrell Williams", &daft));
        assert!(!artist_matches("Pharrell Williams", &daft));

        let maiden = serde_json::json!([
            {"name": "Iron Maidens", "joinphrase": "", "artist": {"id": "3", "name": "Iron Maidens"}}
        ]);
        assert!(!artist_matches("Iron Maiden", &maiden));

        let simon_garfunkel = serde_json::json!([
            {"name": "Simon & Garfunkel", "joinphrase": "", "artist": {"id": "4", "name": "Simon & Garfunkel"}}
        ]);
        assert!(!artist_matches("Simon", &simon_garfunkel));
    }

    #[test]
    fn ranks_official_album_ahead_of_single_and_compilation() {
        let song = SongTitle { artist: "Miles Davis".into(), title: "So What".into() };
        let json = serde_json::json!({
            "recordings": [{
                "id": "r1",
                "score": 100,
                "title": "So What",
                "artist-credit": [{"name": "Miles Davis", "joinphrase": "", "artist": {"id": "a1", "name": "Miles Davis"}}],
                "releases": [
                    {
                        "id": "11111111-1111-4111-8111-111111111111",
                        "title": "Best of Jazz",
                        "status": "Official",
                        "date": "2001",
                        "artist-credit": [{"name": "Various Artists", "joinphrase": "", "artist": {"id": "89ad4ac3-39f7-470e-963a-56509c546377", "name": "Various Artists"}}],
                        "release-group": {"id": "g1", "primary-type": "Album", "secondary-types": ["Compilation"]}
                    },
                    {
                        "id": "22222222-2222-4222-8222-222222222222",
                        "title": "So What (Single)",
                        "status": "Official",
                        "date": "1960",
                        "artist-credit": [{"name": "Miles Davis", "joinphrase": "", "artist": {"id": "a1", "name": "Miles Davis"}}],
                        "release-group": {"id": "g2", "primary-type": "Single", "secondary-types": []}
                    },
                    {
                        "id": "33333333-3333-4333-8333-333333333333",
                        "title": "Kind of Blue",
                        "status": "Official",
                        "date": "1959-08-17",
                        "artist-credit": [{"name": "Miles Davis", "joinphrase": "", "artist": {"id": "a1", "name": "Miles Davis"}}],
                        "release-group": {"id": "g3", "primary-type": "Album", "secondary-types": [], "first-release-date": "1959-08-17"}
                    },
                    {
                        "id": "44444444-4444-4444-8444-444444444444",
                        "title": "Bootleg Tape",
                        "status": "Bootleg",
                        "date": "1959",
                        "artist-credit": [{"name": "Miles Davis", "joinphrase": "", "artist": {"id": "a1", "name": "Miles Davis"}}],
                        "release-group": {"id": "g4", "primary-type": "Album", "secondary-types": []}
                    }
                ]
            }]
        })
        .to_string();
        let ranked = parse_and_rank_releases(&song, json.as_bytes()).unwrap();
        let ids: Vec<&str> = ranked.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "33333333-3333-4333-8333-333333333333",
                "22222222-2222-4222-8222-222222222222",
                "11111111-1111-4111-8111-111111111111",
            ]
        );
        assert_eq!(ranked[0].album, "Kind of Blue");
        assert_eq!(ranked[0].year, Some(1959));
    }

    #[test]
    fn caa_redirect_to_private_address_is_refused_while_archive_org_is_allowed() {
        let prev = chilpa_stream::network::current();
        chilpa_stream::network::configure(chilpa_stream::network::Policy {
            offline: false,
            musicbrainz: true,
            ..prev
        });

        let mb_body = serde_json::json!({
            "recordings": [{
                "id": "r1",
                "score": 100,
                "title": "So What",
                "artist-credit": [{"name": "Miles Davis", "joinphrase": "", "artist": {"id": "a1", "name": "Miles Davis"}}],
                "releases": [{
                    "id": "33333333-3333-4333-8333-333333333333",
                    "title": "Kind of Blue",
                    "status": "Official",
                    "date": "1959",
                    "release-group": {"id": "g3", "primary-type": "Album", "secondary-types": [], "first-release-date": "1959"}
                }]
            }]
        })
        .to_string();

        // Redirect from coverartarchive.org -> 127.0.0.1 must be refused before opening socket.
        let mut opened_private = false;
        let out = fetch_song_cover_with(
            MUSICBRAINZ_API,
            COVER_ART_URL,
            &SongTitle { artist: "Miles Davis".into(), title: "So What".into() },
            None,
            |host, port| {
                if host == "rebind.invalid" {
                    Ok(vec![SocketAddr::from(([127, 0, 0, 1], port))])
                } else {
                    Ok(vec![SocketAddr::from(([93, 184, 216, 34], port))])
                }
            },
            |url, _, _| {
                if url.contains("musicbrainz.org") {
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 200,
                        headers: BTreeMap::new(),
                        body: ureq::Body::builder().data(mb_body.clone()),
                        private: false,
                    })
                } else if url.contains("coverartarchive.org") {
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 307,
                        headers: BTreeMap::from([("location".into(), "https://rebind.invalid/secret.jpg".into())]),
                        body: ureq::Body::builder().data(""),
                        private: false,
                    })
                } else {
                    opened_private = true;
                    unreachable!("private redirect target must not be opened");
                }
            },
            |_| None,
            |_, _| Some("cached.jpg".into()),
        );
        assert!(!opened_private);
        assert!(matches!(out, OnlineCoverOutcome::Transient(_)));

        // Redirect from coverartarchive.org -> archive.org host succeeds.
        let out_ok = fetch_song_cover_with(
            MUSICBRAINZ_API,
            COVER_ART_URL,
            &SongTitle { artist: "Miles Davis".into(), title: "So What".into() },
            None,
            |_, port| Ok(vec![SocketAddr::from(([93, 184, 216, 34], port))]),
            |url, _, _| {
                if url.contains("musicbrainz.org") {
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 200,
                        headers: BTreeMap::new(),
                        body: ureq::Body::builder().data(mb_body.clone()),
                        private: false,
                    })
                } else if url.contains("coverartarchive.org") {
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 307,
                        headers: BTreeMap::from([("location".into(), "https://ia800100.us.archive.org/1/cover.jpg".into())]),
                        body: ureq::Body::builder().data(""),
                        private: false,
                    })
                } else if url.contains("archive.org") {
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 200,
                        headers: BTreeMap::from([("content-type".into(), "image/jpeg".into())]),
                        body: ureq::Body::builder().data("JPEGDATA"),
                        private: false,
                    })
                } else {
                    unreachable!("unexpected url {url}");
                }
            },
            |_| None,
            |_, bytes| {
                assert_eq!(bytes, b"JPEGDATA");
                Some("/cache/cover.jpg".into())
            },
        );
        assert_eq!(
            out_ok,
            OnlineCoverOutcome::Found(OnlineCoverHit {
                path: "/cache/cover.jpg".into(),
                album: "Kind of Blue".into(),
                year: Some(1959),
            })
        );

        chilpa_stream::network::configure(prev);
    }

    #[test]
    fn reissue_date_without_first_release_date_leaves_year_empty() {
        let song = SongTitle { artist: "Queen".into(), title: "Bohemian Rhapsody".into() };
        let json = serde_json::json!({
            "recordings": [{
                "id": "r1",
                "score": 100,
                "title": "Bohemian Rhapsody",
                "artist-credit": [{"name": "Queen", "joinphrase": "", "artist": {"id": "a1", "name": "Queen"}}],
                "releases": [{
                    "id": "33333333-3333-4333-8333-333333333333",
                    "title": "A Night at the Opera",
                    "status": "Official",
                    "date": "2005",
                    "release-group": {
                        "id": "12345678-1234-4123-8123-1234567890ab",
                        "primary-type": "Album",
                        "secondary-types": []
                    }
                }]
            }]
        })
        .to_string();
        let ranked = parse_and_rank_releases(&song, json.as_bytes()).unwrap();
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].album, "A Night at the Opera");
        assert_eq!(ranked[0].year, None, "reissue date must not be treated as the album's first release year");
    }

    #[test]
    fn stop_flag_after_mb_answer_skips_caa_downloads() {
        let prev = chilpa_stream::network::current();
        chilpa_stream::network::configure(chilpa_stream::network::Policy {
            offline: false,
            musicbrainz: true,
            ..prev
        });

        let mb_body = serde_json::json!({
            "recordings": [{
                "id": "r1",
                "score": 100,
                "title": "So What",
                "artist-credit": [{"name": "Miles Davis", "joinphrase": "", "artist": {"id": "a1", "name": "Miles Davis"}}],
                "releases": [{
                    "id": "33333333-3333-4333-8333-333333333333",
                    "title": "Kind of Blue",
                    "status": "Official",
                    "release-group": {"id": "g3", "primary-type": "Album", "secondary-types": []}
                }]
            }]
        })
        .to_string();

        let stop = AtomicBool::new(false);
        let mut caa_calls = 0usize;
        let out = fetch_song_cover_with(
            MUSICBRAINZ_API,
            COVER_ART_URL,
            &SongTitle { artist: "Miles Davis".into(), title: "So What".into() },
            Some(&stop),
            |_, port| Ok(vec![SocketAddr::from(([93, 184, 216, 34], port))]),
            |url, _, _| {
                if url.contains("musicbrainz.org") {
                    stop.store(true, Ordering::Release);
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 200,
                        headers: BTreeMap::new(),
                        body: ureq::Body::builder().data(mb_body.clone()),
                        private: false,
                    })
                } else {
                    caa_calls += 1;
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 404,
                        headers: BTreeMap::new(),
                        body: ureq::Body::builder().data(""),
                        private: false,
                    })
                }
            },
            |_| None,
            |_, _| None,
        );
        assert_eq!(caa_calls, 0, "stop set after MB answer must skip CAA downloads");
        assert!(matches!(out, OnlineCoverOutcome::Transient(_)));
        chilpa_stream::network::configure(prev);
    }

    #[test]
    fn cache_store_failure_returns_transient_instead_of_miss() {
        let prev = chilpa_stream::network::current();
        chilpa_stream::network::configure(chilpa_stream::network::Policy {
            offline: false,
            musicbrainz: true,
            ..prev
        });

        let mb_body = serde_json::json!({
            "recordings": [{
                "id": "r1",
                "score": 100,
                "title": "So What",
                "artist-credit": [{"name": "Miles Davis", "joinphrase": "", "artist": {"id": "a1", "name": "Miles Davis"}}],
                "releases": [{
                    "id": "33333333-3333-4333-8333-333333333333",
                    "title": "Kind of Blue",
                    "status": "Official",
                    "release-group": {"id": "g3", "primary-type": "Album", "secondary-types": []}
                }]
            }]
        })
        .to_string();

        let out = fetch_song_cover_with(
            MUSICBRAINZ_API,
            COVER_ART_URL,
            &SongTitle { artist: "Miles Davis".into(), title: "So What".into() },
            None,
            |_, port| Ok(vec![SocketAddr::from(([93, 184, 216, 34], port))]),
            |url, _, _| {
                if url.contains("musicbrainz.org") {
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 200,
                        headers: BTreeMap::new(),
                        body: ureq::Body::builder().data(mb_body.clone()),
                        private: false,
                    })
                } else {
                    Ok(net::OpenResponse {
                        final_url: url.into(),
                        status: 200,
                        headers: BTreeMap::from([("content-type".into(), "image/png".into())]),
                        body: ureq::Body::builder().data("PNGDATA"),
                        private: false,
                    })
                }
            },
            |_| None,
            |_, _| None,
        );
        assert!(matches!(out, OnlineCoverOutcome::Transient(_)), "cache store failure must be Transient, got {out:?}");
        chilpa_stream::network::configure(prev);
    }

    #[test]
    fn recording_search_query_filters_official_releases() {
        let url = build_recording_search_url(
            MUSICBRAINZ_API,
            &SongTitle { artist: "Nirvana".into(), title: "Smells Like Teen Spirit - Live".into() },
        )
        .unwrap();
        assert!(url.contains("status%3Aofficial"), "expected status:official filter in {url}");
    }
}
