//! Picture resolution for a selected artist in Search and Artists (#394).
//!
//! Priority order (first hit wins):
//! 1. The picture chosen by the listener in Chilpa (`api.artist_art(name)`).
//! 2. An artist photo via Chilpa's `PortraitRequest`, reusing `radio_cover`'s
//!    portrait helper: asked only after the cursor rests on one artist for
//!    `artist_dwell`, never for a whole list, only while online lookups are on,
//!    caching hits and misses (never `Silent`, and skipping stand-in names).
//! 3. The cover of one album credited to the artist, always the same one for
//!    the same library: most played, else most songs with an existing picture
//!    file, ties broken by newest year then title; non-compilations before
//!    compilations while any non-compilation exists. Resolved off the drawing
//!    thread (`artist_shelf` + worker file check).
//! 4. Fallback to today's `artist.artwork_path`.
//!
//! Invariants:
//! - Every async answer carries `(artist_key, gen)` so a late reply never
//!   lands on another artist.
//! - Dropping `PortraitRequest` when the cursor leaves an artist cancels the
//!   request without recording a miss.
//! - `beside()` and `shelves.rs` read cached state only and never block on
//!   network or disk scans.

use super::radio_cover::{online_pictures_allowed, request_portrait_with};
use super::{App, Item};
use chilpa_api::{Album, PortraitImage, PortraitOutcome, PortraitRequest};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// Default cursor dwell before starting an online artist portrait lookup.
pub(super) const PORTRAIT_DWELL: Duration = Duration::from_millis(300);
/// Default cursor dwell before starting the off-thread credited-album lookup.
pub(super) const ALBUM_DWELL: Duration = Duration::from_millis(50);
/// Maximum artist entries retained in memory.
const MAX_ARTIST_CACHE: usize = 256;

/// Test hook type for overriding `chilpa_api::request_artist_portrait` without network I/O.
pub type PortraitStarter = Box<dyn FnMut(&str, Box<dyn FnOnce(PortraitImage) + Send>) -> Option<PortraitRequest>>;

/// Background answer arriving on `ArtistPictures`'s channel.
pub enum Answer {
    Chosen {
        key: String,
        gen: u64,
        art_rev: i32,
        path: Option<String>,
    },
    Portrait {
        key: String,
        gen: u64,
        path: Option<String>,
        outcome: PortraitOutcome,
    },
    AlbumCover {
        key: String,
        gen: u64,
        library_gen: u64,
        path: Option<String>,
    },
}

#[derive(Clone, Debug, Default)]
struct ArtistEntry {
    chosen_rev: Option<i32>,
    chosen_path: Option<String>,
    portrait_done: bool,
    portrait_path: Option<String>,
    album_done: bool,
    album_cover: Option<String>,
}

/// Normalizes an artist name for cache keys and generation checks.
pub fn artist_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Whether `name` is one of the compilation stand-in names Chilpa uses.
fn is_various_artist(name: &str) -> bool {
    chilpa_chiltuipa_copies::credit_key(name) == "various artists"
}

/// Whether an album is a compilation (either a Various Artists stand-in or a torn server compilation).
pub fn is_compilation_album(album: &Album, torn_ids: &HashSet<i64>) -> bool {
    torn_ids.contains(&album.id) || is_various_artist(&album.artist)
}

struct Candidate<'a> {
    compilation: bool,
    plays: usize,
    tracks: usize,
    year: Option<i32>,
    title_lower: String,
    title: &'a str,
    id: i64,
    artwork_path: &'a str,
}

