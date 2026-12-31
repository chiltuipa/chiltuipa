//! Song Swarm: a list of songs that fit one song.
//!
//! The score, the rules and the reasons are in `chilpa-chiltuipa-mix`; this file reads
//! the library into it (once, at the first list, not at the start of the
//! program), asks `mix_alike` who sounds alike, keeps what was seen for "again", and turns the answer into a
//! page and a playlist.
//!
//! Invariants: the library is read only through `chilpa-api`, never the
//! database file; the part that takes long (the ids of all songs, the genres
//! and years of each) runs on the query thread, and the rest is read on the
//! tick a few thousand songs at a time, so the window never waits; a page is
//! drawn once for its route key (`mix:SEED:LENGTH:VARIATION`) and kept as drawn
//! (`mix_kept.rs`), whatever a sync or a scan brings; reasons are worded from the `Why` data through the
//! catalogs, never from the English `reason` string; tag text
//! goes through the one filter of the window like all text, and the name of a saved list through `clean`; nothing is stored.

use crate::reader::clean;
use super::mix_kept::{place_of, Key, Lists};
use super::mix_recent::{fresh_seed, now, Recents};
use super::{route, App, Item, Rows};
use chilpa_api::navigation::{Route, Screen};
use chilpa_api::{Filter, TrackOrder};
use chilpa_chiltuipa_mix::{Allow, Context, Library, Options, Playlist, Why, Widened};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// A song of the open list: its place on the page, its path and its id.
type Listed = (usize, String, i64);

/// How long after a blacklist change every change of the library reads it again, also during a sync: mostly Chilpa has
/// written down by then what the list hides. After that see `MixState::look_due`.
const BLOCK_SETTLE: std::time::Duration = std::time::Duration::from_secs(5);
/// How often a list is drawn again because Chilpa hides songs of it by now.
const DRAWS: usize = 4;
/// Songs read from the library in one go, and how long one tick may keep reading.
const CHUNK: usize = 250;
const BUDGET: std::time::Duration = std::time::Duration::from_millis(6);
/// The key of a mix page's route starts with this.
const KEY: &str = "mix:";
/// What the listener reads on the page. A name, the same in every language.
pub(super) const NAME: &str = "Song Swarm";
/// So many draws keep what they were started from.
const MADE: usize = 20;
/// More genres than this are not asked for one by one, and no more of a name is kept than `chilpa-chiltuipa-mix` reads.
const MOST_GENRES: usize = 2_000;
const GENRE_CHARS: usize = 256;
const DEFAULT_LEN: usize = 25;
const MOST: usize = 100;
/// So many playlists are read, and only such as have a hand's work in them.
const LISTS_READ: usize = 100;
const LIST_SONGS: usize = 300;

/// What the query thread brings: every song id, and the genres of those that have them.
struct Bulk {
    ids: Vec<i64>,
    genres: HashMap<i64, Vec<String>>,
}

enum Phase {
    Idle,
    Reading(Receiver<Result<Bulk, String>>),
    /// The rows of the songs, a chunk a tick, and the year and the artist of each album met.
    Rows { bulk: Box<Bulk>, tracks: Vec<chilpa_chiltuipa_mix::Track>, at: usize, albums: HashMap<i64, (Option<i32>, String)> },
    /// The index of the songs is built on a thread of its own.
    Building(Receiver<Library>),
    Ready(Box<Library>),
}

/// What the listener started a Song Swarm from: the kind of row and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SeedKind {
    Playlist,
    Album,
    Artist,
    Song,
}

type MixSeed = (Option<(i64, SeedFrom)>, Option<String>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct SeedFrom {
    kind: SeedKind,
    name: String,
}

impl SeedFrom {
    fn label(&self, api: &chilpa_api::Chilpa) -> String {
        let name = clean(&self.name);
        match self.kind {
            SeedKind::Playlist => api.tf("Song Swarm from playlist: {}", "Song Swarm from playlist: {}", 1, &[&name]),
            SeedKind::Album => api.tf("Song Swarm from album: {}", "Song Swarm from album: {}", 1, &[&name]),
            SeedKind::Artist => api.tf("Song Swarm from artist: {}", "Song Swarm from artist: {}", 1, &[&name]),
            SeedKind::Song => api.tf("Song Swarm from song: {}", "Song Swarm from song: {}", 1, &[&name]),
        }
    }
}

/// What the mix keeps between pages.
pub(super) struct MixState {
    phase: Phase,
    /// The pages that wait for the library: their visit and route.
    waiting: Vec<(u64, Route)>,
    /// The lists made: a page that is read or opened again shows the same list.
    made: Lists,
    /// What the last swarms had (kept in a file for some days), for the draw to step back from.
    recents: Recents,
    /// Draws that came from "again": the page does not announce them again.
    again: std::collections::HashSet<u64>,
    /// What each draw was started from (playlist, album, artist, or song), keyed by variation.
    origins: HashMap<u64, SeedFrom>,
    /// Insertion order of `origins` so the oldest entry is evicted when full.
    origin_order: std::collections::VecDeque<u64>,
    /// The listener's own playlists, and those still to be read.
    playlists: Vec<Playlist>,
    lists_left: Vec<(i64, String)>,
    /// The library changed since it was read, in a scan that still ran.
    stale: bool,
    /// When `library_syncing` was last asked while `stale` waits for a sync to finish.
    sync_checked: Option<std::time::Instant>,
    /// Snapshot of Chilpa's blacklist when the library was read, so blacklist changes always reload.
    block_seen: String,
    /// When the blacklist was last seen to change. Chilpa writes down what it hides later, at no known time.
    block_at: Option<std::time::Instant>,
    /// When the library that is kept was in.
    ready_at: Option<std::time::Instant>,
    /// A sync or scan ran while the library was read: it can have songs that Chilpa hides only a little after they came,
    /// so Chilpa is asked again about each song that is drawn or shown.
    unsure: bool,
    /// The blacklist changed: the lists that are shown are looked through on the next tick.
    look_again: bool,
    /// The songs put into the library after it was read. Chilpa writes down what the blacklist hides a little after a
    /// song came, so these are asked for again each time.
    late: HashSet<i64>,
}

impl MixState {
    fn record_origin(&mut self, variation: u64, from: SeedFrom) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.origins.entry(variation) {
            entry.insert(from);
            return;
        }
        while self.origins.len() >= MADE {
            if let Some(oldest) = self.origin_order.pop_front() {
                self.origins.remove(&oldest);
            } else {
                break;
            }
        }
        self.origin_order.push_back(variation);
        self.origins.insert(variation, from);
    }

    /// Decides whether a library change is deferred during a running sync, or resets the cached library.
    /// Returns `None` when deferred (`stale = true`), or `Some(keep_waiting)` when reset.
    fn forget_step(&mut self, sync_change: bool, summary: String, syncing: bool, now: std::time::Instant) -> Option<bool> {
        let blocks_changed = summary != self.block_seen;
        if blocks_changed {
            self.look_again |= !self.block_seen.is_empty();
            self.block_at = Some(now);
        }
        let force_block = self.block_at.is_some_and(|at| now.saturating_duration_since(at) < BLOCK_SETTLE);
        // A scan or server sync says so again and again; keep reading or keep what was read until it is through,
        // unless the blacklist changed (or its background write is still settling, which must take effect at once).
        if sync_change && !force_block && !matches!(self.phase, Phase::Idle) && syncing {
            self.stale = true;
            return None;
        }
        self.stale = false;
        self.sync_checked = None;
        self.phase = Phase::Idle;
        self.block_seen = summary;
        Some(force_block)
    }

    /// Whether a library that changed during a sync is read again before the sync ends, because of the blacklist.
    /// Chilpa tries for a minute and more to write down what the list hides while the library is busy, and does not say
    /// which change of the library was that one. So it is read again when what is kept is a quarter as old as the change
    /// of the list: soon at first, then ever more rarely, which a long sync of a large library can bear.
    fn look_due(&self, now: std::time::Instant) -> bool {
        let (Some(block), Some(ready)) = (self.block_at, self.ready_at) else { return false };
        self.stale && matches!(self.phase, Phase::Ready(_)) && now.saturating_duration_since(ready) * 4 >= now.saturating_duration_since(block)
    }
}

