//! Album cover lookup for records without a picture in Chilpa's library (#300).
//!
//! Covers are looked up off the drawing thread, one album at a time:
//! 1. In the folder containing the record's songs.
//! 2. One folder down, checking art-named folders (`Artwork`, `Scans`, `Covers`, ...)
//!    first, then other real subdirectories alphabetically. Never recurses deeper,
//!    never follows symlinks.
//!
//! Inside a folder, a picture whose filename contains `back`, `cd`, `disc`, `disk`,
//! `inlay` or `booklet` (as a word token, trailing digits ignored) is never picked.
//! A picture with `front`, `cover` or `folder` wins (in that order, then by name);
//! otherwise the picture is taken only when it is the sole non-rejected image there.
//!
//! A cover that is known is looked at again off the drawing thread when it is first shown, after the
//! library changed and now and then: when its file is gone the record is searched anew.
//!
//! Found covers are stored in chiltuipa's own `album-covers.json` file (never in
//! Chilpa's library), and forgotten when the library gets a cover of its own.
//! A cover that the player finds while playing a song is remembered for that record
//! so the bar, the pane beside a list and the tiles show the same picture.
//! Streaming/server covers (`album_id < 0`) remember the last non-empty picture so
//! a transient empty answer never blanks an already-shown cover (#249).

use super::App;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// Subdirectory names preferred when looking one folder below the songs.
const ART_DIRS: &[&str] = &[
    "artwork", "art", "scans", "scan", "covers", "cover", "images", "img", "pics", "pictures",
    "booklet", "sleeve",
];

/// Supported image file extensions (lowercase).
const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp"];

/// Tokens that disqualify an image as the front cover.
const REJECT_WORDS: &[&str] = &["back", "cd", "disc", "disk", "inlay", "booklet"];

/// Maximum entries read per directory so an oversized folder never stalls the worker.
const MAX_ENTRIES: usize = 256;
/// Maximum subdirectories inspected per album folder.
const MAX_DIRS: usize = 32;
/// Maximum album covers kept in memory and on disk.
const MAX_CACHE: usize = 4096;
/// Maximum pending on-screen album lookups queued.
const MAX_QUEUED: usize = 64;
/// Maximum persisted file size accepted on load (1 MiB).
const MAX_STORE_BYTES: u64 = 1 << 20;

/// How long a cover that was seen on the disk is taken as still there.
const CHECKED: Duration = Duration::from_secs(300);
/// How long lookups in a row keep the window on its fast tick; later answers wait for an ordinary one.
const HURRY: Duration = Duration::from_secs(3);

/// Answer returned from the background worker.
struct Answer {
    album_id: i64,
    library_gen: u64,
    /// The cover that was known when the lookup began.
    known: Option<String>,
    path: Option<String>,
}

/// Tokenizes a file stem on non-ASCII-alphanumeric chars and strips trailing digits.
fn stem_tokens(stem: &str) -> Vec<String> {
    stem.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase().trim_end_matches(|c: char| c.is_ascii_digit()).to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn is_image_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

fn preferred_rank(tokens: &[String]) -> Option<usize> {
    if tokens.iter().any(|t| t == "front") {
        Some(0)
    } else if tokens.iter().any(|t| t == "cover") {
        Some(1)
    } else if tokens.iter().any(|t| t == "folder") {
        Some(2)
    } else {
        None
    }
}

fn is_rejected(tokens: &[String]) -> bool {
    tokens.iter().any(|t| REJECT_WORDS.contains(&t.as_str()))
}

fn art_dir_rank(name: &str) -> Option<usize> {
    let lower = name.to_ascii_lowercase();
    ART_DIRS.iter().position(|&d| d == lower)
}

/// Picks the best front cover image inside a single directory.
/// Rejects `back`, `cd`, `disc`, `disk`, `inlay` and `booklet`.
/// Prefers `front`, `cover`, `folder` (in that order); otherwise returns the sole remaining image.
pub fn pick_cover_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best_preferred: Option<(usize, String, PathBuf)> = None;
    let mut singles: Vec<PathBuf> = Vec::new();
    for entry in entries.take(MAX_ENTRIES).flatten() {
        // Real regular files only (never follow symlinks).
        if !entry.file_type().ok().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        if !is_image_ext(&path) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let tokens = stem_tokens(stem);
        if is_rejected(&tokens) {
            continue;
        }
        if let Some(rank) = preferred_rank(&tokens) {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if best_preferred.as_ref().is_none_or(|(r, n, _)| (rank, name.as_str()) < (*r, n.as_str())) {
                best_preferred = Some((rank, name, path));
            }
        } else {
            singles.push(path);
        }
    }
    if let Some((_, _, path)) = best_preferred {
        return Some(path);
    }
    if singles.len() == 1 {
        return singles.pop();
    }
    None
}