/// Ranks credited albums that have a non-empty `artwork_path` in Step 3 priority order:
/// 1. Non-compilation before compilation.
/// 2. Most played (`play_count` descending).
/// 3. Most songs (`track_count` descending).
/// 4. Newest year (`year` descending, `None` or `<= 0` last).
/// 5. Title ascending (case-insensitive, then exact), then `id` ascending.
pub fn ranked_album_cover_candidates(albums: &[Album], torn_ids: &HashSet<i64>) -> Vec<String> {
    let mut eligible: Vec<Candidate<'_>> = albums
        .iter()
        .filter(|a| !a.artwork_path.is_empty())
        .map(|a| Candidate {
            compilation: is_compilation_album(a, torn_ids),
            plays: a.play_count,
            tracks: a.track_count,
            year: a.year.filter(|&y| y > 0),
            title_lower: a.title.to_lowercase(),
            title: a.title.as_str(),
            id: a.id,
            artwork_path: a.artwork_path.as_str(),
        })
        .collect();
    eligible.sort_by(|a, b| {
        a.compilation
            .cmp(&b.compilation)
            .then_with(|| b.plays.cmp(&a.plays))
            .then_with(|| b.tracks.cmp(&a.tracks))
            .then_with(|| b.year.cmp(&a.year))
            .then_with(|| a.title_lower.cmp(&b.title_lower))
            .then_with(|| a.title.cmp(b.title))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut seen = HashSet::new();
    eligible
        .into_iter()
        .map(|item| item.artwork_path.to_string())
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

/// Manages dwell, cancellation, caching, and off-thread resolution for selected artist pictures.
pub struct ArtistPictures {
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    current_key: Option<String>,
    current_name: String,
    current_gen: u64,
    library_gen: u64,
    art_revision: i32,
    portrait_dwell_until: Option<Instant>,
    album_dwell_until: Option<Instant>,
    chosen_pending: Option<(String, u64)>,
    album_shelf_waiting: bool,
    album_pending: Option<(String, u64)>,
    portrait_req: Option<PortraitRequest>,
    portrait_pending: Option<(String, u64)>,
    portrait_silent_gen: Option<u64>,
    portrait_retry_after: Option<(u64, Instant)>,
    entries: HashMap<String, ArtistEntry>,
    order: VecDeque<String>,
    portrait_hook: Option<PortraitStarter>,
    portrait_requests: usize,
}

impl Default for ArtistPictures {
    fn default() -> Self {
        let (tx, rx) = channel();
        ArtistPictures {
            tx,
            rx,
            current_key: None,
            current_name: String::new(),
            current_gen: 0,
            library_gen: 0,
            art_revision: 0,
            portrait_dwell_until: None,
            album_dwell_until: None,
            chosen_pending: None,
            album_shelf_waiting: false,
            album_pending: None,
            portrait_req: None,
            portrait_pending: None,
            portrait_silent_gen: None,
            portrait_retry_after: None,
            entries: HashMap::new(),
            order: VecDeque::new(),
            portrait_hook: None,
            portrait_requests: 0,
        }
    }
}

impl ArtistPictures {
    pub fn sender(&self) -> Sender<Answer> {
        self.tx.clone()
    }

    pub fn current_gen(&self) -> u64 {
        self.current_gen
    }

    pub fn portrait_requests_sent(&self) -> usize {
        self.portrait_requests
    }

    pub fn set_portrait_hook(&mut self, hook: Option<PortraitStarter>) {
        self.portrait_hook = hook;
    }

    /// True while an off-thread local artist picture check (Step 1 file check or Step 3 album lookup) is in flight.
    pub fn album_waiting(&self) -> bool {
        self.chosen_pending.is_some()
            || self.album_shelf_waiting
            || self.album_pending.is_some()
            || self.album_dwell_until.is_some_and(|at| {
                self.current_key.as_ref().is_some_and(|key| {
                    let entry = self.entries.get(key);
                    !entry.is_some_and(|e| e.album_done)
                        && !entry.is_some_and(|e| e.chosen_rev == Some(self.art_revision) && e.chosen_path.is_some())
                        && Instant::now() < at + Duration::from_millis(5)
                })
            })
    }

    /// True while waiting for the portrait dwell timer to fire (wakes the event loop at `SOON`).
    pub fn dwell_waiting(&self) -> bool {
        let Some(key) = &self.current_key else { return false };
        if self.portrait_pending.is_some()
            || self.portrait_silent_gen == Some(self.current_gen)
            || is_various_artist(&self.current_name)
        {
            return false;
        }
        let entry = self.entries.get(key);
        let has_chosen = entry.is_some_and(|e| e.chosen_rev == Some(self.art_revision) && e.chosen_path.is_some());
        let portrait_done = entry.is_some_and(|e| e.portrait_done);
        !has_chosen
            && !portrait_done
            && online_pictures_allowed()
            && self.portrait_dwell_until.is_some()
    }

    pub fn library_changed(&mut self) {
        self.library_gen = self.library_gen.wrapping_add(1);
        self.album_shelf_waiting = false;
        self.album_pending = None;
        for entry in self.entries.values_mut() {
            entry.album_done = false;
            entry.album_cover = None;
        }
    }

    pub fn artwork_changed(&mut self, art_revision: i32) {
        if self.art_revision != art_revision {
            self.art_revision = art_revision;
            self.chosen_pending = None;
        }
    }

    /// Returns the best cached picture path for `name` (Steps 1-3), or `None` to fall back to Step 4.
    pub fn resolved(&self, name: &str, art_revision: i32) -> Option<String> {
        let key = artist_key(name);
        let entry = self.entries.get(&key)?;
        if entry.chosen_rev == Some(art_revision) {
            if let Some(path) = &entry.chosen_path {
                return Some(path.clone());
            }
        }
        if let Some(path) = &entry.portrait_path {
            return Some(path.clone());
        }
        if let Some(path) = &entry.album_cover {
            return Some(path.clone());
        }
        None
    }

    /// Returns whether Step 1 has already been resolved for `name` at `art_revision`.
    pub fn chosen_resolved(&self, name: &str, art_revision: i32) -> bool {
        let key = artist_key(name);
        self.entries.get(&key).is_some_and(|e| e.chosen_rev == Some(art_revision))
    }

    fn entry_mut(&mut self, key: String) -> &mut ArtistEntry {
        if !self.entries.contains_key(&key) {
            while self.order.len() >= MAX_ARTIST_CACHE {
                if let Some(old) = self.order.pop_front() {
                    self.entries.remove(&old);
                }
            }
            self.order.push_back(key.clone());
        }
        self.entries.entry(key).or_default()
    }

    /// Drains finished background answers. Returns `true` when the active artist's picture may have changed.
    pub fn collect(&mut self) -> bool {
        let mut changed = false;
        while let Ok(answer) = self.rx.try_recv() {
            match answer {
                Answer::Chosen { key, gen, art_rev, path } => {
                    if self.chosen_pending.as_ref().is_some_and(|(k, g)| *k == key && *g == gen) {
                        self.chosen_pending = None;
                    }
                    if art_rev == self.art_revision {
                        let entry = self.entry_mut(key.clone());
                        entry.chosen_rev = Some(art_rev);
                        entry.chosen_path = path;
                        if self.current_key.as_deref() == Some(key.as_str()) && self.current_gen == gen {
                            changed = true;
                        }
                    }
                }
                Answer::Portrait { key, gen, path, outcome } => {
                    if self.portrait_pending.as_ref().is_some_and(|(k, g)| *k == key && *g == gen) {
                        self.portrait_pending = None;
                    }
                    // Late answers for an earlier artist or generation must never land on the current artist.
                    if self.current_key.as_deref() != Some(key.as_str()) || self.current_gen != gen {
                        continue;
                    }
                    self.portrait_req = None;
                    match outcome {
                        PortraitOutcome::Found | PortraitOutcome::Missing => {
                            let entry = self.entry_mut(key);
                            entry.portrait_done = true;
                            entry.portrait_path = path;
                            changed = true;
                        }
                        PortraitOutcome::Silent => {
                            self.portrait_silent_gen = Some(gen);
                        }
                        PortraitOutcome::Off => {}
                    }
                }
                Answer::AlbumCover { key, gen, library_gen, path } => {
                    if self.album_pending.as_ref().is_some_and(|(k, g)| *k == key && *g == gen) {
                        self.album_pending = None;
                    }
                    if library_gen == self.library_gen {
                        let entry = self.entry_mut(key.clone());
                        entry.album_done = true;
                        entry.album_cover = path;
                        if self.current_key.as_deref() == Some(key.as_str()) && self.current_gen == gen {
                            changed = true;
                        }
                    }
                }
            }
        }
        changed
    }

    /// Updates cursor selection and resets dwell timers / cancels in-flight portrait requests on change.
    pub fn observe(
        &mut self,
        selected: Option<&str>,
        portrait_dwell: Duration,
        album_dwell: Duration,
        art_revision: i32,
    ) {
        self.artwork_changed(art_revision);
        let next_key = selected.map(artist_key).filter(|k| !k.is_empty());
        if next_key == self.current_key {
            return;
        }
        self.current_gen = self.current_gen.wrapping_add(1);
        // Dropping cancels any in-flight PortraitRequest without recording a miss.
        self.portrait_req = None;
        self.portrait_pending = None;
        self.portrait_silent_gen = None;
        self.portrait_retry_after = None;
        self.chosen_pending = None;
        self.album_shelf_waiting = false;
        self.album_pending = None;
        if let (Some(key), Some(name)) = (next_key, selected) {
            let now = Instant::now();
            self.current_key = Some(key);
            self.current_name = name.to_string();
            self.portrait_dwell_until = Some(now + portrait_dwell);
            self.album_dwell_until = Some(now + album_dwell);
        } else {
            self.current_key = None;
            self.current_name.clear();
            self.portrait_dwell_until = None;
            self.album_dwell_until = None;
        }
    }

    /// Triggers Step 2 portrait lookup when dwell has elapsed and online lookups are allowed.
    fn maybe_start_portrait(&mut self, online_allowed: bool) -> bool {
        let Some(key) = self.current_key.clone() else { return false };
        if !online_allowed
            || self.portrait_pending.is_some()
            || self.chosen_pending.is_some()
            || is_various_artist(&self.current_name)
        {
            return false;
        }
        let gen = self.current_gen;
        if self.portrait_silent_gen == Some(gen) {
            return false;
        }
        let now = Instant::now();
        if self.portrait_dwell_until.is_some_and(|at| now < at) {
            return false;
        }
        if self.portrait_retry_after.is_some_and(|(g, at)| g == gen && now < at) {
            return false;
        }
        let entry = self.entries.get(&key);
        if entry.is_some_and(|e| e.chosen_rev == Some(self.art_revision) && e.chosen_path.is_some()) {
            return false;
        }
        if entry.is_some_and(|e| e.portrait_done) {
            return false;
        }

        self.portrait_pending = Some((key.clone(), gen));
        self.portrait_requests += 1;
        let tx = self.tx.clone();
        let cb_key = key.clone();
        let name = self.current_name.clone();
        let req = if let Some(hook) = self.portrait_hook.as_mut() {
            request_portrait_with(&name, |artist, cb| hook(artist, cb), move |path, outcome| {
                let valid = path.filter(|p| !p.is_empty() && Path::new(p).is_file());
                let _ = tx.send(Answer::Portrait { key: cb_key, gen, path: valid, outcome });
            })
        } else {
            super::radio_cover::request_portrait(&name, move |path, outcome| {
                let valid = path.filter(|p| !p.is_empty() && Path::new(p).is_file());
                let _ = tx.send(Answer::Portrait { key: cb_key, gen, path: valid, outcome });
            })
        };
        self.portrait_req = req;
        // A synchronous hook or fast mock can answer before returning; collect it on this tick.
        let collected = self.collect();
        if self.portrait_req.is_none()
            && self.portrait_silent_gen != Some(gen)
            && !self.entries.get(&key).is_some_and(|e| e.portrait_done)
        {
            self.portrait_pending = None;
            self.portrait_retry_after = Some((gen, Instant::now() + Duration::from_secs(2)));
        }
        collected
    }
}

impl App {
    /// The picture to draw for an `Item::Artist` (Steps 1-4). Reads cached state only.
    pub fn artist_picture(&self, name: &str, fallback: &str) -> String {
        self.artist_pictures
            .resolved(name, self.art_revision)
            .unwrap_or_else(|| fallback.to_string())
    }

    /// Drives background resolution of Step 1 file check, Step 2 dwell+PortraitRequest, and Step 3 album lookup.
    pub(super) fn artist_pictures_tick(&mut self) -> bool {
        let mut changed = self.artist_pictures.collect();
        let selected = if self.queue.is_none()
            && !self.lyrics
            && !self.immersive
            && self.sheet.is_none()
            && !self.page_over()
        {
            let cursor = self.page().cursor;
            match self.item(cursor) {
                Some(Item::Artist(artist)) => Some(artist.name),
                _ => None,
            }
        } else {
            None
        };
        let art_rev = self.art_revision;
        self.artist_pictures.observe(
            selected.as_deref(),
            self.artist_dwell,
            self.artist_album_dwell,
            art_rev,
        );
        let Some(key) = self.artist_pictures.current_key.clone() else {
            return changed;
        };
        let name = self.artist_pictures.current_name.clone();
        let gen = self.artist_pictures.current_gen;

        // Step 1: chosen artist picture (`api.artist_art`).
        if !self.artist_pictures.chosen_resolved(&name, art_rev)
            && self.artist_pictures.chosen_pending.is_none()
        {
            let chosen = self.api.artist_art(&name);
            if chosen.is_empty() {
                let entry = self.artist_pictures.entry_mut(key.clone());
                entry.chosen_rev = Some(art_rev);
                entry.chosen_path = None;
            } else {
                if self.worker.is_none() {
                    self.worker = self.api.query_worker();
                }
                let tx = self.artist_pictures.sender();
                let k = key.clone();
                let sent = self.worker.as_ref().is_some_and(|w| {
                    w.submit_checked(move |_| {
                        let valid = Path::new(&chosen).is_file().then_some(chosen);
                        let _ = tx.send(Answer::Chosen { key: k, gen, art_rev, path: valid });
                    })
                });
                if sent {
                    self.artist_pictures.chosen_pending = Some((key.clone(), gen));
                } else {
                    self.worker = None;
                    let entry = self.artist_pictures.entry_mut(key.clone());
                    entry.chosen_rev = Some(art_rev);
                    entry.chosen_path = None;
                }
            }
        }

        let has_chosen = self
            .artist_pictures
            .entries
            .get(&key)
            .is_some_and(|e| e.chosen_rev == Some(art_rev) && e.chosen_path.is_some());
        if has_chosen {
            self.artist_pictures.album_shelf_waiting = false;
            return changed;
        }

        // Step 3: cover of the best credited album (off the drawing thread).
        let album_done = self
            .artist_pictures
            .entries
            .get(&key)
            .is_some_and(|e| e.album_done);
        if !album_done
            && self.artist_pictures.album_pending.is_none()
            && self.artist_pictures.chosen_pending.is_none()
            && self.artist_pictures.album_dwell_until.is_none_or(|at| Instant::now() >= at)
        {
            let shelf = self.api.artist_shelf(&name, false, "default", "", "");
            if shelf.choices.is_empty() {
                self.artist_pictures.album_shelf_waiting = true;
            } else {
                self.artist_pictures.album_shelf_waiting = false;
                let torn_ids: HashSet<i64> = self
                    .torn
                    .iter()
                    .flatten()
                    .flatten()
                    .copied()
                    .collect();
                let candidates = ranked_album_cover_candidates(&shelf.albums, &torn_ids);
                let lib_gen = self.artist_pictures.library_gen;
                if candidates.is_empty() {
                    let entry = self.artist_pictures.entry_mut(key.clone());
                    entry.album_done = true;
                    entry.album_cover = None;
                    changed = true;
                } else {
                    if self.worker.is_none() {
                        self.worker = self.api.query_worker();
                    }
                    let tx = self.artist_pictures.sender();
                    let k = key.clone();
                    let sent = self.worker.as_ref().is_some_and(|w| {
                        w.submit_checked(move |_| {
                            let valid = candidates.into_iter().find(|p| Path::new(p).is_file());
                            let _ = tx.send(Answer::AlbumCover {
                                key: k,
                                gen,
                                library_gen: lib_gen,
                                path: valid,
                            });
                        })
                    });
                    if sent {
                        self.artist_pictures.album_pending = Some((key, gen));
                    } else {
                        self.worker = None;
                        let entry = self.artist_pictures.entry_mut(key);
                        entry.album_done = true;
                        entry.album_cover = None;
                    }
                }
            }
        }

        // Step 2: online artist portrait after cursor dwell.
        changed |= self.artist_pictures.maybe_start_portrait(online_pictures_allowed());
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn album(id: i64, title: &str, artist: &str, year: Option<i32>, tracks: usize, plays: usize, art: &str) -> Album {
        Album {
            id,
            title: title.into(),
            artist: artist.into(),
            year,
            track_count: tracks,
            artwork_path: art.into(),
            play_count: plays,
            explicit: None,
            ai_generated: None,
        }
    }

    #[test]
    fn ranked_album_cover_candidates_orders_by_compilation_plays_songs_year_title() {
        let torn: HashSet<i64> = [10].into_iter().collect();
        let albums = vec![
            // Compilation with highest plays loses to any non-compilation.
            album(1, "Greatest", "Various Artists", Some(2022), 20, 99, "/va.png"),
            // Torn compilation also loses to non-compilation.
            album(10, "Torn Hits", "Band", Some(2023), 25, 50, "/torn.png"),
            // Empty artwork_path is excluded.
            album(2, "Unpictured Hit", "Band", Some(2020), 15, 20, ""),
            // Ties on plays=5, tracks=10, year=2015 -> title ascending ("Alpha" before "Beta").
            album(3, "Beta", "Band", Some(2015), 10, 5, "/beta.png"),
            album(4, "Alpha", "Band", Some(2015), 10, 5, "/alpha.png"),
            // Same plays=5, tracks=10, newer year=2018 beats 2015.
            album(5, "Zebra", "Band", Some(2018), 10, 5, "/zebra.png"),
            // Same plays=5, more tracks=12 beats 10.
            album(6, "Long", "Band", Some(2010), 12, 5, "/long.png"),
            // More plays=8 beats plays=5 even with fewer tracks.
            album(7, "Most Played", "Band", Some(2001), 3, 8, "/played.png"),
        ];
        assert_eq!(
            ranked_album_cover_candidates(&albums, &torn),
            vec!["/played.png", "/long.png", "/zebra.png", "/alpha.png", "/beta.png", "/va.png", "/torn.png"]
        );
    }

    #[test]
    fn dwell_and_cancellation_skip_passing_artists_and_ignore_late_answers() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-artist-pic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let photo_b = dir.join("b.png");
        image::RgbImage::from_pixel(8, 8, image::Rgb([10, 20, 30])).save(&photo_b).unwrap();
        let photo_a = dir.join("a.png");
        image::RgbImage::from_pixel(8, 8, image::Rgb([40, 50, 60])).save(&photo_a).unwrap();

        let mut ap = ArtistPictures::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_c = calls.clone();
        ap.set_portrait_hook(Some(Box::new(move |_name, _cb| {
            calls_c.fetch_add(1, Ordering::SeqCst);
            None
        })));

        // Move from A to B before dwell expires: A must never send a portrait request.
        ap.observe(Some("Artist A"), Duration::from_millis(500), Duration::ZERO, 0);
        ap.maybe_start_portrait(true);
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        ap.observe(Some("Artist B"), Duration::ZERO, Duration::ZERO, 0);
        let gen_b = ap.current_gen();
        // Offline asks nothing.
        ap.maybe_start_portrait(false);
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // Online after dwell asks once.
        ap.maybe_start_portrait(true);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Late answer from Artist A (old gen) must not land on Artist B.
        ap.sender()
            .send(Answer::Portrait {
                key: artist_key("Artist A"),
                gen: gen_b.wrapping_sub(1),
                path: Some(photo_a.to_string_lossy().into()),
                outcome: PortraitOutcome::Found,
            })
            .unwrap();
        assert!(!ap.collect());
        assert_eq!(ap.resolved("Artist B", 0), None);

        // Valid answer for B lands on B and is remembered.
        ap.sender()
            .send(Answer::Portrait {
                key: artist_key("Artist B"),
                gen: gen_b,
                path: Some(photo_b.to_string_lossy().into()),
                outcome: PortraitOutcome::Found,
            })
            .unwrap();
        assert!(ap.collect());
        assert_eq!(ap.resolved("Artist B", 0).as_deref(), Some(photo_b.to_string_lossy().as_ref()));

        // Moving away and back to B reuses cached hit without asking again.
        ap.observe(Some("Artist A"), Duration::ZERO, Duration::ZERO, 0);
        ap.observe(Some("Artist B"), Duration::ZERO, Duration::ZERO, 0);
        ap.maybe_start_portrait(true);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_english_compilation_credit_and_standin_row_skip_portrait_lookup() {
        let torn = HashSet::new();
        let albums = vec![
            album(1, "German Mix", "Verschiedene Künstler", Some(2023), 20, 50, "/mix.png"),
            album(2, "Own Record", "Artist", Some(2015), 8, 1, "/own.png"),
        ];
        assert_eq!(
            ranked_album_cover_candidates(&albums, &torn),
            vec!["/own.png", "/mix.png"]
        );
        assert!(is_various_artist("Verschiedene Künstler"));
        assert!(is_various_artist("オムニバス"));

        let mut ap = ArtistPictures::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_c = calls.clone();
        ap.set_portrait_hook(Some(Box::new(move |_name, cb| {
            calls_c.fetch_add(1, Ordering::SeqCst);
            cb(PortraitImage { path: String::new(), outcome: PortraitOutcome::Missing, ..Default::default() });
            None
        })));

        for standin in ["Various Artists", "Verschiedene Künstler"] {
            ap.observe(Some(standin), Duration::ZERO, Duration::ZERO, 0);
            assert!(!ap.dwell_waiting(), "stand-in {standin} must not wait for portrait dwell");
            ap.maybe_start_portrait(true);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0, "stand-in names must never ask for a portrait");
        assert_eq!(ap.portrait_requests_sent(), 0);
    }

    #[test]
    fn silent_portrait_does_not_retry_while_resting_and_asks_again_on_next_visit() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-artist-silent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let photo = dir.join("found.png");
        image::RgbImage::from_pixel(8, 8, image::Rgb([30, 60, 90])).save(&photo).unwrap();

        let mut ap = ArtistPictures::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_c = calls.clone();
        let photo_s = photo.to_string_lossy().to_string();
        ap.set_portrait_hook(Some(Box::new(move |_name, cb| {
            let n = calls_c.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                cb(PortraitImage { path: String::new(), outcome: PortraitOutcome::Silent, ..Default::default() });
            } else {
                cb(PortraitImage { path: photo_s.clone(), outcome: PortraitOutcome::Found, ..Default::default() });
            }
            None
        })));

        // First visit: service is Silent. Must ask once and stay quiet while cursor rests.
        ap.observe(Some("Miles Davis"), Duration::ZERO, Duration::ZERO, 0);
        ap.maybe_start_portrait(true);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(ap.portrait_requests_sent(), 1);
        assert_eq!(ap.resolved("Miles Davis", 0), None);
        assert!(!ap.dwell_waiting(), "must not keep waiting after Silent while resting");
        for _ in 0..5 {
            ap.maybe_start_portrait(true);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "must not retry while resting after Silent");

        // Second visit (leave and return): asks again and gets Found.
        ap.observe(Some("John Coltrane"), Duration::ZERO, Duration::ZERO, 0);
        ap.observe(Some("Miles Davis"), Duration::ZERO, Duration::ZERO, 0);
        ap.maybe_start_portrait(true);
        assert_eq!(calls.load(Ordering::SeqCst), 2, "must ask again on next visit after Silent");
        assert_eq!(ap.resolved("Miles Davis", 0).as_deref(), Some(photo.to_string_lossy().as_ref()));

        // Third visit: Found is remembered, so no new request is made.
        ap.observe(Some("John Coltrane"), Duration::ZERO, Duration::ZERO, 0);
        ap.observe(Some("Miles Davis"), Duration::ZERO, Duration::ZERO, 0);
        ap.maybe_start_portrait(true);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
