//! Song cover, artist photo, and station logo resolution for live radio (#375).
//!
//! Source priority (first hit wins):
//! 1. Album cover in the listener's own library (exact artist AND title match;
//!    nobody is asked).
//! 2. Chilpa's own cover search is omitted because at the pinned Chilpa commit
//!    its radio song cover lookup goes through `api.chilpa.app`.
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
//! - Each song is asked at most once and misses are remembered in a bounded cache.
//! - Ads, news, jingles and station IDs skip song lookups and show the radio.
//! - Nothing is asked online when Chilpa's offline switch is on or online
//!   lookups (`integrations.musicbrainz.enabled`) are off.
//! - Screen reader output is unchanged by background picture updates.

use crate::radio;
use chilpa_api::{PortraitOutcome, PortraitRequest, Reader};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Maximum song outcomes remembered in memory.
const MAX_SONG_CACHE: usize = 128;
/// Maximum station logo lookups remembered in memory.
const MAX_LOGO_CACHE: usize = 64;
/// Maximum cached logo files kept on disk.
const MAX_LOGO_FILES: usize = 64;
/// Maximum total bytes kept in the logo disk cache (16 MiB).
const MAX_LOGO_CACHE_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum decoded image raster bytes accepted for a station logo (32 MiB).
const MAX_LOGO_RASTER: u64 = 32 * 1024 * 1024;
/// Maximum logo width or height (pixels).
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
    /// Album title when all exact matches agree on a single album.
    pub album: String,
    /// True when the album match is unambiguous across all exact track hits.
    pub album_certain: bool,
    /// Exact library artist name when exactly one distinct artist matches.
    pub artist_exact_name: Option<String>,
}

