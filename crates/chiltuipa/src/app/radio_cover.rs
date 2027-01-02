//! Song cover, artist photo, and station logo resolution for live radio (#375).
//!
//! Source priority (first hit wins):
//! 1. Album cover in the listener's own library (exact artist AND title match;
//!    nobody is asked).
//! 2. Online cover from MusicBrainz recording search and the Cover Art Archive
//!    (front 500 px; at least 1.1 s between MusicBrainz cover questions;
//!    `api.chilpa.app` is never used).
//! 3. Artist photo when only the artist is certain: chosen artist picture from
//!    the library first (exact full name, no homonyms), then Chilpa's
//!    `request_artist_portrait` (MusicBrainz -> Wikidata -> Wikimedia Commons;
//!    proxy stays off so `api.chilpa.app` / fanart.tv is never asked; waits at
//!    least 1.1 s after the last cover MusicBrainz question before starting).
//! 4. Station logo named by the Radio Browser directory (`favicon`), fetched
//!    safely with pinned DNS, redirect checks, bounded size, PNG/JPEG decode
//!    validation, and a bounded disk cache.
//! 5. The drawn table radio (`ui::big_radio`).
//!
//! Invariants:
//! - Every async answer is tied to `(LookupKey, gen)` (or `logo_url` for logos)
//!   so a late reply never lands on the next song or station.
//! - Each song is asked at most once and misses are remembered in a bounded cache;
//!   transient service errors are not cached as misses, fall through to the
//!   artist photo/logo meanwhile, retry at 15 s and 45 s while the same song
//!   plays, and retry on the next announcement of the song.
//! - Ads, news, jingles and station IDs skip song lookups and show the radio.
//! - Nothing is asked online when Chilpa's offline switch is on or online
//!   lookups (`integrations.musicbrainz.enabled`) are off.
//! - Screen reader output is unchanged by background picture updates.

use crate::radio;
use chilpa_api::{PortraitOutcome, PortraitRequest, Reader};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Maximum song outcomes remembered in memory.
const MAX_SONG_CACHE: usize = 128;
/// Maximum station logo lookups remembered in memory.
const MAX_LOGO_CACHE: usize = 64;
/// Maximum cached logo files kept on disk.
const MAX_LOGO_FILES: usize = 64;
/// Maximum total bytes kept in the logo disk cache (16 MiB).
const MAX_LOGO_CACHE_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum cached online cover files kept on disk.
const MAX_COVER_FILES: usize = 128;
/// Maximum total bytes kept in the online cover disk cache (32 MiB).
const MAX_COVER_CACHE_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum decoded image raster bytes accepted for a station logo or cover (32 MiB).
const MAX_LOGO_RASTER: u64 = 32 * 1024 * 1024;
/// Maximum image width or height (pixels).
const MAX_LOGO_SIDE: u32 = 4096;
/// Delays before retrying a transient online cover failure while the same song plays.
pub const COVER_RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(15), Duration::from_secs(45)];

#[derive(Clone, Debug)]
struct CoverRetry {
    gen: u64,
    attempts_done: u8,
    next_at: Option<Instant>,
    offline: bool,
}

/// Available picture slots for what is on in immersive view (`h`/`l`, `Left`/`Right`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PictureSlot {
    Cover,
    Artist,
    Logo,
    #[default]
    Radio,
}

impl PictureSlot {
    pub fn notice_label(self) -> String {
        match self {
            PictureSlot::Cover => chilpa_i18n::t("Album cover."),
            PictureSlot::Artist => chilpa_i18n::t("Artist photo."),
            PictureSlot::Logo => chilpa_i18n::t("Station logo."),
            PictureSlot::Radio => chilpa_i18n::t("Radio."),
        }
    }
}

/// Identifies the station and raw announced title a lookup belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LookupKey {
    pub station_url: String,
    pub stream_title: String,
}

/// Normalized `(artist, title)` key for caching song lookups.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SongKey {
    artist: String,
    title: String,
}

impl SongKey {
    pub fn of(song: &radio::SongTitle) -> Self {
        SongKey {
            artist: radio::normalize_exact(&song.artist),
            title: radio::normalize_exact(&song.title),
        }
    }
}

/// Cached outcome for a single announced song.
#[derive(Clone, Debug, Default)]
struct SongEntry {
    library_done: bool,
    cover: Option<String>,
    cover_asked: bool,
    album_id: i64,
    album: String,
    year: Option<i32>,
    album_certain: bool,
    artist_photo: Option<String>,
    artist_asked: bool,
}

/// Result of searching the local library for an announced song.
#[derive(Clone, Debug, Default)]
pub struct LibraryMatch {
    /// Cover path from a matching track (if present on disk).
    pub cover: Option<String>,
    /// Album ID of the exact match (for year lookup and edition stand-ins).
    pub album_id: i64,
    /// All distinct positive album IDs among exact track matches (to check year agreement).
    pub album_ids: Vec<i64>,
    /// Album title when all exact matches agree on a single album.
    pub album: String,
    /// True when the album match is unambiguous across all exact track hits.
    pub album_certain: bool,
    /// Exact library artist name when exactly one distinct artist matches.
    pub artist_exact_name: Option<String>,
}