/// Searches `album_dir`, then one folder down (art-named folders first, then other real subdirs).
pub fn find_folder_cover(album_dir: &Path) -> Option<PathBuf> {
    if let Some(found) = pick_cover_in_dir(album_dir) {
        return Some(found);
    }
    let entries = std::fs::read_dir(album_dir).ok()?;
    let mut subdirs: Vec<(usize, String, PathBuf)> = Vec::new();
    for entry in entries.take(MAX_ENTRIES).flatten() {
        // Real directories only (never follow symlinks, never recurse deeper than 1 level).
        if !entry.file_type().ok().is_some_and(|t| t.is_dir()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let rank = art_dir_rank(&name).unwrap_or(ART_DIRS.len());
        subdirs.push((rank, name.to_ascii_lowercase(), entry.path()));
    }
    subdirs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, _, sub) in subdirs.into_iter().take(MAX_DIRS) {
        if let Some(found) = pick_cover_in_dir(&sub) {
            return Some(found);
        }
    }
    None
}

/// The cover of a record: the known one while its file is there, else what its folders hold.
fn look(known: Option<&str>, dirs: &[PathBuf]) -> Option<String> {
    if let Some(known) = known.filter(|path| Path::new(path).is_file()) {
        return Some(known.to_string());
    }
    dirs.iter().find_map(|dir| find_folder_cover(dir)).map(|p| p.to_string_lossy().into_owned())
}

/// Default path for chiltuipa's own album cover cache (`chiltuipa/album-covers.json`).
pub fn default_store_path() -> Option<PathBuf> {
    let base = crate::overlay::real_config_base()
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("chiltuipa").join("album-covers.json"))
}

fn load_store(path: &Path) -> HashMap<i64, String> {
    let Ok(meta) = std::fs::metadata(path) else { return HashMap::new() };
    if !meta.is_file() || meta.len() > MAX_STORE_BYTES {
        return HashMap::new();
    }
    let Ok(text) = std::fs::read_to_string(path) else { return HashMap::new() };
    let Ok(raw) = serde_json::from_str::<HashMap<String, String>>(&text) else { return HashMap::new() };
    let mut out = HashMap::new();
    for (k, v) in raw {
        if out.len() >= MAX_CACHE {
            break;
        }
        if let Ok(id) = k.parse::<i64>() {
            if id > 0 && !v.is_empty() {
                out.insert(id, v);
            }
        }
    }
    out
}

fn save_store(path: &Path, raw: &HashMap<String, String>) {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(bytes) = serde_json::to_vec(raw) else { return };
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.tmp.{}.{seq}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("album-covers.json"),
        std::process::id(),
    );
    let tmp = path.with_file_name(tmp_name);
    // The folders of the listener's music are nobody else's business.
    let written = crate::platform::private_file(&tmp).and_then(|mut file| file.write_all(&bytes)).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Manages off-thread, cached album cover discovery for records without a library cover.
pub struct AlbumCovers {
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    hits: HashMap<i64, String>,
    order: VecDeque<i64>,
    /// When the file of a hit was last seen on the disk in this run.
    checked: HashMap<i64, Instant>,
    /// The cover of a record whose file was found gone: the song that plays may still name it.
    gone: HashMap<i64, String>,
    misses: HashSet<i64>,
    queued: VecDeque<i64>,
    in_flight: Option<(i64, u64)>,
    /// Since when lookups follow each other without a break.
    looking_since: Option<Instant>,
    /// Last non-empty cover seen for streaming/server records (`album_id < 0`), preventing flicker (#249).
    source_kept: HashMap<i64, String>,
    source_order: VecDeque<i64>,
    /// Cached result of whether `album_id` already has a library cover for the current `library_gen`.
    library_cover_known: Option<(i64, u64, bool)>,
    library_gen: u64,
    store_path: Option<PathBuf>,
    dirty: bool,
    save_handle: Option<std::thread::JoinHandle<()>>,
}