impl Default for MixState {
    fn default() -> Self {
        MixState { phase: Phase::Idle, waiting: Vec::new(), made: Lists::default(), recents: Recents::default(), again: Default::default(), origins: HashMap::new(), origin_order: std::collections::VecDeque::new(), playlists: Vec::new(), lists_left: Vec::new(), stale: false, sync_checked: None, block_seen: String::new(), block_at: None, ready_at: None, unsure: false, look_again: false, late: HashSet::new() }
    }
}

/// A route key's parts: the seed, the length and the number of the draw (a new one for every list).
fn parse_key(key: &str) -> Option<Key> {
    let mut parts = key.strip_prefix(KEY)?.split(':');
    let seed = parts.next()?.parse().ok()?;
    let len = parts.next()?.parse().ok()?;
    let variation = parts.next()?.parse().ok()?;
    Some((seed, len, variation))
}

impl App {
    /// `:swarm` (or `:mix`), `:swarm 50`, `:swarm again`, `:swarm save`.
    pub(super) fn mix_command(&mut self, rest: &str) -> Result<(), String> {
        match rest {
            "" => self.mix_from_song(DEFAULT_LEN),
            "again" => self.mix_again(),
            "playing" => self.mix_from_playing(DEFAULT_LEN),
            "save" | "keep" => self.mix_keep_one(),
            "on" => self.infinite_play(true),
            "off" => self.infinite_play(false),
            similar if similar.split_whitespace().next() == Some("similar") => self.mix_similar(similar["similar".len()..].trim()),
            number => match number.parse::<usize>() {
                Ok(n) if (1..=MOST).contains(&n) => self.mix_from_song(n),
                Ok(_) => Err(self.api.tf("A Song Swarm has 1 to {} songs", "A Song Swarm has 1 to {} songs", 1, &[&MOST.to_string()])),
                Err(_) => self.swarm_words(number),
            },
        }
    }

    /// The key `R` on a song, record, artist or playlist, falling back to the playing song.
    pub(super) fn mix_key(&mut self) {
        if let Err(why) = self.mix_from_song(DEFAULT_LEN) {
            self.notice = why;
        }
    }

    /// The menu entry `o` -> `Song Swarm`: seeds from the highlighted item only.
    pub(super) fn mix_highlighted_key(&mut self) {
        if let Err(why) = self.mix_from_highlighted(DEFAULT_LEN) {
            self.notice = why;
        }
    }

    pub(super) fn mix_again_key(&mut self) {
        if let Err(why) = self.mix_again() {
            self.notice = why;
        }
    }

    /// The key `E` on the page.
    pub(super) fn infinite_key(&mut self) {
        if let Err(why) = self.infinite_play(!self.infinite_on()) {
            self.notice = why;
        }
    }

    /// Switches Chilpa's infinite play. It is one switch for every queue and it is kept in this
    /// program's settings, which start as those of desktop Chilpa; that file is never written.
    pub(super) fn infinite_play(&mut self, on: bool) -> Result<(), String> {
        if !self.set_infinite(on) {
            return Ok(());
        }
        self.notice = if !on {
            self.api.t("Infinite play is off")
        } else if self.api.repeat() == chilpa_api::Repeat::Off {
            self.api.t("Infinite play is on: chiltuipa adds songs like the last one when the queue runs out")
        } else {
            self.api.t("Infinite play is on, but adds nothing while repeat is on")
        };
        Ok(())
    }

    /// "Keep as playlist": the open list, or what the endless Song Swarm played last.
    pub(super) fn mix_keep_key(&mut self) {
        let result = if self.is_mix_page() { self.mix_save() } else { self.swarm_keep() };
        if let Err(why) = result {
            self.notice = why;
        }
    }

    /// Whether there is a swarm to keep: its page is open, or an endless one plays.
    pub(super) fn keeping_possible(&self) -> bool {
        self.is_mix_page() || self.swarm_plays()
    }

    pub(super) fn mix_save_key(&mut self) {
        if let Err(why) = self.mix_save() {
            self.notice = why;
        }
    }

    /// The keys of the mix on the keys sheet.
    pub(super) fn mix_help(&self, lines: &mut Vec<(String, String)>) {
        lines.push((String::new(), NAME.to_string()));
        lines.push(("R".into(), self.api.t("Songs that fit the one under the cursor, or the one that plays")));
        lines.push(("X".into(), self.api.t("On its page: another list from the same song")));
        lines.push(("E".into(), self.api.t("On its page: Infinite play on or off")));
        lines.push(("W".into(), self.api.t("On its page: save it as a playlist")));
    }

    pub(crate) fn is_mix_page(&self) -> bool {
        self.queue.is_none() && self.tabs.current().screen == Screen::Source && self.tabs.current().key.starts_with(KEY)
    }

    fn playing_seed(&mut self) -> Result<(i64, Option<String>), String> {
        if self.now.path.is_empty() {
            return Err(self.api.t("Nothing is playing"));
        }
        let path = self.now.path.clone();
        let found = self.playing_id(&path);
        if found.is_none_or(|id| id <= 0) && !self.now.title.is_empty() {
            let (title, by) = (self.now.title.clone(), self.now.artist.clone());
            let (id, note) = self.seed_for_service_song(&title, &by)?;
            return Ok((id, note));
        }
        match found {
            Some(id) if id > 0 => Ok((id, None)),
            _ => Err(self.api.t("Only a song of the library can start a Song Swarm")),
        }
    }

    fn mix_open(&mut self, seed: i64, len: usize, note: Option<String>, from: Option<SeedFrom>) {
        let variation = fresh_seed();
        if let Some(from) = from {
            self.mix.record_origin(variation, from);
        }
        self.go(route(Screen::Source, 0, &format!("{KEY}{seed}:{len}:{variation}")));
        if let Some(note) = note {
            self.notice = note;
        }
    }

    fn mix_from_playing(&mut self, len: usize) -> Result<(), String> {
        let (seed, note) = self.playing_seed()?;
        let from = if note.is_some() && !self.now.artist.is_empty() {
            SeedFrom { kind: SeedKind::Artist, name: self.now.artist.clone() }
        } else {
            let name = if self.now.title.is_empty() {
                self.api.track_rows(&[seed]).into_iter().flatten().next().map(|row| row.title).unwrap_or_default()
            } else {
                self.now.title.clone()
            };
            SeedFrom { kind: SeedKind::Song, name }
        };
        self.mix_open(seed, len, note, Some(from));
        Ok(())
    }