/// Background answer arriving on `RadioPictures`'s channel.
pub enum Answer {
    Library {
        key: LookupKey,
        gen: u64,
        song_key: SongKey,
        found: LibraryMatch,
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

/// Deterministic 64-bit FNV-1a hash for logo cache filenames.
fn fnv1a64(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Directory holding cached station logos under the user's cache folder.
pub fn logo_cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("chiltuipa/radio-logos"))
}

fn existing_logo(dir: &Path, logo_url: &str) -> Option<PathBuf> {
    let stem = format!("{:016x}", fnv1a64(logo_url));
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

/// Validates and caches raw downloaded logo bytes under `dir`.
pub fn store_logo_in(dir: &Path, logo_url: &str, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > radio::MAX_LOGO_BYTES {
        return None;
    }
    let ext = validate_logo_bytes(bytes)?;
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(format!("{:016x}.{ext}", fnv1a64(logo_url)));
    write_private_atomic(&path, bytes).ok()?;
    trim_logo_dir(dir, MAX_LOGO_FILES, MAX_LOGO_CACHE_BYTES);
    Some(path.to_string_lossy().into_owned())
}

/// Downloads, validates, and caches a station logo (using disk cache first).
pub fn fetch_and_cache_logo(dir: &Path, origin_url: &str, logo_url: &str) -> Option<String> {
    if let Some(hit) = existing_logo(dir, logo_url) {
        return Some(hit.to_string_lossy().into_owned());
    }
    let bytes = radio::fetch_logo(origin_url, logo_url).ok()?;
    store_logo_in(dir, logo_url, &bytes)
}

/// Tracks radio cover, artist photo, and station logo resolution and picture cycling.
pub struct RadioPictures {
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    current_key: LookupKey,
    current_gen: u64,
    current_song: Option<radio::SongTitle>,
    current_song_key: Option<SongKey>,
    current_logo_url: String,
    current_is_non_song: bool,
    selected_slot: Option<PictureSlot>,
    library_pending: bool,
    portrait_req: Option<PortraitRequest>,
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
            current_logo_url: String::new(),
            current_is_non_song: false,
            selected_slot: None,
            library_pending: false,
            portrait_req: None,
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
    pub portrait: Option<(LookupKey, u64, radio::SongTitle)>,
    pub logo: Option<(String, String)>,
}

impl RadioPictures {
    pub fn sender(&self) -> Sender<Answer> {
        self.tx.clone()
    }

    pub fn clear(&mut self) {
        self.current_key = LookupKey::default();
        self.current_gen = self.current_gen.wrapping_add(1);
        self.current_song = None;
        self.current_song_key = None;
        self.current_logo_url.clear();
        self.current_is_non_song = false;
        self.selected_slot = None;
        self.library_pending = false;
        // Dropping cancels any in-flight artist portrait request.
        self.portrait_req = None;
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

        let mut work = NeedWork { library: None, portrait: None, logo: None };

        if key_changed {
            self.current_key = key.clone();
            self.current_gen = self.current_gen.wrapping_add(1);
            self.current_logo_url = logo_url.to_string();
            self.selected_slot = None;
            self.library_pending = false;
            self.portrait_req = None;
            self.current_song = if restored {
                None
            } else {
                radio::parse_announced_song(station_name, stream_title, station_url)
            };
            self.current_song_key = self.current_song.as_ref().map(SongKey::of);
            // Non-empty announcement that does not parse as a song (ad, news,
            // jingle, station ID) must show the radio.
            self.current_is_non_song = !restored
                && !key.stream_title.is_empty()
                && key.stream_title != station_url
                && !key.stream_title.starts_with("http://")
                && !key.stream_title.starts_with("https://")
                && !radio::normalize_exact(&key.stream_title).is_empty()
                && radio::normalize_exact(&key.stream_title) != radio::normalize_exact(station_name)
                && self.current_song.is_none();
        }

        if restored {
            return work;
        }

        // Check if we need a library search or online artist portrait for the song.
        let mut mark_asked = None;
        if let (Some(song), Some(song_key)) = (&self.current_song, &self.current_song_key) {
            let entry = self.songs.get(song_key);
            let library_done = entry.is_some_and(|e| e.library_done);
            let has_cover = entry.is_some_and(|e| e.cover.is_some());
            let has_artist = entry.is_some_and(|e| e.artist_photo.is_some());
            let artist_asked = entry.is_some_and(|e| e.artist_asked);
            if !library_done && !self.library_pending && (key_changed || entry.is_none()) {
                self.library_pending = true;
                work.library = Some((key.clone(), self.current_gen, song.clone()));
            } else if library_done
                && !has_cover
                && !has_artist
                && !artist_asked
                && online_allowed
                && (key_changed || online_turned_on || self.portrait_req.is_none())
            {
                mark_asked = Some(song_key.clone());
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

    /// Drains finished background answers. Returns `(changed, library_artist_check)`
    /// where `library_artist_check` is `(key, gen, song_key, artist_name)` when the
    /// UI thread should check `api.artist_art(name)`, and `album_lookup` is
    /// `(key, gen, song_key, album_id)` when the UI thread should check `api.album(id)`.
    #[allow(clippy::type_complexity)]
    pub fn collect(
        &mut self,
        mut resolve_library_extras: impl FnMut(&LibraryMatch) -> (Option<String>, Option<i32>, Option<String>),
    ) -> (bool, Option<(LookupKey, u64, radio::SongTitle)>) {
        let mut changed = false;
        let mut need_portrait = None;
        let online_allowed = self.last_online;

        while let Ok(answer) = self.rx.try_recv() {
            match answer {
                Answer::Library { key, gen, song_key, found } => {
                    let is_current = key == self.current_key && gen == self.current_gen;
                    if is_current {
                        self.library_pending = false;
                    }
                    let (standin_cover, year, artist_photo) = resolve_library_extras(&found);
                    let cover = found.cover.or(standin_cover);
                    let current_song = self.current_song.clone();
                    let entry = self.entry_mut(song_key.clone());
                    entry.library_done = true;
                    entry.cover = cover.clone();
                    entry.album_id = found.album_id;
                    entry.album = found.album;
                    entry.year = year;
                    entry.album_certain = found.album_certain;
                    if artist_photo.is_some() {
                        entry.artist_photo = artist_photo.clone();
                    }
                    if is_current {
                        changed = true;
                        if cover.is_none()
                            && artist_photo.is_none()
                            && !entry.artist_asked
                            && online_allowed
                        {
                            if let Some(song) = current_song {
                                entry.artist_asked = true;
                                need_portrait = Some((key, gen, song));
                            }
                        }
                    }
                }
                Answer::Portrait { key, gen, song_key, path } => {
                    let valid = path.filter(|p| !p.is_empty() && Path::new(p).is_file());
                    let entry = self.entry_mut(song_key);
                    entry.artist_asked = true;
                    entry.artist_photo = valid;
                    if key == self.current_key && gen == self.current_gen {
                        self.portrait_req = None;
                        changed = true;
                    }
                }
                Answer::Logo { logo_url, path } => {
                    if self.logo_pending.as_deref() == Some(logo_url.as_str()) {
                        self.logo_pending = None;
                    }
                    let valid = path.filter(|p| !p.is_empty() && Path::new(p).is_file());
                    self.insert_logo(logo_url.clone(), valid);
                    if logo_url == self.current_logo_url {
                        changed = true;
                    }
                }
            }
        }
        (changed, need_portrait)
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
        if self.current_is_non_song {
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
        let album = if self.current_is_non_song {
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

    /// Sends an artist portrait request through Chilpa's facade (only when allowed).
    pub fn spawn_portrait(&mut self, key: LookupKey, gen: u64, song: radio::SongTitle) {
        if !online_pictures_allowed() {
            return;
        }
        let tx = self.tx.clone();
        let song_key = SongKey::of(&song);
        let req = chilpa_api::request_artist_portrait(&song.artist, "", false, move |image| {
            let path = (image.outcome == PortraitOutcome::Found && !image.path.is_empty())
                .then_some(image.path);
            let _ = tx.send(Answer::Portrait { key, gen, song_key, path });
        });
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
                },
            })
            .unwrap();
        let (changed, _) = rp.collect(|_| (None, Some(1959), None));
        assert!(!changed, "late reply must not change current song");
        let shown_b = rp.shown();
        assert_eq!(shown_b.slot, PictureSlot::Radio);
        assert_eq!(shown_b.path, "");
        assert_eq!(shown_b.album, "");

        // Complete song B as a miss (no cover, no photo).
        let (key_b, gen_b, song_b) = w2.library.unwrap();
        rp.sender()
            .send(Answer::Library {
                key: key_b.clone(),
                gen: gen_b,
                song_key: song_key_of(&song_b),
                found: LibraryMatch::default(),
            })
            .unwrap();
        let (changed, portrait) = rp.collect(|_| (None, None, None));
        assert!(changed);
        assert!(portrait.is_some(), "should ask for portrait once on library miss");
        rp.sender()
            .send(Answer::Portrait {
                key: key_b,
                gen: gen_b,
                song_key: song_key_of(&song_b),
                path: None,
            })
            .unwrap();
        rp.collect(|_| (None, None, None));

        // Observing song B again must NOT ask library or portrait again.
        let again = rp.observe(url, "Jazz FM", "", "John Coltrane - Giant Steps", false, true);
        assert!(again.library.is_none());
        assert!(again.portrait.is_none());

        // Switching away and back to song B still remembers the miss.
        let _ = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        let back = rp.observe(url, "Jazz FM", "", "John Coltrane - Giant Steps", false, true);
        assert!(back.library.is_none());
        assert!(back.portrait.is_none());

        // Returning to song A shows the cached cover and album+year without asking.
        let back_a = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        assert!(back_a.library.is_none());
        assert_eq!(rp.shown().path, cover_a);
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
        rp.collect(|_| (None, None, None));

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
                found: LibraryMatch { cover: Some(cover.clone()), album_id: 1, album: "Kind of Blue".into(), album_certain: true, artist_exact_name: None },
            })
            .unwrap();
        rp.sender()
            .send(Answer::Portrait { key, gen, song_key: song_key_of(&song), path: Some(artist.clone()) })
            .unwrap();
        rp.sender()
            .send(Answer::Logo { logo_url: logo_url.into(), path: Some(logo.clone()) })
            .unwrap();
        rp.collect(|_| (None, Some(1959), None));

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
        assert!(w.logo.is_none(), "logo must not be requested offline");
        let (key, gen, song) = w.library.unwrap();
        rp.sender()
            .send(Answer::Library { key, gen, song_key: song_key_of(&song), found: LibraryMatch::default() })
            .unwrap();
        let (_, portrait) = rp.collect(|_| (None, None, None));
        assert!(portrait.is_none(), "portrait must not be requested offline");

        // When online turns back on, the song was NOT permanently marked missed.
        let w2 = rp.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, true);
        assert!(w2.portrait.is_some());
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
}