impl Default for AlbumCovers {
    fn default() -> Self {
        Self::new(None)
    }
}

impl AlbumCovers {
    /// Creates a cache optionally persisted at `store_path`.
    pub fn new(store_path: Option<PathBuf>) -> Self {
        let (tx, rx) = channel();
        let hits = store_path.as_deref().map(load_store).unwrap_or_default();
        let order: VecDeque<i64> = hits.keys().copied().collect();
        AlbumCovers {
            tx,
            rx,
            hits,
            order,
            checked: HashMap::new(),
            gone: HashMap::new(),
            misses: HashSet::new(),
            queued: VecDeque::new(),
            in_flight: None,
            looking_since: None,
            source_kept: HashMap::new(),
            source_order: VecDeque::new(),
            library_cover_known: None,
            library_gen: 0,
            store_path,
            dirty: false,
            save_handle: None,
        }
    }

    /// Reads a cached cover path without touching the filesystem.
    pub fn get(&self, album_id: i64) -> Option<&str> {
        self.hits.get(&album_id).map(String::as_str)
    }

    /// Remembers a discovered cover path for `album_id` (bounded LRU).
    pub fn remember(&mut self, album_id: i64, path: &str) {
        if album_id <= 0 || path.is_empty() {
            return;
        }
        if [self.hits.get(&album_id), self.gone.get(&album_id)].into_iter().flatten().any(|known| known == path) {
            return;
        }
        self.misses.remove(&album_id);
        self.checked.remove(&album_id);
        self.order.retain(|&id| id != album_id);
        self.order.push_back(album_id);
        self.hits.insert(album_id, path.to_string());
        while self.hits.len() > MAX_CACHE {
            let Some(old) = self.order.pop_front() else { break };
            self.hits.remove(&old);
            self.checked.remove(&old);
        }
        self.dirty = true;
    }

    /// Forgets the cached cover when the library now holds a cover of its own.
    pub fn forget(&mut self, album_id: i64) {
        self.misses.remove(&album_id);
        self.queued.retain(|&id| id != album_id);
        self.checked.remove(&album_id);
        if self.hits.remove(&album_id).is_some() {
            self.order.retain(|&id| id != album_id);
            self.dirty = true;
        }
    }

    /// Keeps the last non-empty cover for a streaming/server record (`album_id < 0`).
    pub fn source_cover(&mut self, album_id: i64, fresh: &str) -> String {
        if !fresh.is_empty() {
            if self.source_kept.get(&album_id).is_none_or(|old| old != fresh) {
                self.source_order.retain(|&id| id != album_id);
                self.source_order.push_back(album_id);
                self.source_kept.insert(album_id, fresh.to_string());
                while self.source_kept.len() > MAX_CACHE {
                    let Some(old) = self.source_order.pop_front() else { break };
                    self.source_kept.remove(&old);
                }
            }
            return fresh.to_string();
        }
        self.source_kept.get(&album_id).cloned().unwrap_or_default()
    }

    /// Queues an on-screen album for off-thread lookup if it is not pending, known to have no cover, or known to
    /// have one whose file was seen a short while ago.
    pub fn request(&mut self, album_id: i64) {
        if album_id <= 0
            || self.checked.get(&album_id).is_some_and(|at| at.elapsed() < CHECKED)
            || self.misses.contains(&album_id)
            || self.in_flight.is_some_and(|(id, _)| id == album_id)
            || self.queued.contains(&album_id)
        {
            return;
        }
        if self.queued.len() >= MAX_QUEUED {
            self.queued.pop_front();
        }
        self.queued.push_back(album_id);
    }

    /// Returns the cached library-cover presence for `album_id` at the current `library_gen`.
    pub fn known_library_cover(&self, album_id: i64) -> Option<bool> {
        self.library_cover_known
            .filter(|&(id, g, _)| id == album_id && g == self.library_gen)
            .map(|(_, _, has_cover)| has_cover)
    }

    /// Records whether `album_id` already has a library cover at the current `library_gen`.
    pub fn record_library_cover(&mut self, album_id: i64, has_cover: bool) {
        self.library_cover_known = Some((album_id, self.library_gen, has_cover));
    }

    /// Clears session misses when the library changes so newly added folders are looked into, and known covers
    /// are looked at again.
    pub fn library_changed(&mut self) {
        self.library_gen = self.library_gen.wrapping_add(1);
        self.library_cover_known = None;
        self.misses.clear();
        self.checked.clear();
        self.gone.clear();
    }