    /// The song a list starts from: the one under the cursor, the first of the record, artist or
    /// playlist under the cursor, or (when `allow_playing_fallback` is true) the one that plays.
    /// `Err` is a song the library does not have or an empty highlighted item when fallback is off.
    fn mix_seed(&mut self, allow_playing_fallback: bool) -> Result<MixSeed, String> {
        // A song of a service has no id of the library: the same song there, or its artist, is the seed.
        if let Some((title, by)) = self.service_song_under_cursor() {
            let (id, note) = self.seed_for_service_song(&title, &by)?;
            let from = if note.is_some() {
                SeedFrom { kind: SeedKind::Artist, name: by }
            } else {
                SeedFrom { kind: SeedKind::Song, name: title }
            };
            return Ok((Some((id, from)), note));
        }
        let cursor = self.page().cursor;
        let (found, missing_name) = match self.item(cursor) {
            Some(Item::Artist(artist)) => {
                let albums: Vec<i64> = self.api.artist_albums(&artist.name).iter().map(|a| a.id).collect();
                let id = albums.into_iter().flat_map(|id| self.editions_of(id)).flat_map(|(_, _, rows)| rows).map(|row| row.id).find(|id| *id > 0);
                let name = artist.name;
                (id.map(|id| (id, SeedKind::Artist, name.clone())), Some(name))
            }
            Some(Item::Playlist { id, name, .. }) => {
                let track = self.api.playlist_rows(id).into_iter().map(|row| row.id).find(|id| *id > 0);
                (track.map(|id| (id, SeedKind::Playlist, name.clone())), Some(name))
            }
            Some(Item::Album(album) | Item::Found { album, .. }) => {
                let first = self.chosen_ids().first().copied();
                if matches!(first, Some(id) if id <= 0) {
                    return Err(self.api.t("Only a song of the library can start a Song Swarm"));
                }
                let name = album.title;
                (first.map(|id| (id, SeedKind::Album, name.clone())), Some(name))
            }
            Some(Item::Edition { album_id, .. }) => {
                let first = self.chosen_ids().first().copied();
                if matches!(first, Some(id) if id <= 0) {
                    return Err(self.api.t("Only a song of the library can start a Song Swarm"));
                }
                let name = self.api.album(album_id).map(|a| a.title).unwrap_or_default();
                (first.map(|id| (id, SeedKind::Album, name.clone())), Some(name).filter(|n| !n.is_empty()))
            }
            Some(Item::Track { row, .. } | Item::Pick { row, .. }) => {
                if row.id <= 0 {
                    return Err(self.api.t("Only a song of the library can start a Song Swarm"));
                }
                (Some((row.id, SeedKind::Song, row.title)), None)
            }
            _ => (None, None),
        };
        if let Some((id, kind, name)) = found {
            return Ok((Some((id, SeedFrom { kind, name })), None));
        }
        if allow_playing_fallback && !self.now.path.is_empty() {
            let (id, note) = self.playing_seed()?;
            let from = if note.is_some() && !self.now.artist.is_empty() {
                SeedFrom { kind: SeedKind::Artist, name: self.now.artist.clone() }
            } else {
                let name = if self.now.title.is_empty() {
                    self.api.track_rows(&[id]).into_iter().flatten().next().map(|row| row.title).unwrap_or_default()
                } else {
                    self.now.title.clone()
                };
                SeedFrom { kind: SeedKind::Song, name }
            };
            return Ok((Some((id, from)), note));
        }
        if !allow_playing_fallback {
            if let Some(name) = missing_name {
                return Err(self.api.tf("{} has nothing to play", "{} has nothing to play", 1, &[&name]));
            }
        }
        Ok((None, None))
    }

    fn mix_from_song(&mut self, len: usize) -> Result<(), String> {
        let (seed, note) = self.mix_seed(true)?;
        let Some((seed, from)) = seed else {
            return Err(self.api.t("Put the cursor on a song, a record, an artist or a playlist, or play a song, to start a Song Swarm from it"));
        };
        self.mix_open(seed, len, note, Some(from));
        Ok(())
    }

    fn mix_from_highlighted(&mut self, len: usize) -> Result<(), String> {
        let (seed, note) = self.mix_seed(false)?;
        let Some((seed, from)) = seed else {
            return Err(self.api.t("Put the cursor on a song, a record, an artist or a playlist to start a Song Swarm from it"));
        };
        self.mix_open(seed, len, note, Some(from));
        Ok(())
    }

    /// Another list from the same song: another draw.
    pub(super) fn mix_again(&mut self) -> Result<(), String> {
        let at = self.tabs.current();
        let Some((seed, len, _)) = self.is_mix_page().then(|| parse_key(&at.key)).flatten() else {
            return Err(self.api.t("Open a Song Swarm first: R on a song"));
        };
        if self.mix_list().is_none() {
            return Err(self.api.t("The list is not there yet"));
        }
        let again = fresh_seed();
        self.mix.again.insert(again);
        self.go(route(Screen::Source, 0, &format!("{KEY}{seed}:{len}:{again}")));
        self.notice = self.api.t("Another list from the same song");
        Ok(())
    }

    fn mix_keep_one(&mut self) -> Result<(), String> {
        if self.is_mix_page() { self.mix_save() } else { self.swarm_keep() }
    }

    /// The name the open mix is saved under, and what is saved.
    pub(super) fn mix_save(&mut self) -> Result<(), String> {
        if !self.is_mix_page() {
            return Err(self.api.t("Open a Song Swarm first: R on a song"));
        }
        let Some((seed, list)) = self.mix_list() else { return Err(self.api.t("There is no Song Swarm to save")) };
        let ids: Vec<i64> = list.iter().map(|(_, _, id)| *id).collect();
        let title = self.api.track_rows(&[seed, ids[0]]).into_iter().flatten().next().map(|row| row.title).unwrap_or_default();
        let name = self.api.tf("Like {}", "Like {}", 1, &[&clean(&title)]);
        self.pick_playlist_for(ids, &name);
        Ok(())
    }

    /// Enter on a row of the mix: plays from that row, the list as the queue.
    pub(super) fn play_mix_from(&mut self, cursor: usize) {
        let page = self.page();
        let Rows::Mixed(items) = &page.rows else { return };
        let picks: Vec<_> = items.iter().enumerate().filter_map(|(at, i)| if let Item::Pick { row, .. } = i { Some((at, row.clone())) } else { None }).collect();
        let Some(start) = picks.iter().position(|(at, _)| *at == cursor) else { return };
        let rows: Vec<_> = picks.into_iter().map(|(_, row)| row).collect();
        self.start_song(&rows, start);
    }

    // --- reading the library ------------------------------------------------

    fn library_syncing(&mut self) -> bool {
        self.api.scan_status().running || self.servers_rows().iter().any(|s| s.syncing)
    }

    /// The library changed underneath: what was read is out of date. The pages that wait for a list go on waiting.
    fn mix_forget(&mut self) {
        let waiting = std::mem::take(&mut self.mix.waiting);
        self.mix_forget_for(false);
        if waiting.is_empty() {
            return;
        }
        self.mix.waiting = waiting;
        if let Err(why) = self.mix_prepare() {
            self.mix_failed(why);
        }
    }

    /// Drops the cached library unless a scan or server sync is running and the blacklist did not change.
    /// The lists that were drawn stay: only the next one is drawn from the library as it is then.
    pub(super) fn mix_forget_for(&mut self, sync_change: bool) {
        let summary = self.api.blacklist_summary_json();
        let syncing = sync_change && !matches!(self.mix.phase, Phase::Idle) && self.library_syncing();
        let Some(keep_waiting) = self.mix.forget_step(sync_change, summary, syncing, std::time::Instant::now()) else {
            return;
        };
        if !keep_waiting || (!self.mix.waiting.is_empty() && self.mix_start().is_err()) {
            self.mix.waiting.clear();
        }
    }

    /// Reads a mix page: at once when the library is in, else it waits and says so.
    pub(super) fn mix_page(&mut self, visit: u64, at: Route) {
        let Some(key) = parse_key(&at.key) else {
            return self.fill(visit, Rows::Failed(self.api.t("That is not a Song Swarm")));
        };
        if self.mix.stale && matches!(self.mix.phase, Phase::Ready(_)) && !self.library_syncing() {
            self.mix_forget();
        }
        let queue_wait = |waiting: &mut Vec<(u64, Route)>, visit: u64, at: Route| {
            if !waiting.iter().any(|(v, _)| *v == visit) {
                waiting.push((visit, at));
            }
        };
        if self.mix.made.has(&key) {
            // Shown at once, also while the library is read. What is blocked by genre or record only the library tells:
            // the page waits for it and is looked through again then.
            if matches!(self.mix.phase, Phase::Ready(_)) && self.api.blacklist_summary_json() != self.mix.block_seen {
                self.mix_forget_for(false);
            }
            self.mix_show(visit, key);
            if !matches!(self.mix.phase, Phase::Ready(_)) && self.mix_prepare().is_ok() {
                queue_wait(&mut self.mix.waiting, visit, at);
            }
            return;
        }
        match &self.mix.phase {
            Phase::Ready(_) => {
                if !self.mix_first(visit, key) {
                    queue_wait(&mut self.mix.waiting, visit, at);
                    let heading = self.mix_progress();
                    self.fill(visit, heading);
                }
            }
            Phase::Idle => {
                queue_wait(&mut self.mix.waiting, visit, at);
                if let Err(why) = self.mix_start() {
                    self.mix.waiting.clear();
                    return self.fill(visit, Rows::Failed(why));
                }
                let heading = self.mix_progress();
                self.fill(visit, heading);
            }
            Phase::Reading(_) | Phase::Rows { .. } | Phase::Building(_) => {
                queue_wait(&mut self.mix.waiting, visit, at);
                let heading = self.mix_progress();
                self.fill(visit, heading);
            }
        }
    }