/// Library metadata resolved on the UI thread from `LibraryMatch`.
#[derive(Clone, Debug, Default)]
pub struct LibraryExtras {
    pub standin_cover: Option<String>,
    pub album_certain: bool,
    pub year: Option<i32>,
    pub artist_photo: Option<String>,
}

/// Background answer arriving on `RadioPictures`'s channel.
pub enum Answer {
    Library {
        key: LookupKey,
        gen: u64,
        song_key: SongKey,
        found: LibraryMatch,
    },
    OnlineCover {
        key: LookupKey,
        gen: u64,
        song_key: SongKey,
        outcome: radio::OnlineCoverOutcome,
    },
    Portrait {
        key: LookupKey,
        gen: u64,
        song_key: SongKey,
        path: Option<String>,
    },
    Logo {
        logo_url: String,
        path: Option<String>,
    },
}

/// Result of draining finished background answers via [`RadioPictures::collect`].
#[derive(Default)]
pub struct CollectOutcome {
    pub changed: bool,
    pub online_cover: Option<(LookupKey, u64, radio::SongTitle)>,
    pub portrait: Option<(LookupKey, u64, radio::SongTitle)>,
}

/// Current pictures and metadata resolved for what is playing on live radio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShownArt {
    /// Path to draw (`""` for the drawn table radio).
    pub path: String,
    /// Album and year text when the match is certain.
    pub album: String,
    /// Which slot is currently selected.
    pub slot: PictureSlot,
}

/// Whether Chilpa's network policy allows online picture lookups right now.
/// Uses `integrations.offline` and `integrations.musicbrainz.enabled` (the
/// same gate `chilpa_api::request_artist_portrait` enforces). Proxy stays off.
pub fn online_pictures_allowed() -> bool {
    let policy = chilpa_stream::network::current();
    !policy.offline && policy.musicbrainz
}

/// Resolves `(album_certain, year)` across all matching album IDs so two
/// records with the same title and different years do not count as certain.
pub fn resolve_certain_year(
    album_certain: bool,
    album_id: i64,
    album_ids: &[i64],
    mut year_of: impl FnMut(i64) -> Option<i32>,
) -> (bool, Option<i32>) {
    if !album_certain {
        return (false, None);
    }
    let mut ids = album_ids.to_vec();
    if album_id > 0 && !ids.contains(&album_id) {
        ids.push(album_id);
    }
    let mut years: Vec<i32> = ids
        .into_iter()
        .filter_map(&mut year_of)
        .filter(|&y| y > 0)
        .collect();
    years.sort_unstable();
    years.dedup();
    if years.len() > 1 {
        (false, None)
    } else {
        (true, years.into_iter().next())
    }
}

/// Formats album title and year for display when a match is certain.
pub fn format_album_year(album: &str, year: Option<i32>) -> String {
    let album = album.trim();
    let year = year.filter(|&y| y > 0);
    match (album.is_empty(), year) {
        (false, Some(y)) => format!("{album} · {y}"),
        (false, None) => album.to_string(),
        (true, Some(y)) => y.to_string(),
        (true, None) => String::new(),
    }
}

/// Searches the local library for an exact `(artist, title)` match and an
/// unambiguous exact full-name artist match (for chosen artist pictures).
pub fn lookup_library(reader: &Reader, song: &radio::SongTitle) -> LibraryMatch {
    let want_artist = radio::normalize_exact(&song.artist);
    let want_title = radio::normalize_exact(&song.title);
    if want_artist.is_empty() || want_title.is_empty() {
        return LibraryMatch::default();
    }
    let found = reader.find(&format!("{} {}", song.artist, song.title), 30);
    let exact_tracks: Vec<_> = found
        .tracks
        .iter()
        .filter(|t| {
            radio::normalize_exact(&t.artist) == want_artist
                && radio::normalize_exact(&t.title) == want_title
        })
        .collect();

    let mut out = LibraryMatch::default();
    if !exact_tracks.is_empty() {
        // Cover: prefer an exact match with an existing cover file on disk.
        if let Some(track) = exact_tracks
            .iter()
            .find(|t| !t.artwork_path.is_empty() && Path::new(&t.artwork_path).is_file())
        {
            out.cover = Some(track.artwork_path.clone());
            out.album_id = track.album_id;
        } else if let Some(track) = exact_tracks.iter().find(|t| t.album_id > 0) {
            out.album_id = track.album_id;
        }

        // Album certainty: all exact matches must agree on one non-empty album title.
        let mut albums: Vec<(String, String, i64)> = Vec::new();
        for t in &exact_tracks {
            if t.album_id > 0 && !out.album_ids.contains(&t.album_id) {
                out.album_ids.push(t.album_id);
            }
            let norm = radio::normalize_exact(&t.album);
            if norm.is_empty() {
                continue;
            }
            if !albums.iter().any(|(n, _, _)| n == &norm) {
                albums.push((norm, t.album.clone(), t.album_id));
            }
        }
        if albums.len() == 1 {
            out.album_certain = true;
            out.album = albums[0].1.clone();
            if out.album_id <= 0 {
                out.album_id = albums[0].2;
            }
        }
    }

    // Artist uniqueness check: two distinct artist entries sharing one
    // normalized name must yield no photo.
    let found_artists = reader.find(&song.artist, 25);
    let mut artist_names: Vec<String> = Vec::new();
    for a in found_artists.artists {
        if radio::normalize_exact(&a.name) == want_artist && !artist_names.contains(&a.name) {
            artist_names.push(a.name);
        }
    }
    if artist_names.len() == 1 {
        out.artist_exact_name = Some(artist_names.remove(0));
    }
    out
}