    /// True while a lookup is running or queued, but not without end: with very short songs, or a share that does
    /// not answer, there is always one, and the window must become quiet all the same.
    pub fn waiting(&self) -> bool {
        (self.in_flight.is_some() || !self.queued.is_empty()) && self.looking_since.is_none_or(|at| at.elapsed() < HURRY)
    }

    /// Notes whether lookups still follow each other; called once a tick.
    fn note_looking(&mut self, now: Instant) {
        if self.in_flight.is_none() && self.queued.is_empty() {
            self.looking_since = None;
        } else {
            self.looking_since.get_or_insert(now);
        }
    }

    /// Pops the next queued album to look up when nothing is currently in flight.
    pub fn next_to_lookup(&mut self) -> Option<(i64, u64)> {
        if self.in_flight.is_some() {
            return None;
        }
        let id = self.queued.pop_front()?;
        self.in_flight = Some((id, self.library_gen));
        Some((id, self.library_gen))
    }

    /// Drains finished worker answers and persists new hits. Returns true if a cover changed.
    pub fn collect(&mut self) -> bool {
        let mut changed = false;
        while let Ok(answer) = self.rx.try_recv() {
            if self.in_flight.is_some_and(|(id, g)| id == answer.album_id && g == answer.library_gen) {
                self.in_flight = None;
            }
            if answer.library_gen != self.library_gen {
                continue;
            }
            // Another cover came while the disk was read, from the song that plays or from the library.
            if self.hits.get(&answer.album_id) != answer.known.as_ref() {
                continue;
            }
            let path = answer.path.filter(|path| !path.is_empty());
            if let Some(known) = answer.known.as_ref().filter(|known| path.as_ref() != Some(known)) {
                self.gone.insert(answer.album_id, known.clone());
            } else {
                self.gone.remove(&answer.album_id);
            }
            match path {
                Some(path) => {
                    changed |= answer.known.as_ref() != Some(&path);
                    self.remember(answer.album_id, &path);
                    self.checked.insert(answer.album_id, Instant::now());
                }
                None => {
                    changed |= answer.known.is_some();
                    self.forget(answer.album_id);
                    self.misses.insert(answer.album_id);
                }
            }
        }
        if self.save_handle.as_ref().is_some_and(|h| h.is_finished()) {
            self.save_handle = None;
        }
        if self.dirty && self.save_handle.is_none() {
            self.dirty = false;
            if let Some(path) = self.store_path.clone() {
                let raw: HashMap<String, String> = self.hits.iter().map(|(id, p)| (id.to_string(), p.clone())).collect();
                self.save_handle = std::thread::Builder::new()
                    .name("chiltuipa-cover-save".into())
                    .spawn(move || save_store(&path, &raw))
                    .ok();
            }
        }
        changed
    }

    #[cfg(test)]
    fn flush_save(&mut self) {
        if let Some(handle) = self.save_handle.take() {
            let _ = handle.join();
        }
    }

    fn sender(&self) -> Sender<Answer> {
        self.tx.clone()
    }
}

impl App {
    /// Drives one-at-a-time off-thread subfolder cover lookup for on-screen albums without a library cover.
    pub(super) fn album_covers_tick(&mut self) -> bool {
        let changed = self.album_cover_lookup();
        self.album_covers.note_looking(Instant::now());
        changed
    }

    fn album_cover_lookup(&mut self) -> bool {
        let mut changed = self.album_covers.collect();
        let Some((album_id, library_gen)) = self.album_covers.next_to_lookup() else {
            return changed;
        };
        // If the library already has a cover for this record, forget ours and skip scanning disk.
        if let Some(album) = self.api.album(album_id) {
            if !album.artwork_path.is_empty() {
                self.album_covers.forget(album_id);
                self.album_covers.in_flight = None;
                return changed;
            }
        }
        let dirs: Vec<PathBuf> = {
            let mut seen = HashSet::new();
            self.api
                .album_track_rows(album_id)
                .into_iter()
                .filter_map(|row| Path::new(&row.path).parent().map(Path::to_path_buf))
                .filter(|dir| seen.insert(dir.clone()))
                .take(4)
                .collect()
        };
        let known = self.album_covers.get(album_id).map(str::to_string);
        if dirs.is_empty() {
            let _ = self.album_covers.sender().send(Answer { album_id, library_gen, known, path: None });
            changed |= self.album_covers.collect();
            return changed;
        }
        let tx = self.album_covers.sender();
        if self.worker.is_none() {
            self.worker = self.api.query_worker();
        }
        let sent = self.worker.as_ref().is_some_and(|w| {
            w.submit_checked(move |_| {
                let path = look(known.as_deref(), &dirs);
                let _ = tx.send(Answer { album_id, library_gen, known, path });
            })
        });
        if !sent {
            self.worker = None;
            self.album_covers.in_flight = None;
            self.album_covers.queued.push_front(album_id);
        }
        changed
    }