    fn mix_start(&mut self) -> Result<(), String> {
        if self.worker.is_none() {
            self.worker = self.api.query_worker();
        }
        let (tell, told) = channel();
        let sent = self.worker.as_ref().is_some_and(|worker| {
            worker.submit_checked(move |reader| {
                let _ = tell.send(match reader {
                    Ok(reader) => Ok(read_bulk(reader)),
                    Err(why) => Err(why.to_string()),
                });
            })
        });
        if !sent {
            self.worker = None;
            let why = self.api.now_playing().error.clone();
            let why = if why.is_empty() { self.api.t("The library could not be read.") } else { why };
            return Err(why);
        }
        // A list saved from a Song Swarm would only say again what the Swarm said.
        let saved = self.api.tf("Like {}", "Like {}", 1, &[""]);
        let own = |l: &chilpa_api::Playlist| l.mixed && (2..=LIST_SONGS).contains(&l.track_count) && !l.name.starts_with(saved.trim());
        self.mix.lists_left = self.api.playlists().into_iter().filter(own).take(LISTS_READ).map(|l| (l.id, l.name)).collect();
        self.mix.playlists.clear();
        let summary = self.api.blacklist_summary_json();
        if !self.mix.block_seen.is_empty() && summary != self.mix.block_seen {
            self.mix.look_again = true;
            self.mix.block_at = Some(std::time::Instant::now());
        }
        self.mix.block_seen = summary;
        self.mix.unsure = self.library_syncing();
        self.mix.phase = Phase::Reading(told);
        Ok(())
    }

    /// The song the open list started from, and its songs.
    pub(super) fn mix_list(&mut self) -> Option<(i64, Vec<Listed>)> {
        if !self.is_mix_page() {
            return None;
        }
        let (seed, _, _) = parse_key(&self.tabs.current().key)?;
        let Rows::Mixed(items) = &self.page().rows else { return None };
        let list: Vec<_> = items.iter().enumerate().filter_map(|(at, i)| if let Item::Pick { row, .. } = i { Some((at, row.path.clone(), row.id)) } else { None }).collect();
        (!list.is_empty()).then_some((seed, list))
    }

    /// What a page says while the library is read: one line, no row to act on.
    fn mix_progress(&self) -> Rows {
        let text = match &self.mix.phase {
            Phase::Rows { bulk, at, .. } if !bulk.ids.is_empty() => {
                self.api.tf("Reading the library for the Song Swarm: {} %", "Reading the library for the Song Swarm: {} %", 1, &[&(at * 100 / bulk.ids.len()).min(100).to_string()])
            }
            Phase::Ready(_) => self.api.t("Asking who sounds alike…"),
            _ => self.api.t("Reading the library for the Song Swarm…"),
        };
        Rows::Mixed(vec![Item::Heading(text)])
    }

    /// Looks through the open list again for songs that are gone or blocked.
    fn mix_look_through(&mut self) {
        let at = self.tabs.current();
        if self.is_mix_route(&at) && parse_key(&at.key).is_some_and(|key| self.mix.made.has(&key)) {
            self.mix_page(self.tabs.visit(), at);
        }
    }

