//! Song cover, artist photo, and station logo resolution for live radio (#375).
//!
//! Source priority (first hit wins):
//! 1. Album cover in the listener's own library (exact artist AND title match;
//!    nobody is asked).
//! 2. Online cover from MusicBrainz recording search and the Cover Art Archive
//!    (front 500 px; at most one MusicBrainz question a second; `api.chilpa.app`
//!    is never used).
//! 3. Artist photo when only the artist is certain: chosen artist picture from
//!    the library first (exact full name, no homonyms), then Chilpa's
//!    `request_artist_portrait` (MusicBrainz -> Wikidata -> Wikimedia Commons;
//!    proxy stays off so `api.chilpa.app` / fanart.tv is never asked).
//! 4. Station logo named by the Radio Browser directory (`favicon`), fetched
//!    safely with pinned DNS, redirect checks, bounded size, PNG/JPEG decode
//!    validation, and a bounded disk cache.
//! 5. The drawn table radio (`ui::big_radio`).
//!
//! Invariants:
//! - Every async answer is tied to `(LookupKey, gen)` (or `logo_url` for logos)
//!   so a late reply never lands on the next song or station.
//! - Each song is asked at most once and misses are remembered in a bounded cache;
//!   transient service errors are not cached as misses and retry on the next
//!   announcement of the song.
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