/// Collision-resistant SHA-256 hex stem for logo cache filenames.
fn logo_cache_stem(text: &str) -> String {
    use std::fmt::Write;
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn cache_base_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
}

/// Directory holding cached station logos under the user's cache folder.
pub fn logo_cache_dir() -> Option<PathBuf> {
    cache_base_dir().map(|b| b.join("chiltuipa/radio-logos"))
}

/// Directory holding cached online album covers under the user's cache folder.
pub fn cover_cache_dir() -> Option<PathBuf> {
    cache_base_dir().map(|b| b.join("chiltuipa/radio-covers"))
}

fn existing_image_in(dir: &Path, image_url: &str) -> Option<PathBuf> {
    let stem = logo_cache_stem(image_url);
    ["png", "jpg"].into_iter().find_map(|ext| {
        let path = dir.join(format!("{stem}.{ext}"));
        path.is_file().then_some(path)
    })
}

fn validate_logo_bytes(bytes: &[u8]) -> Option<&'static str> {
    let ext = match image::guess_format(bytes).ok()? {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpg",
        _ => return None,
    };
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_LOGO_SIDE);
    limits.max_image_height = Some(MAX_LOGO_SIDE);
    limits.max_alloc = Some(MAX_LOGO_RASTER);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    Some(ext)
}

#[cfg(unix)]
fn write_private_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let part = path.with_extension("part");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&part)?;
    let res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
        return res;
    }
    if let Err(err) = std::fs::rename(&part, path) {
        let _ = std::fs::remove_file(&part);
        return Err(err);
    }
    Ok(())
}

#[cfg(not(unix))]
fn write_private_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    if let Err(err) = std::fs::write(&part, bytes) {
        let _ = std::fs::remove_file(&part);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&part, path) {
        let _ = std::fs::remove_file(&part);
        return Err(err);
    }
    Ok(())
}

/// Evicts oldest logo files so `dir` stays within file count and byte caps.
fn trim_logo_dir(dir: &Path, max_files: usize, max_bytes: u64) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<(std::time::SystemTime, u64, PathBuf)> = read
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, meta.len(), e.path()))
        })
        .collect();
    entries.sort_by_key(|(modified, _, _)| *modified);
    let mut total_bytes: u64 = entries.iter().map(|(_, len, _)| *len).sum();
    let mut count = entries.len();
    for (_, len, path) in entries {
        if count <= max_files && total_bytes <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            count = count.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(len);
        }
    }
}

fn store_image_in(
    dir: &Path,
    image_url: &str,
    bytes: &[u8],
    max_bytes: usize,
    max_files: usize,
    max_cache_bytes: u64,
) -> Option<String> {
    if bytes.is_empty() || bytes.len() > max_bytes {
        return None;
    }
    let ext = validate_logo_bytes(bytes)?;
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(format!("{}.{ext}", logo_cache_stem(image_url)));
    write_private_atomic(&path, bytes).ok()?;
    trim_logo_dir(dir, max_files, max_cache_bytes);
    Some(path.to_string_lossy().into_owned())
}

/// Validates and caches raw downloaded logo bytes under `dir`.
pub fn store_logo_in(dir: &Path, logo_url: &str, bytes: &[u8]) -> Option<String> {
    store_image_in(dir, logo_url, bytes, radio::MAX_LOGO_BYTES, MAX_LOGO_FILES, MAX_LOGO_CACHE_BYTES)
}

/// Validates and caches raw downloaded online cover bytes under `dir`.
pub fn store_cover_in(dir: &Path, cover_url: &str, bytes: &[u8]) -> Option<String> {
    store_image_in(dir, cover_url, bytes, radio::MAX_COVER_BYTES, MAX_COVER_FILES, MAX_COVER_CACHE_BYTES)
}

/// Downloads, validates, and caches a station logo (using disk cache first). `public` as for [`radio::fetch_logo`].
pub fn fetch_and_cache_logo(dir: &Path, origin_url: &str, logo_url: &str, public: bool) -> Option<String> {
    if let Some(hit) = existing_image_in(dir, logo_url) {
        return Some(hit.to_string_lossy().into_owned());
    }
    let bytes = radio::fetch_logo(origin_url, logo_url, public).ok()?;
    store_logo_in(dir, logo_url, &bytes)
}

/// Downloads, validates, and caches an online song cover via `mb_api` and `caa_url`.
pub fn fetch_and_cache_cover_at(
    dir: &Path,
    mb_api: &str,
    caa_url: &str,
    song: &radio::SongTitle,
    program_version: &str,
    stop: Option<&AtomicBool>,
) -> radio::OnlineCoverOutcome {
    radio::fetch_song_cover_at(
        mb_api,
        caa_url,
        song,
        program_version,
        stop,
        |url| existing_image_in(dir, url).map(|p| p.to_string_lossy().into_owned()),
        |url, bytes| store_cover_in(dir, url, bytes),
    )
}