    /// Takes what the query thread brought and reads the songs a chunk at a
    /// time. True when the page changed.
    pub(super) fn mix_tick(&mut self) -> bool {
        let summary = self.api.blacklist_summary_json();
        if self.mix.block_seen.is_empty() {
            self.mix.block_seen = summary;
        } else if summary != self.mix.block_seen {
            if matches!(self.mix.phase, Phase::Idle) {
                self.mix.block_seen = summary;
                self.mix.block_at = Some(std::time::Instant::now());
                self.mix.look_again = true;
            } else {
                self.mix_forget_for(false);
            }
        }
        if self.mix.stale
            && matches!(self.mix.phase, Phase::Ready(_))
            && self.mix.sync_checked.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(1))
        {
            let now = std::time::Instant::now();
            self.mix.sync_checked = Some(now);
            if self.mix.look_due(now) || !self.library_syncing() {
                self.mix_forget();
                // Songs may be gone (the sync is through) or hidden now.
                self.mix.look_again = true;
            }
        }
        if std::mem::take(&mut self.mix.look_again) {
            // Chilpa says that the library changed only when its own lists do. A blocked guest that it does not know by
            // name changes none of them, but leaves a Song Swarm.
            self.mix_note_places();
            let active = self.tabs.visit();
            self.pages.retain(|visit, page| *visit == active || !matches!(&page.rows, Rows::Mixed(items) if items.iter().any(|i| matches!(i, Item::Pick { .. }))));
            self.mix_look_through();
            return true;
        }
        match std::mem::replace(&mut self.mix.phase, Phase::Idle) {
            Phase::Reading(told) => match told.try_recv() {
                Ok(Ok(bulk)) => {
                    self.mix.phase = Phase::Rows { bulk: Box::new(bulk), tracks: Vec::new(), at: 0, albums: HashMap::new() };
                    true
                }
                Ok(Err(why)) => self.mix_failed(why),
                Err(TryRecvError::Empty) => {
                    self.mix.phase = Phase::Reading(told);
                    false
                }
                Err(TryRecvError::Disconnected) => {
                    let why = self.api.t("The library could not be read.");
                    self.mix_failed(why)
                }
            },
            Phase::Rows { bulk, mut tracks, at, mut albums } => {
                let began = std::time::Instant::now();
                let mut end = at;
                while end < bulk.ids.len() && (end == at || began.elapsed() < BUDGET) {
                    let to = (end + CHUNK).min(bulk.ids.len());
                    self.mix_read(&bulk, &mut tracks, end..to, &mut albums);
                    end = to;
                }
                if end >= bulk.ids.len() && !self.mix.lists_left.is_empty() {
                    while let Some((id, name)) = self.mix.lists_left.pop() {
                        let songs = self.api.playlist_rows(id).into_iter().map(|row| row.id).collect();
                        self.mix.playlists.push(Playlist { name, songs });
                        if began.elapsed() >= BUDGET {
                            break;
                        }
                    }
                    self.mix.phase = Phase::Rows { bulk, tracks, at: end, albums };
                } else if end >= bulk.ids.len() {
                    let (tell, told) = channel();
                    std::thread::spawn(move || {
                        let _ = tell.send(Library::new(&tracks));
                    });
                    self.mix.phase = Phase::Building(told);
                } else {
                    self.mix.phase = Phase::Rows { bulk, tracks, at: end, albums };
                    let waiting = self.mix_not_drawn();
                    for visit in waiting {
                        let heading = self.mix_progress();
                        self.fill(visit, heading);
                    }
                }
                true
            }
            Phase::Building(told) => match told.try_recv() {
                Ok(library) => {
                    self.mix.phase = Phase::Ready(Box::new(library));
                    self.mix.ready_at = Some(std::time::Instant::now());
                    self.mix.unsure |= self.library_syncing();
                    self.mix.late.clear();
                    self.mix_waiting();
                    true
                }
                Err(TryRecvError::Empty) => {
                    self.mix.phase = Phase::Building(told);
                    false
                }
                Err(TryRecvError::Disconnected) => {
                    let why = self.api.t("The library could not be read.");
                    self.mix_failed(why)
                }
            },
            other => {
                self.mix.phase = other;
                matches!(self.mix.phase, Phase::Ready(_)) && self.mix_waiting()
            }
        }
    }

    /// Makes the lists that wait. True when a page changed.
    fn mix_waiting(&mut self) -> bool {
        let mut changed = false;
        for (visit, route) in std::mem::take(&mut self.mix.waiting) {
            let Some(key) = parse_key(&route.key) else { continue };
            let done = if self.mix.made.has(&key) {
                self.mix_show(visit, key);
                matches!(self.mix.phase, Phase::Ready(_))
            } else {
                self.mix_first(visit, key)
            };
            changed |= done;
            if !done {
                self.mix.waiting.push((visit, route));
            }
        }
        changed
    }

    /// The visits that wait for their first list. The others show theirs, and wait only for it to be looked through.
    fn mix_not_drawn(&self) -> Vec<u64> {
        self.mix.waiting.iter().filter(|(_, at)| parse_key(&at.key).is_none_or(|key| !self.mix.made.has(&key))).map(|(visit, _)| *visit).collect()
    }

    fn mix_failed(&mut self, why: String) -> bool {
        for visit in self.mix_not_drawn() {
            self.fill(visit, Rows::Failed(why.clone()));
        }
        self.mix.waiting.clear();
        self.notice = why;
        // Idle: it is tried again when the page is opened again.
        self.mix.phase = Phase::Idle;
        true
    }

    /// The songs `range` of the ids, as the mix reads them. What the facade
    /// has no cheap way to give stays empty: when a song was last played, the
    /// songs played in the same sessions and the label. The album artist is read
    /// per album, and so is the release year, which only orders songs of one genre.
    fn mix_read(&mut self, bulk: &Bulk, tracks: &mut Vec<chilpa_chiltuipa_mix::Track>, range: std::ops::Range<usize>, albums: &mut HashMap<i64, (Option<i32>, String)>) {
        let rows = self.api.track_rows(&bulk.ids[range]);
        let mut missing: Vec<i64> = Vec::new();
        for row in rows.iter().flatten() {
            if row.album_id > 0 && !albums.contains_key(&row.album_id) && !missing.contains(&row.album_id) {
                missing.push(row.album_id);
            }
        }
        if !missing.is_empty() {
            for album in self.api.albums_by_ids(&missing) {
                albums.insert(album.id, (album.year, album.artist));
            }
            for id in missing {
                albums.entry(id).or_default();
            }
        }
        self.marks_now();
        for row in rows.into_iter().flatten() {
            let genres = bulk.genres.get(&row.id).cloned().unwrap_or_default();
            let (year, album_artist) = albums.get(&row.album_id).cloned().unwrap_or_default();
            let track = self.mix_track(row, genres, year, album_artist);
            tracks.push(track);
        }
    }

    /// One song as the mix reads it. The caller has the marks read (`marks_now`).
    fn mix_track(&self, row: chilpa_api::TrackRow, genres: Vec<String>, year: Option<i32>, album_artist: String) -> chilpa_chiltuipa_mix::Track {
        let (liked, rating) = match &self.marks {
            Some(marks) => (marks.favorite("track", &row.id.to_string()), marks.stars("track", row.id).clamp(0, 5) as u8),
            None => (false, 0),
        };
        chilpa_chiltuipa_mix::Track {
            id: row.id,
            kind: chilpa_chiltuipa_mix::kind_of(&row.title, &genres, row.duration_ms),
            composers: row.composer.split(", ").filter(|c| !c.is_empty()).map(str::to_string).collect(),
            plays: row.plays.min(u32::MAX as usize) as u32,
            title: row.title,
            artist: row.artist,
            album_artist,
            album: row.album,
            genres,
            liked,
            rating,
            year: year.filter(|&y| y > 0),
            ..Default::default()
        }
    }

    // --- the page -------------------------------------------------------------

    /// Draws the list of a page and shows it. False while it is asked who sounds alike.
    fn mix_first(&mut self, visit: u64, key: Key) -> bool {
        if self.api.blacklist_summary_json() != self.mix.block_seen {
            self.mix_forget_for(false);
            if matches!(self.mix.phase, Phase::Idle) && self.mix_start().is_ok() {
                return false;
            }
        }
        if !matches!(self.mix.phase, Phase::Ready(_)) {
            self.fill(visit, Rows::Loading);
            return true;
        }
        let Some(context) = self.mix_context(key.0) else { return false };
        match self.mix_draw(key, &context) {
            Some(mix) => {
                let open: Vec<Key> = self.tabs.routes().iter().filter_map(|at| parse_key(&at.key)).collect();
                self.mix.made.add(key, mix, &open);
                self.mix_show(visit, key);
            }
            None => self.fill(visit, Rows::Failed(self.api.t("That song is not in the library any more"))),
        }
        true
    }

    /// Notes where the cursor is on each page that shows a list, before the pages are dropped.
    pub(super) fn mix_note_places(&mut self) {
        for kept in self.mix.made.all_mut() {
            if let Some(place) = self.pages.get(&kept.visit).and_then(place_of) {
                kept.place = Some(place);
            }
        }
    }

    /// Shows a list that was drawn: the same songs in the same order, without those that are gone or blocked, and the
    /// cursor on the song it was on.
    fn mix_show(&mut self, visit: u64, key: Key) {
        let Some(page) = self.pages.get(&visit) else { return };
        let here = place_of(page);
        let Some(kept) = self.mix.made.get_mut(&key) else { return };
        kept.visit = visit;
        kept.place = here.or(kept.place);
        let mix = kept.mix.clone();
        // Said when the page opens, not each time the library changes under it.
        let rows = self.mix_list_rows(key, &mix, here.is_none());
        self.fill(visit, rows);
        let Some(kept) = self.mix.made.get(&key) else { return };
        let Some((id, line)) = kept.place.and_then(|(was, line)| Some((kept.landing(was)?, line))) else { return };
        let Some(page) = self.pages.get_mut(&visit) else { return };
        let Rows::Mixed(items) = &page.rows else { return };
        if let Some(at) = items.iter().position(|i| matches!(i, Item::Pick { row, .. } if row.id == id)) {
            (page.cursor, page.top) = (at, at.saturating_sub(line));
        }
    }

    /// Which songs of a drawn list are not shown: gone from the library, or blocked. While the library is not in,
    /// it is what was found last (`was`), and what Chilpa says of the artists at once.
    fn mix_left_out(&mut self, songs: &[(i64, Option<chilpa_api::TrackRow>)], was: &HashSet<i64>) -> HashSet<i64> {
        let mut hidden = self.mix_late_hidden();
        if self.mix.unsure && matches!(&self.mix.phase, Phase::Ready(library) if !library.is_empty()) {
            hidden.extend(self.mix_unlisted(&songs.iter().map(|(id, _)| *id).collect::<Vec<_>>()));
        }
        let allow = ApiAllow::without(&mut self.api, hidden);
        let mut listed = HashMap::new();
        let mut out = HashSet::new();
        for (id, row) in songs {
            let stays = row.as_ref().is_some_and(|row| {
                // Everybody the draw asks for, guests too, and the credit as it is written.
                let owner = if chilpa_chiltuipa_mix::main_artist(&row.artist).is_empty() { allow.album_artist(row.album_id) } else { String::new() };
                let mut names = chilpa_chiltuipa_mix::credited(&row.artist, &owner);
                names.push(row.artist.clone());
                if !allow.may_be_chosen(*id, &names.iter().map(String::as_str).collect::<Vec<_>>()) {
                    return false;
                }
                match &self.mix.phase {
                    // An empty library is one that could not be read: it says nothing about a song.
                    Phase::Ready(library) if !library.is_empty() => {
                        // A song that is not in it is gone or hidden, or stands behind a copy that Chilpa prefers now.
                        if library.contains(*id) { library.lets_in(*id, &allow) } else { allow.still_listed(*id, &names, &mut listed) }
                    }
                    _ => !was.contains(id),
                }
            });
            if !stays {
                out.insert(*id);
            }
        }
        out
    }

    /// What the list needs besides the library: who sounds alike and the playlists. `None` while Chilpa is asked, and when
    /// the library is not in.
    fn mix_context(&mut self, seed: i64) -> Option<Context> {
        let artist = self.api.track_rows(&[seed]).into_iter().flatten().next().map(|row| chilpa_chiltuipa_mix::main_artist(&row.artist)).unwrap_or_default();
        // The library is taken out while Chilpa is asked, and put back at once.
        let Phase::Ready(library) = std::mem::replace(&mut self.mix.phase, Phase::Idle) else { return None };
        let alike = self.mix_alike(&artist, &|name| library.has_artist(name));
        self.mix.phase = Phase::Ready(library);
        Some(Context { alike: alike?, playlists: self.mix.playlists.clone(), ..Context::default() })
    }

    /// The rows of a drawn list: a heading, then the songs with their reasons. `say`: its name goes into the line of messages.
    fn mix_list_rows(&mut self, key: Key, mix: &chilpa_chiltuipa_mix::Mix, say: bool) -> Rows {
        let (seed, len, variation) = key;
        let ids: Vec<i64> = mix.picks.iter().map(|p| p.id).collect();
        let songs: Vec<_> = ids.iter().copied().zip(self.api.track_rows(&ids)).collect();
        let was = self.mix.made.get(&key).map(|kept| kept.out.clone()).unwrap_or_default();
        let out = self.mix_left_out(&songs, &was);
        let mut items = Vec::new();
        for (pick, (id, row)) in mix.picks.iter().zip(songs) {
            let Some(row) = row.filter(|_| !out.contains(&id)) else { continue };
            items.push(Item::Pick { row, why: self.mix_why(&pick.why) });
        }
        if let Some(kept) = self.mix.made.get_mut(&key) {
            kept.out = out;
        }
        let Some(Item::Pick { row, .. }) = items.first() else {
            return Rows::Failed(self.api.t("Nothing in the library fits this song"));
        };
        // Named after the song it started from, also when that one cannot play and is not in the list.
        let title = self.api.track_rows(&[seed]).into_iter().flatten().next().map_or_else(|| row.title.clone(), |row| row.title);
        // Why it was short when it was drawn; a song that left it later is no shortage.
        let drawn = mix.picks.len();
        let little = drawn < len;
        let announce = say && !self.mix.again.remove(&variation);
        let widened = mix.widened.map(|w| match w {
            Widened::Genre => self.api.t("widened to the same genre"),
            Widened::NearGenre => self.api.t("widened to neighbouring genres"),
            Widened::Together => self.api.t("widened to your playlists and plays"),
            Widened::Artist => self.api.t("widened to more by the same artist"),
        });
        // The library has more: some of it does not fit, some fits and is over the limits for artists and albums.
        let unfit = little && mix.shortage.unfit > 0;
        let shortage = little.then(|| {
            if unfit && mix.shortage.untagged {
                self.api.t("the song has no genre tag, and a tag would bring in more")
            } else if mix.shortage.held > 0 {
                self.api.t("the limit for each artist and album left out more songs that fit")
            } else if unfit {
                self.api.t("the library has no more fitting music")
            } else if mix.shortage.blocked > 0 && mix.shortage.recordings + mix.shortage.blocked >= len.saturating_sub(1) {
                self.api.t("blocked artists left out the rest")
            } else if mix.shortage.copies > 0 {
                self.api.tf("the library has only {} distinct song", "the library has only {} distinct songs", drawn as i64, &[&drawn.to_string()])
            } else if mix.shortage.other > 0 {
                self.api.t("the library has no more fitting music")
            } else {
                self.api.tf("the library has only {} song", "the library has only {} songs", drawn as i64, &[&drawn.to_string()])
            }
        });
        let mut heading = format!("{NAME} · {} · {}", self.api.tf("Songs that fit {}", "Songs that fit {}", 1, &[&title]), self.api.tf("{} song", "{} songs", items.len() as i64, &[&items.len().to_string()]));
        if let Some(ref w) = widened {
            heading = format!("{heading} · {w}");
        }
        if let Some(ref why) = shortage {
            heading = format!("{heading} · {why}");
        }
        // The name of the page and what it holds, in the line of messages, which is what a screen reader says.
        if announce {
            let label = self.mix.origins.get(&variation).map(|s| s.label(&self.api)).unwrap_or_else(|| NAME.to_string());
            self.notice = if let Some(why) = shortage {
                let base = format!("{label} · {}", self.api.tf("{} song fits; {}", "{} songs fit; {}", items.len() as i64, &[&items.len().to_string(), &why]));
                if unfit && self.similar_could_help() {
                    format!("{base}. {}", self.api.t(":swarm similar on asks who sounds alike"))
                } else {
                    base
                }
            } else if let Some(w) = widened {
                let base = format!("{label} · {} · {w}", self.api.tf("{} song that fits {}", "{} songs that fit {}", items.len() as i64, &[&items.len().to_string(), &title]));
                if self.similar_could_help() {
                    format!("{base}. {}", self.api.t(":swarm similar on asks who sounds alike"))
                } else {
                    base
                }
            } else {
                format!("{label} · {}", self.api.tf("{} song that fits {}", "{} songs that fit {}", items.len() as i64, &[&items.len().to_string(), &title]))
            };
        }
        items.insert(0, Item::Heading(heading));
        Rows::Mixed(items)
    }

    /// One list of songs from this song, drawn with the number of the draw as the seed of the dice and with what the last
    /// swarms had stepping back: the same key drawn again gives another list. `None` when Chilpa does not list the song.
    fn mix_draw(&mut self, (seed, len, variation): Key, context: &Context) -> Option<chilpa_chiltuipa_mix::Mix> {
        let mut hidden = self.mix_late_hidden();
        let Phase::Ready(library) = &self.mix.phase else { return None };
        if self.mix.unsure && library.contains(seed) {
            hidden.extend(self.mix_unlisted(&[seed]));
        }
        if hidden.contains(&seed) {
            return None;
        }
        let Phase::Ready(library) = &self.mix.phase else { return None };
        let today = now();
        let options = Options { len, draw: Some(variation), recent: self.mix.recents.recent(today, seed), widen: true, ..Options::default() };
        let stand = if library.contains(seed) { None } else { self.mix_stand_in(seed)? };
        let start = stand.unwrap_or(seed);
        let mut tries = DRAWS;
        let mut found = loop {
            let Phase::Ready(library) = &self.mix.phase else { return None };
            let allow = ApiAllow::without(&mut self.api, hidden.clone());
            let mut mix = library.mix_allowed(start, context, &options, &allow).ok()?;
            if !self.mix.unsure {
                break mix;
            }
            // What Chilpa hid since the library was read makes room for other songs.
            let picks: Vec<i64> = mix.picks.iter().map(|p| p.id).filter(|&id| id != start).collect();
            let gone = self.mix_unlisted(&picks);
            tries -= 1;
            if gone.is_empty() || tries == 0 {
                mix.picks.retain(|p| !gone.contains(&p.id));
                break mix;
            }
            hidden.extend(gone);
        };
        found.picks.iter_mut().filter(|p| p.id == start).for_each(|p| p.id = seed);
        eprintln!("{}", mix_log_line(&found, len));
        let ids: Vec<i64> = found.picks.iter().map(|p| p.id).collect();
        self.mix.recents.add(today, seed, &ids);
        Some(found)
    }

    /// For a song that was not read into the library of the mix: the song that stands in for it, or `Some(None)` when it
    /// was put in just now. `None` when Chilpa does not list it either: it is gone, or the blacklist hides it.
    ///
    /// A copy that Chilpa keeps behind the preferred one is never read in: the copy of the same recording that is stands
    /// in for scoring, and the list starts with the copy the listener chose. Any other song came after the library was
    /// read, as while a server is synced, when it is not read again until the end. Its record says the genre, the one
    /// most of its songs carry.
    fn mix_stand_in(&mut self, seed: i64) -> Option<Option<i64>> {
        let row = self.api.track_rows(&[seed]).into_iter().flatten().next()?;
        let record = if row.album_id > 0 { self.api.album_detail(row.album_id) } else { None };
        let (album, genre) = record.map(|d| (Some(d.album), d.genre)).unwrap_or_default();
        let (year, album_artist) = album.map(|a| (a.year, a.artist)).unwrap_or_default();
        let Phase::Ready(library) = &self.mix.phase else { return None };
        if let Some(stand) = library.same_song(&row.title, &row.artist, &album_artist) {
            return Some(Some(stand));
        }
        // Chilpa keeps the row of a song that is gone, and the page of a record shows also what the blacklist hides.
        if !ApiAllow::new(&mut self.api).lists(&row, &mut HashMap::new()) {
            return None;
        }
        self.marks_now();
        let genres = if genre.trim().is_empty() { Vec::new() } else { vec![genre.chars().take(GENRE_CHARS).collect()] };
        let track = self.mix_track(row, genres, year, album_artist);
        let Phase::Ready(library) = &mut self.mix.phase else { return None };
        library.add(&track);
        self.mix.late.insert(seed);
        Some(None)
    }

    /// The songs put in after the library was read that Chilpa does not list any more: they are in no list.
    fn mix_late_hidden(&mut self) -> HashSet<i64> {
        if self.mix.late.is_empty() {
            return HashSet::new();
        }
        let late: Vec<i64> = self.mix.late.iter().copied().collect();
        self.mix_unlisted(&late)
    }

    /// Those of the songs that Chilpa does not list now: they are gone, or the blacklist hides them.
    fn mix_unlisted(&mut self, ids: &[i64]) -> HashSet<i64> {
        let rows = self.api.track_rows(ids);
        // Their records in one question; only what is not listed there, as a copy behind a preferred one, is asked for by name.
        let albums: HashSet<i64> = rows.iter().flatten().map(|row| row.album_id).filter(|&id| id > 0).collect();
        let mut seen: HashSet<i64> = HashSet::new();
        if !albums.is_empty() {
            if let Some(reader) = self.api.reader() {
                seen.extend(reader.snapshot(&Filter { albums: albums.into_iter().collect(), ..Filter::default() }, TrackOrder::Title).ids);
            }
        }
        let allow = ApiAllow::new(&mut self.api);
        let mut listed = HashMap::new();
        ids.iter().copied().zip(rows).filter(|(id, row)| !seen.contains(id) && !row.as_ref().is_some_and(|row| allow.lists(row, &mut listed))).map(|(id, _)| id).collect()
    }

    /// The reasons in the listener's language, from the data and not from the English sentence.
    fn mix_why(&self, why: &[Why]) -> String {
        let one = |why: &Why| match why {
            Why::Seed => self.api.t("The song you started from"),
            Why::SameArtist => self.api.t("Same artist"),
            Why::SimilarArtist { to, source } => self.api.tf("Similar to {} ({})", "Similar to {} ({})", 1, &[to, source]),
            Why::NearArtist { via, to, source } => self.api.tf("Similar to {}, who is similar to {} ({})", "Similar to {}, who is similar to {} ({})", 1, &[via, to, source]),
            Why::Playlist(name) => self.api.tf("Both artists are on your playlist {}", "Both artists are on your playlist {}", 1, &[name]),
            Why::SoundsLike => self.api.t("Sounds like it"),
            Why::AlikeGenre(genre) => self.api.tf("Similar artists play {} too", "Similar artists play {} too", 1, &[genre]),
            Why::SharedAlbum(album) => self.api.tf("Artists share an album ({})", "Artists share an album ({})", 1, &[album]),
            Why::SameComposer(name) => self.api.tf("Same composer ({})", "Same composer ({})", 1, &[name]),
            Why::SameGenre(genre) => self.api.tf("Same genre ({})", "Same genre ({})", 1, &[genre]),
            Why::NearGenre(genre) => self.api.tf("Related genre ({})", "Related genre ({})", 1, &[genre]),
            Why::ArtistGenre(genre) => self.api.tf("Artist plays {}", "Artist plays {}", 1, &[genre]),
            Why::PlayedTogether(1) => self.api.t("Played together once"),
            Why::PlayedTogether(n) => self.api.tf("Played together {} times", "Played together {} times", 1, &[&n.to_string()]),
            Why::SameLabel(label) => self.api.tf("Same label ({})", "Same label ({})", 1, &[label]),
            Why::SameDecade(decade) => self.api.tf("From the {}s", "From the {}s", 1, &[&decade.to_string()]),
            Why::Liked => self.api.t("You liked it"),
            Why::NeverPlayed => self.api.t("Never played"),
            Why::Rated(stars) => self.api.tf("You rated it {} of 5", "You rated it {} of 5", 1, &[&stars.to_string()]),
        };
        why.iter().map(one).collect::<Vec<_>>().join(" · ")
    }

    /// Whether a tab shows a Song Swarm.
    pub(crate) fn is_mix_route(&self, at: &Route) -> bool {
        at.screen == Screen::Source && parse_key(&at.key).is_some()
    }

    /// Starts reading the library for a Song Swarm that will be wanted soon. `Err` is why it cannot.
    pub(super) fn mix_prepare(&mut self) -> Result<(), String> {
        if matches!(self.mix.phase, Phase::Idle) {
            self.mix_start()?;
        }
        Ok(())
    }

    /// The next list of an endless Song Swarm, without a page: paths and ids of the songs that fit `seed`, the seed first
    /// in the first list. `Ok(None)` is "not yet" (the library is read, or Chilpa is asked who sounds alike); `Err` is a song
    /// that is not in the library.
    pub(super) fn swarm_songs(&mut self, seed: i64, len: usize, variation: u64) -> Result<Option<Vec<(String, i64)>>, String> {
        if !matches!(self.mix.phase, Phase::Idle) && self.api.blacklist_summary_json() != self.mix.block_seen {
            self.mix_forget_for(false);
        }
        self.mix_prepare()?;
        if !matches!(self.mix.phase, Phase::Ready(_)) {
            return Ok(None);
        }
        let Some(context) = self.mix_context(seed) else { return Ok(None) };
        let Some(mix) = self.mix_draw((seed, len, variation), &context) else { return Err(self.api.t("That song is not in the library any more")) };
        let ids: Vec<i64> = mix.picks.iter().map(|p| p.id).collect();
        let rows: Vec<chilpa_api::TrackRow> = self.api.track_rows(&ids).into_iter().flatten().filter(|row| row.available).collect();
        self.ban_note(rows.iter().map(|row| (row.path.clone(), (row.artist.clone(), row.title.clone()))));
        Ok(Some(rows.into_iter().map(|row| (row.path, row.id)).collect()))
    }

    /// Whether the library is being read for a mix.
    pub fn mix_busy(&self) -> bool {
        matches!(self.mix.phase, Phase::Reading(_) | Phase::Rows { .. } | Phase::Building(_))
    }
}