/// Downloads, validates, and caches a station logo (using disk cache first).
pub fn fetch_and_cache_logo(dir: &Path, origin_url: &str, logo_url: &str) -> Option<String> {
    if let Some(hit) = existing_image_in(dir, logo_url) {
        return Some(hit.to_string_lossy().into_owned());
    }
    let bytes = radio::fetch_logo(origin_url, logo_url).ok()?;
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
    cover_failed_gen: Option<u64>,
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
            cover_failed_gen: None,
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
        self.cover_failed_gen = None;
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
            self.cover_failed_gen = None;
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
            self.cover_failed_gen = None;
            self.portrait_retry_after = None;
        }

        if restored {
            return work;
        }

        // Check if we need a library search, online cover, or online artist portrait for the song.
        let mut mark_asked = None;
        if let (Some(song), Some(song_key)) = (&self.current_song, &self.current_song_key) {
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
            let cover_failed_this_gen = self.cover_failed_gen == Some(self.current_gen);
            let retry_ok = self
                .portrait_retry_after
                .is_none_or(|(g, at)| g != self.current_gen || Instant::now() >= at);
            if !library_done && !self.library_pending && (key_changed || entry.is_none()) {
                self.library_pending = true;
                work.library = Some((key.clone(), self.current_gen, song.clone()));
            } else if library_done
                && !has_cover
                && !cover_asked
                && !cover_waiting
                && !cover_failed_this_gen
                && self.current_allow_online
                && online_allowed
            {
                work.online_cover = Some((key.clone(), self.current_gen, song.clone()));
            } else if library_done
                && !has_cover
                && cover_asked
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
                    let cover_failed = self.cover_failed_gen == Some(gen);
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
                    if is_current {
                        out.changed = true;
                        if cover.is_none() && allow_online && online_allowed {
                            if !entry.cover_asked && !cover_waiting && !cover_failed {
                                if let Some(song) = current_song {
                                    out.online_cover = Some((key, gen, song));
                                }
                            } else if entry.cover_asked
                                && extras.artist_photo.is_none()
                                && !entry.artist_asked
                            {
                                if let Some(song) = current_song {
                                    entry.artist_asked = true;
                                    self.portrait_pending = Some((key.clone(), gen, song_key));
                                    out.portrait = Some((key, gen, song));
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
                                entry.cover = valid;
                            }
                            if !entry.album_certain && !hit.album.is_empty() {
                                entry.album = hit.album;
                                entry.year = hit.year;
                                entry.album_certain = true;
                            }
                            if is_current {
                                out.changed = true;
                            }
                        }
                        radio::OnlineCoverOutcome::Miss => {
                            let current_song = self.current_song.clone();
                            let allow_online = self.current_allow_online;
                            let entry = self.entry_mut(song_key.clone());
                            entry.cover_asked = true;
                            if is_current
                                && entry.cover.is_none()
                                && entry.artist_photo.is_none()
                                && !entry.artist_asked
                                && allow_online
                                && online_allowed
                            {
                                if let Some(song) = current_song {
                                    entry.artist_asked = true;
                                    self.portrait_pending = Some((key.clone(), gen, song_key));
                                    out.portrait = Some((key, gen, song));
                                }
                            }
                        }
                        radio::OnlineCoverOutcome::Transient(_) => {
                            if is_current {
                                self.cover_failed_gen = Some(gen);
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
    pub fn spawn_logo(&self, origin_url: String, logo_url: String) {
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("chiltuipa-radio-logo".into())
            .spawn(move || {
                let path = logo_cache_dir()
                    .and_then(|dir| fetch_and_cache_logo(&dir, &origin_url, &logo_url));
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
            chilpa_api::request_artist_portrait(artist, "", false, done)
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
        let req = start(&song.artist, Box::new(move |image| {
            let path = (image.outcome == PortraitOutcome::Found && !image.path.is_empty())
                .then_some(image.path);
            let _ = tx.send(Answer::Portrait { key: cb_key, gen, song_key: cb_song_key, path });
        }));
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

/// Converts a `SongTitle` into its cache key (helper for dispatch).
pub(super) fn song_key_of(song: &radio::SongTitle) -> SongKey {
    SongKey::of(song)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_png(dir: &Path, name: &str) -> String {
        let path = dir.join(name);
        image::RgbImage::from_pixel(16, 16, image::Rgb([40, 120, 200]))
            .save(&path)
            .unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn late_answer_never_lands_on_next_song_and_misses_are_remembered() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-late-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cover_a = temp_png(&dir, "a.png");

        let mut rp = RadioPictures::default();
        let url = "https://jazz.example/live";
        let w1 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        let (key_a, gen_a, song_a) = w1.library.unwrap();

        // Song changes before song A's answer arrives.
        let w2 = rp.observe(url, "Jazz FM", "", "John Coltrane - Giant Steps", false, true);
        assert!(w2.library.is_some());

        // Late answer for song A arrives now: must NOT land on song B!
        rp.sender()
            .send(Answer::Library {
                key: key_a,
                gen: gen_a,
                song_key: song_key_of(&song_a),
                found: LibraryMatch {
                    cover: Some(cover_a.clone()),
                    album_id: 1,
                    album: "Kind of Blue".into(),
                    album_certain: true,
                    artist_exact_name: None,
                    ..Default::default()
                },
            })
            .unwrap();
        let res = rp.collect(|_| LibraryExtras::default());
        assert!(!res.changed, "late reply must not change current song");
        let shown_b = rp.shown();
        assert_eq!(shown_b.slot, PictureSlot::Radio);
        assert_eq!(shown_b.path, "");
        assert_eq!(shown_b.album, "");

        // Complete song B as a miss (no library cover, no online cover, no photo).
        let (key_b, gen_b, song_b) = w2.library.unwrap();
        rp.sender()
            .send(Answer::Library {
                key: key_b.clone(),
                gen: gen_b,
                song_key: song_key_of(&song_b),
                found: LibraryMatch::default(),
            })
            .unwrap();
        let res = rp.collect(|_| LibraryExtras::default());
        assert!(res.changed);
        assert!(res.online_cover.is_some(), "should ask for online cover first on library miss");
        assert!(res.portrait.is_none());
        rp.sender()
            .send(Answer::OnlineCover {
                key: key_b.clone(),
                gen: gen_b,
                song_key: song_key_of(&song_b),
                outcome: radio::OnlineCoverOutcome::Miss,
            })
            .unwrap();
        let res = rp.collect(|_| LibraryExtras::default());
        assert!(res.portrait.is_some(), "should ask for portrait once on online cover miss");
        rp.sender()
            .send(Answer::Portrait {
                key: key_b,
                gen: gen_b,
                song_key: song_key_of(&song_b),
                path: None,
            })
            .unwrap();
        rp.collect(|_| LibraryExtras::default());

        // Observing song B again must NOT ask library, online cover, or portrait again.
        let again = rp.observe(url, "Jazz FM", "", "John Coltrane - Giant Steps", false, true);
        assert!(again.library.is_none());
        assert!(again.online_cover.is_none());
        assert!(again.portrait.is_none());

        // Switching away and back to song B still remembers the miss.
        let _ = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        let back = rp.observe(url, "Jazz FM", "", "John Coltrane - Giant Steps", false, true);
        assert!(back.library.is_none());
        assert!(back.online_cover.is_none());
        assert!(back.portrait.is_none());

        // Returning to song A shows the cached cover and album+year without asking.
        let back_a = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        assert!(back_a.library.is_none());
        assert_eq!(rp.shown().path, cover_a);

        // If the library had matched multiple years for one title, `extras.album_certain` clears it.
        rp.sender()
            .send(Answer::Library {
                key: back_a.library.map(|(k, _, _)| k).unwrap_or(LookupKey { station_url: url.into(), stream_title: "Miles Davis - So What".into() }),
                gen: rp.current_gen(),
                song_key: song_key_of(&song_a),
                found: LibraryMatch {
                    cover: Some(cover_a.clone()),
                    album_id: 1,
                    album_ids: vec![1, 2],
                    album: "Kind of Blue".into(),
                    album_certain: true,
                    artist_exact_name: None,
                },
            })
            .unwrap();
        rp.collect(|_| LibraryExtras { standin_cover: None, album_certain: true, year: Some(1959), artist_photo: None });
        assert_eq!(rp.shown().album, "Kind of Blue · 1959");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_song_announcements_show_only_radio_and_skip_lookups() {
        let mut rp = RadioPictures::default();
        let url = "https://jazz.example/live";
        // Pretend we have a cached logo.
        let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-ad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let logo = temp_png(&dir, "logo.png");
        let logo_url = "https://jazz.example/logo.png";
        rp.sender().send(Answer::Logo { logo_url: logo_url.into(), path: Some(logo.clone()) }).unwrap();
        rp.collect(|_| LibraryExtras::default());

        for ad in ["Advertisement - Buy Now", "News - Top of the Hour", "Jingle - Jazz FM", "Jazz FM - Commercial Break"] {
            let work = rp.observe(url, "Jazz FM", logo_url, ad, false, true);
            assert!(work.library.is_none(), "{ad}");
            assert!(work.portrait.is_none(), "{ad}");
            assert_eq!(rp.available_slots(), [PictureSlot::Radio], "{ad}");
            assert_eq!(rp.shown().path, "", "{ad}");
            assert_eq!(rp.shown().album, "", "{ad}");
        }

        // Empty announcement (no song title) falls back to station logo when available.
        let _ = rp.observe(url, "Jazz FM", logo_url, "", false, true);
        assert_eq!(rp.available_slots(), [PictureSlot::Logo, PictureSlot::Radio]);
        assert_eq!(rp.shown().path, logo);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cycles_through_cover_artist_logo_and_radio_in_order() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-cycle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cover = temp_png(&dir, "cover.png");
        let artist = temp_png(&dir, "artist.png");
        let logo = temp_png(&dir, "logo.png");
        let url = "https://jazz.example/live";
        let logo_url = "https://jazz.example/logo.png";

        let mut rp = RadioPictures::default();
        let w = rp.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, true);
        let (key, gen, song) = w.library.unwrap();
        rp.sender()
            .send(Answer::Library {
                key: key.clone(),
                gen,
                song_key: song_key_of(&song),
                found: LibraryMatch { cover: Some(cover.clone()), album_id: 1, album: "Kind of Blue".into(), album_certain: true, ..Default::default() },
            })
            .unwrap();
        rp.sender()
            .send(Answer::Portrait { key, gen, song_key: song_key_of(&song), path: Some(artist.clone()) })
            .unwrap();
        rp.sender()
            .send(Answer::Logo { logo_url: logo_url.into(), path: Some(logo.clone()) })
            .unwrap();
        rp.collect(|_| LibraryExtras { standin_cover: None, album_certain: true, year: Some(1959), artist_photo: None });

        assert_eq!(
            rp.available_slots(),
            [PictureSlot::Cover, PictureSlot::Artist, PictureSlot::Logo, PictureSlot::Radio]
        );
        assert_eq!(rp.shown().slot, PictureSlot::Cover);
        assert_eq!(rp.shown().path, cover);

        assert_eq!(rp.step(1), (4, PictureSlot::Artist));
        assert_eq!(rp.shown().path, artist);
        assert_eq!(rp.step(1), (4, PictureSlot::Logo));
        assert_eq!(rp.shown().path, logo);
        assert_eq!(rp.step(1), (4, PictureSlot::Radio));
        assert_eq!(rp.shown().path, "");
        assert_eq!(rp.step(1), (4, PictureSlot::Cover));
        assert_eq!(rp.step(-1), (4, PictureSlot::Radio));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_or_online_off_never_requests_portrait_or_logo() {
        let mut rp = RadioPictures::default();
        let url = "https://jazz.example/live";
        let logo_url = "https://jazz.example/logo.png";

        let w = rp.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, false);
        assert!(w.library.is_some(), "local library check still runs offline");
        assert!(w.online_cover.is_none(), "online cover must not be requested offline");
        assert!(w.logo.is_none(), "logo must not be requested offline");
        let (key, gen, song) = w.library.unwrap();
        rp.sender()
            .send(Answer::Library { key, gen, song_key: song_key_of(&song), found: LibraryMatch::default() })
            .unwrap();
        let res = rp.collect(|_| LibraryExtras::default());
        assert!(res.online_cover.is_none(), "online cover must not be requested offline");
        assert!(res.portrait.is_none(), "portrait must not be requested offline");

        // When online turns back on, the song was NOT permanently marked missed.
        let w2 = rp.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, true);
        assert!(w2.online_cover.is_some());
        assert!(w2.logo.is_some());
    }

    #[test]
    fn store_logo_accepts_png_rejects_svg_and_trims_oldest() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-logo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut png = Vec::new();
        image::RgbImage::from_pixel(8, 8, image::Rgb([10, 200, 30]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(store_logo_in(&dir, "https://a.example/logo.svg", b"<svg/>").is_none());
        assert!(store_logo_in(&dir, "https://a.example/bad.png", b"not an image").is_none());
        let saved = store_logo_in(&dir, "https://a.example/logo.png", &png).expect("valid png");
        let saved2 = store_logo_in(&dir, "https://b.example/logo.png", &png).expect("valid png");
        assert!(Path::new(&saved).is_file() && Path::new(&saved2).is_file());
        // Set explicit timestamps so trimming never depends on clock granularity.
        let older = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let newer = older + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&saved).unwrap().set_modified(older).unwrap();
        std::fs::File::options().write(true).open(&saved2).unwrap().set_modified(newer).unwrap();
        trim_logo_dir(&dir, 1, MAX_LOGO_CACHE_BYTES);
        assert!(!Path::new(&saved).exists() && Path::new(&saved2).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_album_year_formats_certain_values_only() {
        assert_eq!(format_album_year("Kind of Blue", Some(1959)), "Kind of Blue · 1959");
        assert_eq!(format_album_year("Kind of Blue", None), "Kind of Blue");
        assert_eq!(format_album_year("", Some(1959)), "1959");
        assert_eq!(format_album_year("Kind of Blue", Some(0)), "Kind of Blue");
        assert_eq!(format_album_year("", None), "");
    }

    #[test]
    fn cancelled_portrait_request_is_retried_when_song_returns() {
        let mut rp = RadioPictures::default();
        let url = "https://jazz.example/live";

        let w1 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        let (k1, g1, s1) = w1.library.unwrap();
        rp.sender()
            .send(Answer::Library {
                key: k1,
                gen: g1,
                song_key: song_key_of(&s1),
                found: LibraryMatch::default(),
            })
            .unwrap();
        let res = rp.collect(|_| LibraryExtras::default());
        let (ck1, cg1, cs1) = res.online_cover.expect("first observation starts online cover request");
        rp.sender()
            .send(Answer::OnlineCover {
                key: ck1,
                gen: cg1,
                song_key: song_key_of(&cs1),
                outcome: radio::OnlineCoverOutcome::Miss,
            })
            .unwrap();
        let res = rp.collect(|_| LibraryExtras::default());
        let (pk1, pg1, ps1) = res.portrait.expect("online cover miss starts portrait request");

        // Announcement changes before Answer::Portrait arrives (cancels in-flight request).
        let _ = rp.observe(url, "Jazz FM", "", "Jazz FM", false, true);

        // Song returns: must ask for portrait again because the earlier request was cancelled unanswered.
        let back = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        let (pk2, pg2, ps2) = back.portrait.expect("cancelled portrait request must not be remembered as a miss");

        // When the queue rejects the request (returns None), it also must not be remembered as a miss.
        rp.spawn_portrait_with(pk2, pg2, ps2, |_, _| None);
        let _ = rp.observe(url, "Jazz FM", "", "Jazz FM", false, true);
        let back2 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        assert!(back2.portrait.is_some(), "unaccepted portrait request (queue full) must be retried");
        let _ = (pk1, pg1, ps1);
    }

    #[test]
    fn station_name_as_artist_never_requests_online_portrait() {
        let mut rp = RadioPictures::default();
        let url = "https://jazz.example/live";

        let w = rp.observe(url, "Jazz FM", "", "Jazz FM - Smooth sounds all night", false, true);
        if let Some((k, g, s)) = w.library {
            rp.sender()
                .send(Answer::Library {
                    key: k,
                    gen: g,
                    song_key: song_key_of(&s),
                    found: LibraryMatch::default(),
                })
                .unwrap();
            let res = rp.collect(|_| LibraryExtras::default());
            assert!(res.online_cover.is_none(), "station name must never be sent to MusicBrainz");
            assert!(res.portrait.is_none(), "station name must never be sent as an artist to MusicBrainz");
        }
        assert!(w.online_cover.is_none());
        assert!(w.portrait.is_none());
        let again = rp.observe(url, "Jazz FM", "", "Jazz FM - Smooth sounds all night", false, true);
        assert!(again.online_cover.is_none());
        assert!(again.portrait.is_none());
    }

    #[test]
    fn programme_name_falls_through_to_cached_logo() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-prog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let logo = temp_png(&dir, "logo.png");
        let url = "https://jazz.example/live";
        let logo_url = "https://jazz.example/logo.png";

        let mut rp = RadioPictures::default();
        rp.sender().send(Answer::Logo { logo_url: logo_url.into(), path: Some(logo.clone()) }).unwrap();
        rp.collect(|_| LibraryExtras::default());

        let w = rp.observe(url, "Jazz FM", logo_url, "Morning Show with Anna", false, true);
        assert!(w.library.is_none());
        assert!(w.portrait.is_none());
        assert_eq!(rp.available_slots(), [PictureSlot::Logo, PictureSlot::Radio]);
        assert_eq!(rp.shown().path, logo);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_logo_uses_sha256_cache_filename() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-sha-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut png = Vec::new();
        image::RgbImage::from_pixel(8, 8, image::Rgb([10, 200, 30]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let logo_url = "https://cdn.example/station/logo.png";
        let saved = store_logo_in(&dir, logo_url, &png).expect("saved");
        let stem = Path::new(&saved).file_stem().unwrap().to_str().unwrap();
        assert_eq!(stem.len(), 64);
        assert!(stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(stem, logo_cache_stem(logo_url));
        assert_eq!(existing_image_in(&dir, logo_url).as_deref(), Some(Path::new(&saved)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_certain_year_rejects_conflicting_years_for_same_title() {
        assert_eq!(resolve_certain_year(true, 1, &[1], |_| Some(1959)), (true, Some(1959)));
        assert_eq!(resolve_certain_year(true, 1, &[1, 2], |_| Some(1959)), (true, Some(1959)));
        assert_eq!(
            resolve_certain_year(true, 1, &[1, 2], |id| if id == 1 { Some(1995) } else { Some(2005) }),
            (false, None)
        );
        assert_eq!(resolve_certain_year(false, 1, &[1], |_| Some(1959)), (false, None));
    }
}