/// Tracks radio cover, artist photo, and station logo resolution and picture cycling.
pub struct RadioPictures {
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    current_key: LookupKey,
    current_gen: u64,
    current_song: Option<radio::SongTitle>,
    current_song_key: Option<SongKey>,
    current_allow_online: bool,
    current_logo_url: String,
    current_is_filler: bool,
    selected_slot: Option<PictureSlot>,
    library_pending: bool,
    cover_pending: Option<(LookupKey, u64, SongKey, Arc<AtomicBool>)>,
    cover_retry: Option<CoverRetry>,
    cover_retry_delays: [Duration; 2],
    cover_endpoints: Option<(String, String)>,
    cover_cache_dir_override: Option<PathBuf>,
    portrait_req: Option<PortraitRequest>,
    portrait_pending: Option<(LookupKey, u64, SongKey)>,
    portrait_retry_after: Option<(u64, Instant)>,
    logo_pending: Option<String>,
    last_online: bool,
    songs: HashMap<SongKey, SongEntry>,
    song_order: VecDeque<SongKey>,
    logos: HashMap<String, Option<String>>,
    logo_order: VecDeque<String>,
}

impl Default for RadioPictures {
    fn default() -> Self {
        let (tx, rx) = channel();
        RadioPictures {
            tx,
            rx,
            current_key: LookupKey::default(),
            current_gen: 0,
            current_song: None,
            current_song_key: None,
            current_allow_online: false,
            current_logo_url: String::new(),
            current_is_filler: false,
            selected_slot: None,
            library_pending: false,
            cover_pending: None,
            cover_retry: None,
            cover_retry_delays: COVER_RETRY_DELAYS,
            cover_endpoints: None,
            cover_cache_dir_override: None,
            portrait_req: None,
            portrait_pending: None,
            portrait_retry_after: None,
            logo_pending: None,
            last_online: false,
            songs: HashMap::new(),
            song_order: VecDeque::new(),
            logos: HashMap::new(),
            logo_order: VecDeque::new(),
        }
    }
}

/// What callers need to dispatch side effects for `RadioPictures::observe`.
pub struct NeedWork {
    pub library: Option<(LookupKey, u64, radio::SongTitle)>,
    pub online_cover: Option<(LookupKey, u64, radio::SongTitle)>,
    pub portrait: Option<(LookupKey, u64, radio::SongTitle)>,
    pub logo: Option<(String, String)>,
}

impl RadioPictures {
    pub fn sender(&self) -> Sender<Answer> {
        self.tx.clone()
    }

    pub fn has_station(&self) -> bool {
        !self.current_key.station_url.is_empty()
    }

    pub fn library_waiting(&self) -> bool {
        self.library_pending
    }

    /// Overrides the MusicBrainz and Cover Art Archive base URLs (for tests).
    pub fn set_cover_endpoints(&mut self, mb_api: impl Into<String>, caa_url: impl Into<String>) {
        self.cover_endpoints = Some((mb_api.into(), caa_url.into()));
    }

    /// Overrides the online cover disk cache directory (for tests).
    pub fn set_cover_cache_dir(&mut self, dir: impl Into<PathBuf>) {
        self.cover_cache_dir_override = Some(dir.into());
    }

    /// Overrides the delays before retrying a transient cover failure (for tests).
    pub fn set_cover_retry_delays(&mut self, delays: [Duration; 2]) {
        self.cover_retry_delays = delays;
    }

    fn cancel_pending_cover(&mut self) {
        if let Some((_, _, _, stop)) = self.cover_pending.take() {
            stop.store(true, Ordering::Release);
        }
    }

    fn cancel_pending_portrait(&mut self) {
        if let Some((_, _, song_key)) = self.portrait_pending.take() {
            if let Some(entry) = self.songs.get_mut(&song_key) {
                entry.artist_asked = false;
            }
        }
        self.portrait_req = None;
    }

    pub fn clear(&mut self) {
        self.current_key = LookupKey::default();
        self.current_gen = self.current_gen.wrapping_add(1);
        self.current_song = None;
        self.current_song_key = None;
        self.current_allow_online = false;
        self.current_logo_url.clear();
        self.current_is_filler = false;
        self.selected_slot = None;
        self.library_pending = false;
        self.cancel_pending_cover();
        self.cover_retry = None;
        // Dropping cancels any in-flight artist portrait request without marking it missed.
        self.cancel_pending_portrait();
        self.portrait_retry_after = None;
        self.logo_pending = None;
    }

    pub fn set_portrait_request(&mut self, req: Option<PortraitRequest>) {
        self.portrait_req = req;
    }