/// The ids of every song, with the genres of each, read on the query thread: one query for each genre
/// the library has.
fn read_bulk(reader: &chilpa_api::Reader) -> Bulk {
    let all = Filter::default();
    let ids = reader.snapshot(&all, TrackOrder::Title).ids;
    let facets = reader.facets(&all);
    let mut genres: HashMap<i64, Vec<String>> = HashMap::new();
    for genre in facets.genres.iter().filter(|g| !g.key.trim().is_empty()).take(MOST_GENRES) {
        let found = reader.snapshot(&Filter { genres: vec![genre.key.clone()], ..Filter::default() }, TrackOrder::Title).ids;
        let name: String = genre.key.chars().take(GENRE_CHARS).collect();
        for id in found {
            genres.entry(id).or_default().push(name.clone());
        }
    }
    Bulk { ids, genres }
}

fn blacklist_enabled(api: &mut chilpa_api::Chilpa) -> bool {
    serde_json::from_str::<serde_json::Value>(&api.blacklist_summary_json())
        .ok()
        .and_then(|v| v.get("enabled").and_then(serde_json::Value::as_bool))
        .unwrap_or(true)
}

struct ApiAllow<'a> {
    enabled: bool,
    /// Songs that are let into no list, whoever plays them.
    hidden: HashSet<i64>,
    api: std::cell::RefCell<&'a mut chilpa_api::Chilpa>,
}