    /// Cover path shown in the player bar: the playing song's cover, or the cached cover of its record.
    pub fn playing_artwork(&self) -> String {
        if !self.now.artwork.is_empty() {
            return self.now.artwork.clone();
        }
        if !self.now.live && !self.now.path.is_empty() {
            let album_id = if self.is_client() {
                self.playing_album()
            } else {
                self.api.now_playing().album_id
            };
            if album_id > 0 {
                if let Some(path) = self.album_covers.get(album_id) {
                    return path.to_string();
                }
            }
        }
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("chiltuipa-album-cover-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, b"img").unwrap();
    }

    #[test]
    fn picks_preferred_names_and_rejects_back_cd_disc_inlay_booklet() {
        let tmp = TempDir::new("names");
        let art = tmp.0.join("Artwork");
        touch(&art.join("back_cover.jpg"));
        touch(&art.join("cd1.png"));
        touch(&art.join("disc2.jpg"));
        touch(&art.join("inlay.jpg"));
        touch(&art.join("booklet.png"));
        assert_eq!(find_folder_cover(&tmp.0), None, "all images are rejected");

        touch(&art.join("01.jpg"));
        touch(&art.join("02.jpg"));
        assert_eq!(find_folder_cover(&tmp.0), None, "multiple unnamed images are ambiguous");

        touch(&art.join("folder.jpg"));
        assert_eq!(find_folder_cover(&tmp.0), Some(art.join("folder.jpg")));

        touch(&art.join("cover.png"));
        assert_eq!(find_folder_cover(&tmp.0), Some(art.join("cover.png")));

        touch(&art.join("Front Cover.jpg"));
        assert_eq!(find_folder_cover(&tmp.0), Some(art.join("Front Cover.jpg")));
    }

    #[test]
    fn takes_sole_image_in_preferred_subfolder_and_ignores_depth_two() {
        let tmp = TempDir::new("depth");
        // Depth 2 is never scanned.
        touch(&tmp.0.join("Artwork").join("Nested").join("front.jpg"));
        assert_eq!(find_folder_cover(&tmp.0), None);

        // Preferred folder wins over alphabetical other folder.
        touch(&tmp.0.join("aaa").join("front.jpg"));
        touch(&tmp.0.join("Scans").join("scan01.jpg"));
        assert_eq!(find_folder_cover(&tmp.0), Some(tmp.0.join("Scans").join("scan01.jpg")));
    }

    #[test]
    fn persists_forgets_and_keeps_source_cover() {
        let tmp = TempDir::new("store");
        let store = tmp.0.join("album-covers.json");
        let img = tmp.0.join("front.jpg");
        touch(&img);
        let img_str = img.to_string_lossy().into_owned();

        let mut cache = AlbumCovers::new(Some(store.clone()));
        cache.remember(42, &img_str);
        assert!(cache.collect() || cache.get(42) == Some(img_str.as_str()));
        cache.flush_save();
        assert!(store.is_file(), "store file written");

        let reloaded = AlbumCovers::new(Some(store.clone()));
        assert_eq!(reloaded.get(42), Some(img_str.as_str()));

        cache.forget(42);
        cache.collect();
        cache.flush_save();
        let reloaded = AlbumCovers::new(Some(store));
        assert_eq!(reloaded.get(42), None);

        assert_eq!(cache.source_cover(-7, "/tmp/a.jpg"), "/tmp/a.jpg");
        assert_eq!(cache.source_cover(-7, ""), "/tmp/a.jpg", "transient empty keeps last cover");
        assert_eq!(cache.source_cover(-7, "/tmp/b.jpg"), "/tmp/b.jpg", "new cover replaces old");
    }

    /// One lookup as the window does it, with the disk read in place.
    fn look_up(cache: &mut AlbumCovers, album_id: i64, dir: &Path) -> bool {
        cache.request(album_id);
        let Some((album_id, library_gen)) = cache.next_to_lookup() else { return false };
        let known = cache.get(album_id).map(str::to_string);
        let path = look(known.as_deref(), &[dir.to_path_buf()]);
        cache.sender().send(Answer { album_id, library_gen, known, path }).unwrap();
        cache.collect()
    }

    #[test]
    fn a_remembered_cover_that_is_gone_is_searched_anew_also_after_a_restart() {
        let tmp = TempDir::new("gone");
        let store = tmp.0.join("album-covers.json");
        let songs = tmp.0.join("songs");
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        touch(&songs.join("Scans").join("front.jpg"));
        let mut cache = AlbumCovers::new(Some(store.clone()));
        assert!(look_up(&mut cache, 7, &songs));
        assert_eq!(cache.get(7), Some(text(songs.join("Scans").join("front.jpg")).as_str()));
        cache.request(7);
        assert!(cache.next_to_lookup().is_none(), "a cover just seen is not read again");
        cache.flush_save();

        // Moved while the program was closed: the first look after the start finds the new place.
        std::fs::rename(songs.join("Scans"), songs.join("Artwork")).unwrap();
        let mut cache = AlbumCovers::new(Some(store.clone()));
        assert!(look_up(&mut cache, 7, &songs));
        let moved = text(songs.join("Artwork").join("front.jpg"));
        assert_eq!(cache.get(7), Some(moved.as_str()));
        cache.flush_save();

        // Still there after the library changed: looked at, and nothing to draw again.
        cache.library_changed();
        assert!(!look_up(&mut cache, 7, &songs));
        assert_eq!(cache.get(7), Some(moved.as_str()));

        // Deleted: forgotten, in the file too.
        std::fs::remove_dir_all(songs.join("Artwork")).unwrap();
        cache.library_changed();
        assert!(look_up(&mut cache, 7, &songs));
        assert_eq!(cache.get(7), None);
        cache.remember(7, &moved);
        assert_eq!(cache.get(7), None, "the song that plays brought a file back that is gone");
        cache.flush_save();
        assert_eq!(AlbumCovers::new(Some(store)).get(7), None);
    }

    #[test]
    fn a_late_answer_does_not_replace_a_cover_that_came_meanwhile() {
        let mut cache = AlbumCovers::new(None);
        cache.request(7);
        let (album_id, library_gen) = cache.next_to_lookup().unwrap();
        cache.remember(7, "/covers/playing.jpg");
        cache.sender().send(Answer { album_id, library_gen, known: None, path: None }).unwrap();
        assert!(!cache.collect());
        assert_eq!(cache.get(7), Some("/covers/playing.jpg"));
    }

    #[test]
    fn lookups_without_end_do_not_keep_the_window_busy() {
        let mut cache = AlbumCovers::new(None);
        let start = Instant::now();
        cache.request(1);
        cache.note_looking(start);
        assert!(cache.waiting(), "a lookup is waited for");
        // A new record each time, as with very short songs: there is always one more.
        cache.looking_since = start.checked_sub(HURRY);
        cache.next_to_lookup();
        cache.request(2);
        cache.note_looking(Instant::now());
        assert!(!cache.waiting(), "lookups in a row keep the window busy for ever");
        // Once all are done, the next one counts again.
        cache.forget(2);
        cache.in_flight = None;
        cache.note_looking(Instant::now());
        cache.request(3);
        cache.note_looking(Instant::now());
        assert!(cache.waiting());
    }

    #[cfg(unix)]
    #[test]
    fn the_store_is_the_listeners_alone_and_a_failed_write_leaves_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new("private");
        let store = tmp.0.join("album-covers.json");
        let raw = HashMap::from([("7".to_string(), "/music/front.jpg".to_string())]);
        save_store(&store, &raw);
        assert_eq!(std::fs::metadata(&store).unwrap().permissions().mode() & 0o777, 0o600);
        // A folder stands where the file should go: the rename fails.
        let taken = tmp.0.join("taken.json");
        std::fs::create_dir_all(taken.join("full")).unwrap();
        save_store(&taken, &raw);
        let left: Vec<_> = std::fs::read_dir(&tmp.0).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().contains(".tmp.")).collect();
        assert!(left.is_empty(), "{left:?}");
    }
}