    /// Updates state for the current station and announced stream title.
    /// Returns any background work that should be started now.
    pub fn observe(
        &mut self,
        station_url: &str,
        station_name: &str,
        logo_url: &str,
        stream_title: &str,
        restored: bool,
        online_allowed: bool,
    ) -> NeedWork {
        let key = LookupKey {
            station_url: station_url.to_string(),
            stream_title: if restored { String::new() } else { stream_title.trim().to_string() },
        };
        let key_changed = key != self.current_key || logo_url != self.current_logo_url;
        let online_turned_on = online_allowed && !self.last_online;
        self.last_online = online_allowed;

        let mut work = NeedWork { library: None, online_cover: None, portrait: None, logo: None };

        if key_changed {
            self.current_key = key.clone();
            self.current_gen = self.current_gen.wrapping_add(1);
            self.current_logo_url = logo_url.to_string();
            self.selected_slot = None;
            self.library_pending = false;
            self.cancel_pending_cover();
            self.cover_retry = None;
            self.cancel_pending_portrait();
            self.portrait_retry_after = None;
            if restored {
                self.current_song = None;
                self.current_allow_online = false;
                self.current_is_filler = false;
            } else {
                match radio::classify_announcement(station_name, stream_title, station_url) {
                    radio::Announcement::Song { song, allow_online } => {
                        self.current_song = Some(song);
                        self.current_allow_online = allow_online;
                        self.current_is_filler = false;
                    }
                    radio::Announcement::Filler => {
                        self.current_song = None;
                        self.current_allow_online = false;
                        self.current_is_filler = true;
                    }
                    radio::Announcement::Other => {
                        self.current_song = None;
                        self.current_allow_online = false;
                        self.current_is_filler = false;
                    }
                }
            }
            self.current_song_key = self.current_song.as_ref().map(SongKey::of);
        } else if online_turned_on {
            if self.cover_retry.as_ref().is_some_and(|r| r.offline) {
                self.cover_retry = None;
            }
            self.portrait_retry_after = None;
        }

        if restored {
            return work;
        }

        // Check if we need a library search, online cover, or online artist portrait for the song.
        let mut mark_asked = None;
        if let (Some(song), Some(song_key)) = (&self.current_song, &self.current_song_key) {
            let now = Instant::now();
            let entry = self.songs.get(song_key);
            let library_done = entry.is_some_and(|e| e.library_done);
            let has_cover = entry.is_some_and(|e| e.cover.is_some());
            let cover_asked = entry.is_some_and(|e| e.cover_asked);
            let has_artist = entry.is_some_and(|e| e.artist_photo.is_some());
            let artist_asked = entry.is_some_and(|e| e.artist_asked);
            let cover_waiting = self
                .cover_pending
                .as_ref()
                .is_some_and(|(k, g, _, _)| *k == key && *g == self.current_gen);
            let cover_retry_due = self.cover_retry.as_ref().is_some_and(|r| {
                r.gen == self.current_gen && !r.offline && r.next_at.is_some_and(|at| now >= at)
            });
            let cover_blocked_this_gen = self
                .cover_retry
                .as_ref()
                .is_some_and(|r| r.gen == self.current_gen)
                && !cover_retry_due;
            let can_ask_portrait_after_cover = cover_asked
                || self
                    .cover_retry
                    .as_ref()
                    .is_some_and(|r| r.gen == self.current_gen && !r.offline);
            let mb_ready = radio::musicbrainz_next_allowed().is_none_or(|at| now >= at);
            let retry_ok = mb_ready
                && self
                    .portrait_retry_after
                    .is_none_or(|(g, at)| g != self.current_gen || now >= at);
            if !library_done && !self.library_pending && (key_changed || entry.is_none()) {
                self.library_pending = true;
                work.library = Some((key.clone(), self.current_gen, song.clone()));
            } else if library_done
                && !has_cover
                && !cover_asked
                && !cover_waiting
                && !cover_blocked_this_gen
                && self.current_allow_online
                && online_allowed
            {
                if cover_retry_due {
                    if let Some(r) = &mut self.cover_retry {
                        r.next_at = None;
                    }
                }
                work.online_cover = Some((key.clone(), self.current_gen, song.clone()));
            } else if library_done
                && !has_cover
                && can_ask_portrait_after_cover
                && !cover_waiting
                && !has_artist
                && !artist_asked
                && self.current_allow_online
                && online_allowed
                && retry_ok
                && (key_changed || online_turned_on || self.portrait_req.is_none())
            {
                mark_asked = Some(song_key.clone());
                self.portrait_pending = Some((key.clone(), self.current_gen, song_key.clone()));
                work.portrait = Some((key.clone(), self.current_gen, song.clone()));
            }
        }
        if let Some(song_key) = mark_asked {
            self.mark_artist_asked(song_key);
        }

        // Check if we need to fetch the station logo.
        if !logo_url.is_empty()
            && online_allowed
            && !self.logos.contains_key(logo_url)
            && self.logo_pending.as_deref() != Some(logo_url)
        {
            self.logo_pending = Some(logo_url.to_string());
            work.logo = Some((station_url.to_string(), logo_url.to_string()));
        }

        work
    }