impl<'a> ApiAllow<'a> {
    fn new(api: &'a mut chilpa_api::Chilpa) -> Self {
        Self::without(api, HashSet::new())
    }

    fn without(api: &'a mut chilpa_api::Chilpa, hidden: HashSet<i64>) -> Self {
        let enabled = blacklist_enabled(api);
        Self { enabled, hidden, api: std::cell::RefCell::new(api) }
    }

    /// Whether Chilpa lists this song, as `still_listed` says it. A song that names nobody is looked for among those of
    /// its record, or among those without one. The record is asked for as a choice of the filter (`albums`): opened by
    /// itself (`album`) it hides nothing.
    fn lists(&self, row: &chilpa_api::TrackRow, listed: &mut HashMap<String, HashSet<i64>>) -> bool {
        let owner = if chilpa_chiltuipa_mix::main_artist(&row.artist).is_empty() { self.album_artist(row.album_id) } else { String::new() };
        let mut names = chilpa_chiltuipa_mix::credited(&row.artist, &owner);
        names.push(row.artist.clone());
        if self.still_listed(row.id, &names, listed) {
            return true;
        }
        let filter = if row.album_id > 0 { Filter { albums: vec![row.album_id], ..Filter::default() } } else { Filter { albumless: true, ..Filter::default() } };
        self.api.borrow().reader().is_some_and(|reader| reader.snapshot(&filter, TrackOrder::Title).ids.contains(&row.id))
    }