    /// Drains finished background answers.
    pub fn collect(
        &mut self,
        mut resolve_library_extras: impl FnMut(&LibraryMatch) -> LibraryExtras,
    ) -> CollectOutcome {
        let mut out = CollectOutcome::default();
        let online_allowed = self.last_online;

        while let Ok(answer) = self.rx.try_recv() {
            match answer {
                Answer::Library { key, gen, song_key, found } => {
                    let is_current = key == self.current_key && gen == self.current_gen;
                    if is_current {
                        self.library_pending = false;
                    }
                    let extras = resolve_library_extras(&found);
                    let cover = found.cover.or(extras.standin_cover);
                    let current_song = self.current_song.clone();
                    let allow_online = self.current_allow_online;
                    let cover_waiting = self
                        .cover_pending
                        .as_ref()
                        .is_some_and(|(k, g, _, _)| *k == key && *g == gen);
                    let cover_blocked = self.cover_retry.as_ref().is_some_and(|r| r.gen == gen);
                    let (entry_cover_asked, entry_artist_asked) = {
                        let entry = self.entry_mut(song_key.clone());
                        entry.library_done = true;
                        entry.cover = cover.clone();
                        entry.album_id = found.album_id;
                        entry.album = found.album;
                        entry.year = extras.year;
                        entry.album_certain = found.album_certain && extras.album_certain;
                        if extras.artist_photo.is_some() {
                            entry.artist_photo = extras.artist_photo.clone();
                        }
                        (entry.cover_asked, entry.artist_asked)
                    };
                    if is_current {
                        out.changed = true;
                        if cover.is_none() && allow_online && online_allowed {
                            if !entry_cover_asked && !cover_waiting && !cover_blocked {
                                if let Some(song) = current_song {
                                    out.online_cover = Some((key, gen, song));
                                }
                            } else if entry_cover_asked
                                && extras.artist_photo.is_none()
                                && !entry_artist_asked
                            {
                                if let Some(song) = current_song {
                                    self.schedule_portrait(key, gen, song_key, song, &mut out.portrait);
                                }
                            }
                        }
                    }
                }
                Answer::OnlineCover { key, gen, song_key, outcome } => {
                    if self.cover_pending.as_ref().is_some_and(|(k, g, _, _)| *k == key && *g == gen) {
                        self.cover_pending = None;
                    }
                    let is_current = key == self.current_key && gen == self.current_gen;
                    match outcome {
                        radio::OnlineCoverOutcome::Found(hit) => {
                            let valid = (!hit.path.is_empty() && Path::new(&hit.path).is_file())
                                .then_some(hit.path);
                            let entry = self.entry_mut(song_key);
                            entry.cover_asked = true;
                            if entry.cover.is_none() {
                                if let Some(path) = valid {
                                    entry.cover = Some(path);
                                    // Keep cover picture and album/year text from the same record.
                                    if entry.album_certain
                                        && radio::normalize_exact(&entry.album)
                                            == radio::normalize_exact(&hit.album)
                                    {
                                        entry.year = hit.year.or(entry.year);
                                    } else {
                                        entry.album = hit.album;
                                        entry.year = hit.year;
                                        entry.album_certain = !entry.album.is_empty();
                                    }
                                }
                            }
                            if is_current {
                                self.cover_retry = None;
                                out.changed = true;
                            }
                        }
                        radio::OnlineCoverOutcome::Miss => {
                            let current_song = self.current_song.clone();
                            let allow_online = self.current_allow_online;
                            let need_portrait = {
                                let entry = self.entry_mut(song_key.clone());
                                entry.cover_asked = true;
                                is_current
                                    && entry.cover.is_none()
                                    && entry.artist_photo.is_none()
                                    && !entry.artist_asked
                                    && allow_online
                                    && online_allowed
                            };
                            if is_current {
                                self.cover_retry = None;
                            }
                            if need_portrait {
                                if let Some(song) = current_song {
                                    self.schedule_portrait(key, gen, song_key, song, &mut out.portrait);
                                }
                            }
                        }
                        radio::OnlineCoverOutcome::Transient(err) => {
                            let current_song = self.current_song.clone();
                            let allow_online = self.current_allow_online;
                            if is_current {
                                let prev_done = self
                                    .cover_retry
                                    .as_ref()
                                    .filter(|r| r.gen == gen)
                                    .map_or(0, |r| r.attempts_done);
                                if err == radio::RadioError::Offline {
                                    self.cover_retry = Some(CoverRetry {
                                        gen,
                                        attempts_done: prev_done,
                                        next_at: None,
                                        offline: true,
                                    });
                                } else {
                                    let next_at = if err == radio::RadioError::Refused {
                                        None
                                    } else {
                                        self.cover_retry_delays
                                            .get(prev_done as usize)
                                            .map(|&delay| Instant::now() + delay)
                                    };
                                    self.cover_retry = Some(CoverRetry {
                                        gen,
                                        attempts_done: prev_done.saturating_add(1),
                                        next_at,
                                        offline: false,
                                    });
                                    let entry = self.songs.get(&song_key);
                                    let no_cover = entry.is_none_or(|e| e.cover.is_none());
                                    let no_artist = entry.is_none_or(|e| e.artist_photo.is_none());
                                    let artist_not_asked = entry.is_none_or(|e| !e.artist_asked);
                                    if no_cover
                                        && no_artist
                                        && artist_not_asked
                                        && allow_online
                                        && online_allowed
                                    {
                                        if let Some(song) = current_song {
                                            self.schedule_portrait(key, gen, song_key, song, &mut out.portrait);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Answer::Portrait { key, gen, song_key, path } => {
                    if self.portrait_pending.as_ref().is_some_and(|(k, g, _)| *k == key && *g == gen) {
                        self.portrait_pending = None;
                    }
                    let valid = path.filter(|p| !p.is_empty() && Path::new(p).is_file());
                    let entry = self.entry_mut(song_key);
                    entry.artist_asked = true;
                    entry.artist_photo = valid;
                    if key == self.current_key && gen == self.current_gen {
                        self.portrait_req = None;
                        out.changed = true;
                    }
                }
                Answer::Logo { logo_url, path } => {
                    if self.logo_pending.as_deref() == Some(logo_url.as_str()) {
                        self.logo_pending = None;
                    }
                    let valid = path.filter(|p| !p.is_empty() && Path::new(p).is_file());
                    self.insert_logo(logo_url.clone(), valid);
                    if logo_url == self.current_logo_url {
                        out.changed = true;
                    }
                }
            }
        }
        out
    }

    fn schedule_portrait(
        &mut self,
        key: LookupKey,
        gen: u64,
        song_key: SongKey,
        song: radio::SongTitle,
        out_portrait: &mut Option<(LookupKey, u64, radio::SongTitle)>,
    ) {
        let now = Instant::now();
        if let Some(wait_until) = radio::musicbrainz_next_allowed().filter(|&at| at > now) {
            self.portrait_retry_after = Some((
                gen,
                self.portrait_retry_after
                    .filter(|(g, _)| *g == gen)
                    .map_or(wait_until, |(_, prev)| prev.max(wait_until)),
            ));
            return;
        }
        self.mark_artist_asked(song_key.clone());
        self.portrait_pending = Some((key.clone(), gen, song_key));
        *out_portrait = Some((key, gen, song));
    }

    fn mark_artist_asked(&mut self, song_key: SongKey) {
        self.entry_mut(song_key).artist_asked = true;
    }

    fn entry_mut(&mut self, song_key: SongKey) -> &mut SongEntry {
        if !self.songs.contains_key(&song_key) {
            while self.song_order.len() >= MAX_SONG_CACHE {
                if let Some(old) = self.song_order.pop_front() {
                    self.songs.remove(&old);
                }
            }
            self.song_order.push_back(song_key.clone());
        }
        self.songs.entry(song_key).or_default()
    }

    fn insert_logo(&mut self, logo_url: String, path: Option<String>) {
        if !self.logos.contains_key(&logo_url) {
            while self.logo_order.len() >= MAX_LOGO_CACHE {
                if let Some(old) = self.logo_order.pop_front() {
                    self.logos.remove(&old);
                }
            }
            self.logo_order.push_back(logo_url.clone());
        }
        self.logos.insert(logo_url, path);
    }

    fn current_entry(&self) -> Option<&SongEntry> {
        let key = self.current_song_key.as_ref()?;
        self.songs.get(key)
    }

    fn current_logo_path(&self) -> Option<&str> {
        if self.current_logo_url.is_empty() {
            return None;
        }
        self.logos.get(&self.current_logo_url)?.as_deref()
    }

    /// Lists all available picture slots in priority order: cover, artist, logo, radio.
    /// Ads, news and jingles always show only the radio.
    pub fn available_slots(&self) -> Vec<PictureSlot> {
        if self.current_is_filler {
            return vec![PictureSlot::Radio];
        }
        let mut slots = Vec::with_capacity(4);
        if let Some(entry) = self.current_entry() {
            if entry.cover.is_some() {
                slots.push(PictureSlot::Cover);
            }
            if entry.artist_photo.is_some() {
                slots.push(PictureSlot::Artist);
            }
        }
        if self.current_logo_path().is_some() {
            slots.push(PictureSlot::Logo);
        }
        slots.push(PictureSlot::Radio);
        slots
    }

    fn path_for(&self, slot: PictureSlot) -> String {
        match slot {
            PictureSlot::Cover => self
                .current_entry()
                .and_then(|e| e.cover.clone())
                .unwrap_or_default(),
            PictureSlot::Artist => self
                .current_entry()
                .and_then(|e| e.artist_photo.clone())
                .unwrap_or_default(),
            PictureSlot::Logo => self.current_logo_path().unwrap_or_default().to_string(),
            PictureSlot::Radio => String::new(),
        }
    }

    /// Returns the picture path, album+year text, and active slot to draw now.
    pub fn shown(&self) -> ShownArt {
        let slots = self.available_slots();
        let slot = self
            .selected_slot
            .filter(|s| slots.contains(s))
            .unwrap_or_else(|| slots[0]);
        let album = if self.current_is_filler {
            String::new()
        } else {
            self.current_entry()
                .filter(|e| e.album_certain)
                .map(|e| format_album_year(&e.album, e.year))
                .unwrap_or_default()
        };
        ShownArt { path: self.path_for(slot), album, slot }
    }

    /// Steps through available picture slots in immersive view (`h`/`l`, `Left`/`Right`).
    /// Returns `(total_slots, new_slot)`.
    pub fn step(&mut self, dir: isize) -> (usize, PictureSlot) {
        let slots = self.available_slots();
        if slots.len() <= 1 {
            return (slots.len(), slots[0]);
        }
        let current = self
            .selected_slot
            .and_then(|s| slots.iter().position(|x| *x == s))
            .unwrap_or(0);
        let next = (current as isize + dir).rem_euclid(slots.len() as isize) as usize;
        let slot = slots[next];
        self.selected_slot = Some(slot);
        (slots.len(), slot)
    }

    /// Spawns a background request for the station logo (when online lookups are allowed).
    pub fn spawn_logo(&self, origin_url: String, logo_url: String, public: bool) {
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("chiltuipa-radio-logo".into())
            .spawn(move || {
                let path = logo_cache_dir()
                    .and_then(|dir| fetch_and_cache_logo(&dir, &origin_url, &logo_url, public));
                let _ = tx.send(Answer::Logo { logo_url, path });
            });
    }

    /// Spawns a background request for an online album cover via MusicBrainz and
    /// the Cover Art Archive (only when online lookups are allowed).
    pub fn spawn_online_cover(&mut self, key: LookupKey, gen: u64, song: radio::SongTitle) {
        if !online_pictures_allowed() {
            return;
        }
        let song_key = SongKey::of(&song);
        let stop = Arc::new(AtomicBool::new(false));
        self.cover_pending = Some((key.clone(), gen, song_key.clone(), stop.clone()));
        let tx = self.tx.clone();
        let (mb_api, caa_url) = self
            .cover_endpoints
            .clone()
            .unwrap_or_else(|| (radio::MUSICBRAINZ_API.into(), radio::COVER_ART_URL.into()));
        let cache_dir = self.cover_cache_dir_override.clone().or_else(cover_cache_dir);
        let version = env!("CHILTUIPA_VERSION");
        let _ = std::thread::Builder::new()
            .name("chiltuipa-radio-cover".into())
            .spawn(move || {
                let outcome = match cache_dir {
                    Some(dir) => fetch_and_cache_cover_at(&dir, &mb_api, &caa_url, &song, version, Some(&stop)),
                    None => radio::OnlineCoverOutcome::Transient(radio::RadioError::SaveFailed),
                };
                let _ = tx.send(Answer::OnlineCover { key, gen, song_key, outcome });
            });
    }

    /// Sends an artist portrait request through Chilpa's facade (only when allowed).
    pub fn spawn_portrait(&mut self, key: LookupKey, gen: u64, song: radio::SongTitle) {
        if !online_pictures_allowed() {
            let song_key = SongKey::of(&song);
            if self.portrait_pending.as_ref().is_some_and(|(k, g, _)| *k == key && *g == gen) {
                self.portrait_pending = None;
            }
            if let Some(entry) = self.songs.get_mut(&song_key) {
                entry.artist_asked = false;
            }
            return;
        }
        self.spawn_portrait_with(key, gen, song, |artist, done| {
            radio::musicbrainz_note_external_request();
            chilpa_api::request_artist_portrait(artist, "", chilpa_api::PortraitReach::Asked, done)
        });
    }

    /// Starts an artist portrait request using `start`; if not accepted (`None`),
    /// resets `artist_asked` so the song is not remembered as a miss.
    pub(crate) fn spawn_portrait_with(
        &mut self,
        key: LookupKey,
        gen: u64,
        song: radio::SongTitle,
        start: impl FnOnce(&str, Box<dyn FnOnce(chilpa_api::PortraitImage) + Send>) -> Option<PortraitRequest>,
    ) {
        let tx = self.tx.clone();
        let song_key = SongKey::of(&song);
        let cb_key = key.clone();
        let cb_song_key = song_key.clone();
        let req = request_portrait_with(&song.artist, start, move |path, _outcome| {
            let _ = tx.send(Answer::Portrait { key: cb_key, gen, song_key: cb_song_key, path });
        });
        if req.is_none() {
            if self.portrait_pending.as_ref().is_some_and(|(k, g, _)| *k == key && *g == gen) {
                self.portrait_pending = None;
            }
            if let Some(entry) = self.songs.get_mut(&song_key) {
                entry.artist_asked = false;
            }
            self.portrait_retry_after = Some((gen, Instant::now() + Duration::from_secs(2)));
        }
        self.portrait_req = req;
    }

    /// Current generation (for tests and callers building `Answer::Library`).
    pub fn current_gen(&self) -> u64 {
        self.current_gen
    }
}

/// Starts an artist portrait request using `start`, converting the result into
/// `(validated_path_opt, outcome)` without checking disk on the drawing thread.
pub(crate) fn request_portrait_with(
    artist: &str,
    start: impl FnOnce(&str, Box<dyn FnOnce(chilpa_api::PortraitImage) + Send>) -> Option<PortraitRequest>,
    done: impl FnOnce(Option<String>, PortraitOutcome) + Send + 'static,
) -> Option<PortraitRequest> {
    start(artist, Box::new(move |image| {
        let path = (image.outcome == PortraitOutcome::Found && !image.path.is_empty())
            .then_some(image.path);
        done(path, image.outcome);
    }))
}

/// Sends an artist portrait request through Chilpa's facade when online lookups are allowed.
pub(crate) fn request_portrait(
    artist: &str,
    done: impl FnOnce(Option<String>, PortraitOutcome) + Send + 'static,
) -> Option<PortraitRequest> {
    if !online_pictures_allowed() {
        return None;
    }
    request_portrait_with(artist, |name, cb| chilpa_api::request_artist_portrait(name, "", chilpa_api::PortraitReach::Asked, cb), done)
}

/// Converts a `SongTitle` into its cache key (helper for dispatch).
pub(super) fn song_key_of(song: &radio::SongTitle) -> SongKey {
    SongKey::of(song)
}

#[cfg(test)]
mod tests;