    /// Whether Chilpa still lists the song under one of these `names`. What the blacklist hides is not listed, whatever
    /// the reason (a genre, a composer, the record or its artist), and neither is a song that is gone; a copy that
    /// stands behind a preferred one is, because the songs of an artist are listed with all their copies.
    /// `listed` keeps what was read, by name.
    fn still_listed(&self, id: i64, names: &[String], listed: &mut HashMap<String, HashSet<i64>>) -> bool {
        names.iter().filter(|name| !name.trim().is_empty()).any(|name| {
            let ids = listed.entry(name.clone()).or_insert_with(|| {
                self.api.borrow_mut().artist_tracks(name.trim(), TrackOrder::Title, i32::MAX as usize).into_iter().map(|row| row.id).collect()
            });
            ids.contains(&id)
        })
    }

    fn album_artist(&self, id: i64) -> String {
        self.api.borrow_mut().albums_by_ids(&[id]).into_iter().next().map(|a| a.artist).unwrap_or_default()
    }
}

impl Allow for ApiAllow<'_> {
    fn may_be_chosen(&self, id: i64, artists: &[&str]) -> bool {
        if self.hidden.contains(&id) {
            return false;
        }
        if !self.enabled {
            return true;
        }
        let mut api = self.api.borrow_mut();
        !artists.iter().any(|a| api.blacklist_artist_blocked(a))
    }
}

fn mix_log_line(mix: &chilpa_chiltuipa_mix::Mix, asked: usize) -> String {
    let widened = match mix.widened {
        None => "strict",
        Some(Widened::Genre) => "genre",
        Some(Widened::NearGenre) => "near-genre",
        Some(Widened::Together) => "together",
        Some(Widened::Artist) => "artist",
    };
    format!(
        "chiltuipa: song-swarm: {}/{} songs (considered {}, widened: {}, shortage: recordings={}, copies={}, blocked={}, other={}, held={}, unfit={}{})",
        mix.picks.len(),
        asked,
        mix.considered,
        widened,
        mix.shortage.recordings,
        mix.shortage.copies,
        mix.shortage.blocked,
        mix.shortage.other,
        mix.shortage.held,
        mix.shortage.unfit,
        if mix.shortage.untagged { ", no genre" } else { "" },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chilpa_chiltuipa_mix::{Mix, Shortage};

    #[test]
    fn keys_round_trip_and_junk_is_none() {
        assert_eq!(parse_key("mix:12:25:3"), Some((12, 25, 3)));
        assert_eq!(parse_key("mix:12:25"), None);
        assert_eq!(parse_key("mix:x:25:0"), None);
        assert_eq!(parse_key("other"), None);
    }

    #[test]
    fn mix_log_line_has_counts_and_rules_only() {
        let m = Mix {
            picks: Vec::new(),
            considered: 1200,
            widened: Some(Widened::Together),
            shortage: Shortage { recordings: 5, copies: 3, blocked: 2, other: 1, held: 6, unfit: 4, untagged: true },
        };
        let line = mix_log_line(&m, 25);
        assert_eq!(
            line,
            "chiltuipa: song-swarm: 0/25 songs (considered 1200, widened: together, shortage: recordings=5, copies=3, blocked=2, other=1, held=6, unfit=4, no genre)"
        );
    }

    #[test]
    fn sync_progress_does_not_consume_pending_blacklist_reload() {
        let t0 = std::time::Instant::now();
        let mut mix = MixState {
            phase: Phase::Ready(Box::new(Library::new(&[]))),
            block_seen: "v1".into(),
            ..Default::default()
        };
        // 1. Blacklist changes during a running sync: reloads immediately and enters settle window.
        assert_eq!(mix.forget_step(false, "v2".into(), true, t0), Some(true));
        mix.phase = Phase::Ready(Box::new(Library::new(&[])));
        // 2. A sync progress step arrives 10ms later before Chilpa's background write lands: still resets.
        assert_eq!(mix.forget_step(true, "v2".into(), true, t0 + std::time::Duration::from_millis(10)), Some(true));
        mix.phase = Phase::Ready(Box::new(Library::new(&[])));
        // 3. Chilpa's blacklist write lands 40ms later: must STILL reset and not defer as stale!
        assert_eq!(mix.forget_step(true, "v2".into(), true, t0 + std::time::Duration::from_millis(40)), Some(true));
        mix.phase = Phase::Ready(Box::new(Library::new(&[])));
        // 4. After the settle window expires, a later sync progress step defers as stale.
        assert_eq!(mix.forget_step(true, "v2".into(), true, t0 + std::time::Duration::from_secs(10)), None);
        assert!(mix.stale);
    }

    /// The write of Chilpa that lands late, during a sync, is met by a new read; without a change of the list, or before
    /// something changed, there is none.
    #[test]
    fn a_blacklist_written_late_during_a_sync_is_read_ever_more_rarely() {
        let t0 = std::time::Instant::now();
        let at = |s: u64| t0 + std::time::Duration::from_secs(s);
        let ready = || Phase::Ready(Box::new(Library::new(&[])));
        let mut mix = MixState { phase: ready(), block_seen: "v1".into(), ready_at: Some(t0), stale: true, ..Default::default() };
        assert!(!mix.look_due(at(600)), "the list did not change");
        assert_eq!(mix.forget_step(false, "v2".into(), true, t0), Some(true));
        (mix.phase, mix.ready_at) = (ready(), Some(at(1)));
        assert!(!mix.look_due(at(8)), "the library did not change since");
        assert_eq!(mix.forget_step(true, "v2".into(), true, at(8)), None, "after the first seconds a change waits");
        assert!(mix.look_due(at(8)));
        mix.phase = Phase::Idle;
        assert!(!mix.look_due(at(8)), "nothing is kept that could be out of date");
        // A sync that brings songs all the time, for an hour.
        let mut reads = 0;
        for s in 8..3600 {
            if matches!(mix.phase, Phase::Idle) {
                (mix.phase, mix.ready_at) = (ready(), Some(at(s)));
            }
            assert!(mix.forget_step(true, "v2".into(), true, at(s)).is_none());
            if mix.look_due(at(s)) {
                assert_eq!(mix.forget_step(false, "v2".into(), true, at(s)), Some(false));
                reads += 1;
            }
        }
        assert!((10..40).contains(&reads), "{reads} reads in an hour");
    }

    #[test]
    fn record_origin_evicts_oldest_only() {
        let mut mix = MixState::default();
        for i in 0..=MADE as u64 {
            mix.record_origin(i, SeedFrom { kind: SeedKind::Song, name: format!("song-{i}") });
        }
        assert_eq!(mix.origins.len(), MADE);
        assert!(!mix.origins.contains_key(&0), "oldest origin should be evicted");
        for i in 1..=MADE as u64 {
            assert_eq!(mix.origins.get(&i).map(|s| s.name.as_str()), Some(format!("song-{i}").as_str()));
        }
    }
}
