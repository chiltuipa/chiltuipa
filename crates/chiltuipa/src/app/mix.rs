//! Song Swarm: a list of songs that fit one song.
//!
//! The score, the rules and the reasons are in `chilpa-chiltuipa-mix`; this file asks the library for the songs that can
//! fit (`mix_read.rs`), asks `mix_alike` who sounds alike, keeps what was seen for "again", and turns the answer into a
//! page and a playlist.
//!
//! Invariants: the library is read only through `chilpa-api`, never the database file; each list reads what it needs
//! when it is asked for, and nothing of the library is kept after it, so a song can be in a list as soon as Chilpa has it;
//! what takes long (which songs, their genres) runs on the query thread, and their rows are read on the
//! tick a few hundred at a time, so the window never waits; a page is
//! drawn once for its route key (`mix:SEED:LENGTH:VARIATION`) and kept as drawn
//! (`mix_kept.rs`), whatever a sync or a scan brings; reasons are worded from the `Why` data through the
//! catalogs, never from the English `reason` string; tag text
//! goes through the one filter of the window like all text, and the name of a saved list through `clean`; nothing is stored.

use crate::reader::clean;
use super::mix_alike::{Answer, KEPT};
use super::mix_kept::{place_of, Key, Lists};
use super::mix_read::{self, Ask, Found};
use super::mix_recent::{fresh_seed, now, Recents};
use super::{route, App, Item, Rows};
use chilpa_api::navigation::{Route, Screen};
use chilpa_api::{Filter, TrackOrder};
use chilpa_chiltuipa_mix::{Allow, Census, Context, Library, Options, Playlist, Why, Widened};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// A song of the open list: its place on the page, its path and its id.
type Listed = (usize, String, i64);

/// How long after a blacklist change the open list is looked through again, and how soon at first. See `MixState::look_due`.
const BLOCK_SETTLE: std::time::Duration = std::time::Duration::from_secs(600);
const BLOCK_LOOK: std::time::Duration = std::time::Duration::from_millis(250);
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
const DEFAULT_LEN: usize = 25;
const MOST: usize = 100;
/// So many playlists are read, and only such as have a hand's work in them.
const LISTS_READ: usize = 100;
const LIST_SONGS: usize = 300;

/// What the Mood plugin of Chilpa writes under the playlists it makes. The one named after a song holds what sounds most
/// like that song; the others go by mood alone, which ties no two songs.
const MOOD: &str = "Generated from local audio by the Mood plugin.";
/// So many of the artists named as alike are looked for in the library: of the song's artist, and of each of the others.
const ALIKE_FIRST: usize = 100;
const ALIKE_OTHERS: usize = 30;
/// So many names on playlists are looked for, and so many artists are looked up to know whom to ask about.
const LISTED: usize = 300;
const LOOKED_UP: usize = 60;

/// What a list is made for.
enum Want {
    /// A page, by its visit.
    Page(u64, Key),
    /// The next songs of an endless Song Swarm.
    Endless(Asked),
}

/// A list of an endless Song Swarm, without the songs it `played` already (as paths).
#[derive(Clone)]
struct Asked {
    key: Key,
    played: Vec<String>,
}

/// One list on its way.
struct Job {
    want: Want,
    /// The artist whom others are said to be like.
    artist: String,
    ask: Ask,
    context: Context,
    /// The playlists still to be read, with their names; `true` for one that Mood made.
    lists: Vec<(i64, String, bool)>,
    /// Which artists the library has, of those that were looked up.
    has: HashMap<String, bool>,
    step: Step,
    tracks: Vec<chilpa_chiltuipa_mix::Track>,
    /// The year and the artist of each album met.
    albums: HashMap<i64, (Option<i32>, String)>,
    census: Option<Census>,
    /// The ids of the songs that were played already.
    played: Vec<i64>,
    /// The other songs of the artists that were found are read too.
    whole: bool,
}

enum Step {
    /// The playlists, and who sounds alike.
    Asking,
    /// Which of these artists the library has.
    Looking(Receiver<Option<HashSet<String>>>, Vec<String>),
    Reading(Receiver<Option<Found>>),
    /// The rows of the songs found, a chunk a tick.
    Rows(Box<Found>, usize),
    /// The index of the songs is built on a thread of its own.
    Building(Receiver<Library>),
}

/// What the last list of an endless Song Swarm was drawn from, while a window that leaves draws several at once.
struct Held {
    library: Library,
    context: Context,
    played: Vec<i64>,
}

/// The songs of an endless list, as paths and ids, or why there is none.
type Songs = Result<Vec<(String, i64)>, String>;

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
#[derive(Default)]
pub(super) struct MixState {
    /// The list that is made just now. One at a time.
    job: Option<Job>,
    /// The pages that wait for their list.
    waiting: Vec<(u64, Key)>,
    /// The list that an endless Song Swarm waits for, and the one that is ready for it.
    asked: Option<Asked>,
    given: Option<(Key, Songs)>,
    /// A window that leaves keeps what a list was drawn from, for the next one.
    hold: bool,
    held: Option<(i64, Held)>,
    /// The lists made: a page that is read or opened again shows the same list.
    made: Lists,
    /// What the last swarms had (kept in a file for some days), for the draw to step back from.
    recents: Recents,
    /// What is said of a draw in place of the name of its page, when its list is there: that it is another list, or that
    /// it starts from another song than the one asked for. The list comes later than the key, so a line said with the key
    /// would be written over.
    lines: HashMap<u64, String>,
    /// What each draw was started from (playlist, album, artist, or song), keyed by variation.
    origins: HashMap<u64, SeedFrom>,
    /// Insertion order of `origins` so the oldest entry is evicted when full.
    origin_order: std::collections::VecDeque<u64>,
    /// Chilpa's blacklist as it was seen last.
    block_seen: String,
    /// When the blacklist was last seen to change. Chilpa writes down what it hides later, at no known time.
    block_at: Option<std::time::Instant>,
    /// When the open list was looked through last because of that.
    looked_at: Option<std::time::Instant>,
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

    /// Whether the open list is looked through again because of the blacklist. Chilpa tries for a minute and more to write
    /// down what the list hides while the library is busy, and does not say when it did. So it is looked at when the last
    /// look is a quarter as old as the change of the list: soon at first, then ever more rarely.
    fn look_due(&self, now: std::time::Instant) -> bool {
        let (Some(block), Some(looked)) = (self.block_at, self.looked_at) else { return false };
        let (age, since) = (now.saturating_duration_since(block), now.saturating_duration_since(looked));
        age < BLOCK_SETTLE && since >= BLOCK_LOOK && since * 4 >= age
    }

    /// Whether the page of this visit waits for its list.
    fn waits(&self, visit: u64) -> bool {
        self.waiting.iter().any(|(v, _)| *v == visit) || matches!(&self.job, Some(Job { want: Want::Page(v, _), .. }) if *v == visit)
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
        if let Some(note) = note {
            self.mix.lines.insert(variation, note);
        }
        self.go(route(Screen::Source, 0, &format!("{KEY}{seed}:{len}:{variation}")));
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
        let line = self.api.t("Another list from the same song");
        self.mix.lines.insert(again, line);
        self.go(route(Screen::Source, 0, &format!("{KEY}{seed}:{len}:{again}")));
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

    /// Reads a mix page: a list that was drawn is shown at once, another one is made.
    pub(super) fn mix_page(&mut self, visit: u64, at: Route) {
        let Some(key) = parse_key(&at.key) else {
            return self.fill(visit, Rows::Failed(self.api.t("That is not a Song Swarm")));
        };
        if self.mix.made.has(&key) {
            return self.mix_show(visit, key);
        }
        if !self.mix.waits(visit) {
            self.mix.waiting.push((visit, key));
        }
        self.mix_say(visit, format!("{NAME}…"));
        self.mix_next();
    }

    /// What a page says while its list is made: one line, no row to act on.
    fn mix_say(&mut self, visit: u64, text: String) {
        self.fill(visit, Rows::Mixed(vec![Item::Heading(text)]));
    }

    /// Begins the next list that is wanted, when none is being made. A page comes first: somebody looks at it.
    fn mix_next(&mut self) {
        if self.mix.job.is_some() {
            return;
        }
        let want = if self.mix.waiting.is_empty() {
            let Some(asked) = self.mix.asked.take() else { return };
            Want::Endless(asked)
        } else {
            let (visit, key) = self.mix.waiting.remove(0);
            Want::Page(visit, key)
        };
        self.mix.job = Some(self.mix_job(want));
    }

    /// What is known of the song before the library is asked for others.
    fn mix_job(&mut self, want: Want) -> Job {
        let ((seed, _, roll), played) = match &want {
            Want::Page(_, key) => (*key, Vec::new()),
            Want::Endless(asked) => (asked.key, asked.played.clone()),
        };
        let mut ask = Ask { seed, played, roll, ..Ask::default() };
        let mut artist = String::new();
        if let Some(row) = self.api.track_rows(&[seed]).into_iter().flatten().next() {
            let owner = self.api.albums_by_ids(&[row.album_id]).into_iter().next().map(|album| album.artist).unwrap_or_default();
            artist = chilpa_chiltuipa_mix::main_artist(&row.artist);
            ask.artists = chilpa_chiltuipa_mix::credited(&row.artist, &owner);
            ask.artists.extend(chilpa_chiltuipa_mix::album_artist(&owner));
            if !ask.artists.is_empty() {
                // As it is written, for a credit that nobody took apart.
                ask.artists.push(row.artist);
            }
            ask.composers = composers(&row.composer);
        }
        // A list saved from a Song Swarm would only say again what the Swarm said.
        let saved = self.api.tf("Like {}", "Like {}", 1, &[""]);
        let mut lists = Vec::new();
        for list in self.api.playlists() {
            if list.description == MOOD {
                if list.name.starts_with("Like ") && list.track_count <= LIST_SONGS {
                    lists.push((list.id, list.name, true));
                }
            } else if lists.len() < LISTS_READ && list.mixed && (2..=LIST_SONGS).contains(&list.track_count) && !list.name.starts_with(saved.trim()) {
                lists.push((list.id, list.name, false));
            }
        }
        Job { want, artist, ask, context: Context::default(), lists, has: HashMap::new(), step: Step::Asking, tracks: Vec::new(), albums: HashMap::new(), census: None, played: Vec::new(), whole: false }
    }

    /// Reads one playlist: of the listener's own those that have the artist on them, of Mood's the one that starts with the song.
    fn mix_list_in(&mut self, job: &mut Job, (id, name, mood): (i64, String, bool)) {
        let rows = self.api.playlist_rows(id);
        let songs: Vec<i64> = rows.iter().map(|row| row.id).collect();
        if mood {
            if songs.first() == Some(&job.ask.seed) {
                job.ask.songs.extend(&songs[1..]);
                job.context.sounds_like = songs[1..].to_vec();
            }
            return;
        }
        let artist = job.artist.to_lowercase();
        // Generous: which spelling is which artist is decided with the songs.
        let is_it = |name: &String| chilpa_chiltuipa_mix::same_name(name, &job.artist) || name.to_lowercase().contains(&artist) || artist.contains(&name.to_lowercase());
        let on: Vec<String> = rows.iter().flat_map(|row| chilpa_chiltuipa_mix::credited(&row.artist, "")).collect();
        if artist.is_empty() || !on.iter().any(is_it) {
            return;
        }
        for name in on {
            if job.ask.listed.len() < LISTED && !job.ask.listed.contains(&name) {
                job.ask.listed.push(name);
            }
        }
        job.ask.songs.extend(&songs);
        job.context.playlists.push(Playlist { name, songs });
    }

    /// Asks the query thread. `Err` is why it cannot be asked.
    fn mix_submit<T: Send + 'static>(&mut self, question: impl FnOnce(&chilpa_api::Reader) -> Option<T> + Send + 'static) -> Result<Receiver<Option<T>>, String> {
        if self.worker.is_none() {
            self.worker = self.api.query_worker();
        }
        let (tell, told) = channel();
        let sent = self.worker.as_ref().is_some_and(|worker| {
            worker.submit_checked(move |reader| {
                let _ = tell.send(reader.ok().and_then(question));
            })
        });
        if sent {
            return Ok(told);
        }
        self.worker = None;
        let why = self.api.now_playing().error.clone();
        Err(if why.is_empty() { self.api.t("The library could not be read.") } else { why })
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

    /// Looks through the open list again for songs that are gone or blocked.
    fn mix_look_through(&mut self) {
        let at = self.tabs.current();
        if self.is_mix_route(&at) && parse_key(&at.key).is_some_and(|key| self.mix.made.has(&key)) {
            self.mix_page(self.tabs.visit(), at);
        }
    }

    /// Makes the lists that are wanted, a little on each tick. True when the page changed.
    pub(super) fn mix_tick(&mut self) -> bool {
        let now = std::time::Instant::now();
        let summary = self.api.blacklist_summary_json();
        let mut changed = false;
        if summary != self.mix.block_seen {
            let first = std::mem::replace(&mut self.mix.block_seen, summary).is_empty();
            if !first {
                (self.mix.block_at, self.mix.looked_at) = (Some(now), Some(now));
                self.mix_look_again();
                changed = true;
            }
        } else if self.mix.look_due(now) {
            self.mix.looked_at = Some(now);
            if self.mix_is_other() {
                self.mix_look_again();
                changed = true;
            }
        }
        self.mix_next();
        let Some(job) = self.mix.job.take() else { return changed };
        match self.mix_work(job) {
            Ok((job, said)) => {
                self.mix.job = Some(job);
                changed | said
            }
            Err(said) => {
                self.mix_next();
                changed | said
            }
        }
    }

    /// Looks through the lists that were shown: the open one now, the others when they are opened again.
    fn mix_look_again(&mut self) {
        // Chilpa says that the library changed only when its own lists do. A blocked guest that it does not know by
        // name changes none of them, but leaves a Song Swarm.
        self.mix_note_places();
        let active = self.tabs.visit();
        self.pages.retain(|visit, page| *visit == active || !matches!(&page.rows, Rows::Mixed(items) if items.iter().any(|i| matches!(i, Item::Pick { .. }))));
        self.mix_look_through();
    }

    /// Whether the open list has other songs left out than are to be left out now.
    fn mix_is_other(&mut self) -> bool {
        let at = self.tabs.current();
        let Some(kept) = parse_key(&at.key).filter(|_| self.is_mix_route(&at)).and_then(|key| self.mix.made.get(&key)) else { return false };
        let (ids, was): (Vec<i64>, HashSet<i64>) = (kept.mix.picks.iter().map(|p| p.id).collect(), kept.out.clone());
        let songs: Vec<_> = ids.iter().copied().zip(self.api.track_rows(&ids)).collect();
        self.mix_left_out(&songs, &was) != was
    }

    /// One tick of work on a list: the job with whether the page changed, or `Err` with that when the job is done.
    fn mix_work(&mut self, mut job: Job) -> Result<(Job, bool), bool> {
        let mut said = false;
        match std::mem::replace(&mut job.step, Step::Asking) {
            Step::Asking => {
                let began = std::time::Instant::now();
                while let Some(list) = job.lists.pop() {
                    self.mix_list_in(&mut job, list);
                    if began.elapsed() >= BUDGET {
                        return Ok((job, false));
                    }
                }
                let alike = match self.mix_alike(&job.artist, &job.has) {
                    Answer::There(alike) => alike,
                    Answer::Unknown(mut names) => {
                        // Those over the limit count as not there.
                        let over = names.split_off(names.len().min(LOOKED_UP.saturating_sub(job.has.len())));
                        job.has.extend(over.into_iter().map(|name| (name, false)));
                        if !names.is_empty() {
                            let asked = names.clone();
                            match self.mix_submit(move |reader| Some(mix_read::known(reader, &names, KEPT))) {
                                Ok(told) => job.step = Step::Looking(told, asked),
                                Err(why) => return Err(self.mix_failed(job.want, why)),
                            }
                        }
                        return Ok((job, false));
                    }
                    Answer::Waiting => {
                        if let Want::Page(visit, _) = job.want {
                            let text = self.api.t("Asking who sounds alike…");
                            said = !matches!(self.pages.get(&visit).map(|p| &p.rows), Some(Rows::Mixed(items)) if matches!(items.first(), Some(Item::Heading(was)) if *was == text));
                            if said {
                                self.mix_say(visit, text);
                            }
                        }
                        return Ok((job, said));
                    }
                };
                for (at, answer) in alike.iter().enumerate() {
                    let most = if at == 0 { ALIKE_FIRST } else { ALIKE_OTHERS };
                    job.ask.alike.extend(answer.names.iter().take(most).cloned());
                }
                job.context.alike = alike;
                let ask = std::mem::take(&mut job.ask);
                match self.mix_submit(move |reader| mix_read::first(reader, &ask)) {
                    Ok(told) => job.step = Step::Reading(told),
                    Err(why) => return Err(self.mix_failed(job.want, why)),
                }
            }
            Step::Looking(told, asked) => match told.try_recv() {
                Err(TryRecvError::Empty) => job.step = Step::Looking(told, asked),
                there => {
                    // When it could not be read, none of them is there, and the next question says why.
                    let there = there.ok().flatten().unwrap_or_default();
                    for name in asked {
                        let has = there.contains(&name);
                        job.has.insert(name, has);
                    }
                }
            },
            Step::Reading(told) => match told.try_recv() {
                Ok(Some(mut found)) => {
                    if !job.whole {
                        job.played = std::mem::take(&mut found.played);
                    }
                    job.census = found.census.take();
                    job.step = Step::Rows(Box::new(found), 0);
                }
                Err(TryRecvError::Empty) => job.step = Step::Reading(told),
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    let why = self.api.t("The library could not be read.");
                    return Err(self.mix_failed(job.want, why));
                }
            },
            Step::Rows(found, mut at) => {
                let began = std::time::Instant::now();
                while at < found.ids.len() {
                    let to = (at + CHUNK).min(found.ids.len());
                    self.mix_read(&found, &mut job, at..to);
                    at = to;
                    if began.elapsed() >= BUDGET {
                        break;
                    }
                }
                if at < found.ids.len() {
                    job.step = Step::Rows(found, at);
                } else if let Some(census) = job.census.clone().filter(|_| !std::mem::replace(&mut job.whole, true)) {
                    // Everybody on these songs, with all their songs: what an artist plays is known only from all of them.
                    let mut names: Vec<String> = Vec::new();
                    let mut seen = HashSet::new();
                    for track in job.tracks.iter().filter(|track| found.near.contains(&track.id)) {
                        let on = chilpa_chiltuipa_mix::credited(&track.artist, &track.album_artist);
                        names.extend(on.into_iter().filter(|name| seen.insert(name.to_lowercase())));
                    }
                    let (have, played) = (found.genres, job.played.clone());
                    let (_, _, roll) = job.want.key();
                    match self.mix_submit(move |reader| Some(mix_read::second(reader, names, &have, census, &played, roll))) {
                        Ok(told) => job.step = Step::Reading(told),
                        Err(why) => return Err(self.mix_failed(job.want, why)),
                    }
                } else {
                    let (tell, told) = channel();
                    let (tracks, census) = (std::mem::take(&mut job.tracks), job.census.take());
                    std::thread::spawn(move || {
                        let _ = tell.send(census.map_or_else(|| Library::new(&tracks), |census| Library::of_part(&tracks, &census)));
                    });
                    job.step = Step::Building(told);
                }
            }
            Step::Building(told) => match told.try_recv() {
                Ok(library) => return Err(self.mix_drawn(job, library)),
                Err(TryRecvError::Empty) => job.step = Step::Building(told),
                Err(TryRecvError::Disconnected) => {
                    let why = self.api.t("The library could not be read.");
                    return Err(self.mix_failed(job.want, why));
                }
            },
        }
        Ok((job, said))
    }

    /// The songs are in: draws the list and gives it to who waits for it. True when a page changed.
    fn mix_drawn(&mut self, job: Job, library: Library) -> bool {
        let mut from = Held { library, context: job.context, played: job.played };
        match job.want {
            Want::Page(visit, key) => {
                self.mix_first(visit, key, &from);
                true
            }
            Want::Endless(asked) => {
                let songs = self.swarm_draw(&mut from, asked.key);
                self.mix.given = Some((asked.key, songs));
                if self.mix.hold {
                    self.mix.held = Some((asked.key.0, from));
                }
                false
            }
        }
    }

    /// The list cannot be made. It is tried again when the page is opened again. True when a page changed.
    fn mix_failed(&mut self, want: Want, why: String) -> bool {
        match want {
            Want::Page(visit, _) => {
                self.fill(visit, Rows::Failed(why.clone()));
                self.notice = why;
                true
            }
            Want::Endless(asked) => {
                self.mix.given = Some((asked.key, Err(why)));
                false
            }
        }
    }

    /// The songs `range` of the ids, as the mix reads them. What the facade
    /// has no cheap way to give stays empty: when a song was last played, the
    /// songs played in the same sessions and the label. The album artist is read
    /// per album, and so is the release year, which only orders songs of one genre.
    fn mix_read(&mut self, found: &Found, job: &mut Job, range: std::ops::Range<usize>) {
        let (tracks, albums) = (&mut job.tracks, &mut job.albums);
        let rows = self.api.track_rows(&found.ids[range]);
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
            let genres = found.genres.get(&row.id).cloned().unwrap_or_default();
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
            composers: composers(&row.composer),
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

    /// Draws the list of a page and shows it.
    fn mix_first(&mut self, visit: u64, key: Key, from: &Held) {
        match self.mix_draw(key, from) {
            Some(mix) => {
                let open: Vec<Key> = self.tabs.routes().iter().filter_map(|at| parse_key(&at.key)).collect();
                self.mix.made.add(key, mix, &open);
                self.mix_show(visit, key);
            }
            None => self.fill(visit, Rows::Failed(self.api.t("That song is not in the library any more"))),
        }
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

    /// Which songs of a drawn list are not shown: gone from the library, or blocked. While the library cannot be asked it
    /// is what was found last (`was`), and what Chilpa says of the artists at once.
    fn mix_left_out(&mut self, songs: &[(i64, Option<chilpa_api::TrackRow>)], was: &HashSet<i64>) -> HashSet<i64> {
        let ids: Vec<i64> = songs.iter().map(|(id, _)| *id).collect();
        let hidden = if self.api.reader().is_some() { self.mix_unlisted(&ids) } else { was.clone() };
        let allow = ApiAllow::without(&mut self.api, hidden);
        let stays = |id: i64, row: &chilpa_api::TrackRow| {
            // Everybody the draw asks for, guests too, and the credit as it is written.
            let owner = if chilpa_chiltuipa_mix::main_artist(&row.artist).is_empty() { allow.album_artist(row.album_id) } else { String::new() };
            let mut names = chilpa_chiltuipa_mix::credited(&row.artist, &owner);
            names.push(row.artist.clone());
            allow.may_be_chosen(id, &names.iter().map(String::as_str).collect::<Vec<_>>())
        };
        songs.iter().filter(|(id, row)| !row.as_ref().is_some_and(|row| stays(*id, row))).map(|(id, _)| *id).collect()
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
        // Said with the list, so that a screen reader says it with the first song and not before it.
        let line = if say { self.mix.lines.remove(&variation) } else { None };
        let announce = say && line.is_none();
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
        if let Some(line) = line {
            self.notice = line;
        }
        items.insert(0, Item::Heading(heading));
        Rows::Mixed(items)
    }

    /// One list of songs from this song, drawn with the number of the draw as the seed of the dice and with what the last
    /// swarms had stepping back: the same key drawn again gives another list. `None` when Chilpa does not list the song:
    /// it is gone, or the blacklist hides it.
    fn mix_draw(&mut self, (seed, len, variation): Key, from: &Held) -> Option<chilpa_chiltuipa_mix::Mix> {
        let mut hidden = self.mix_unlisted(&[seed]);
        if hidden.contains(&seed) {
            return None;
        }
        let today = now();
        let options = Options { len, draw: Some(variation), recent: self.mix.recents.recent(today, seed), widen: true, skip: from.played.clone(), ..Options::default() };
        let mut tries = DRAWS;
        let found = loop {
            let allow = ApiAllow::without(&mut self.api, hidden.clone());
            let mut mix = from.library.mix_allowed(seed, &from.context, &options, &allow).ok()?;
            // What Chilpa hid while the songs were read makes room for others.
            let picks: Vec<i64> = mix.picks.iter().map(|p| p.id).filter(|&id| id != seed).collect();
            let gone = self.mix_unlisted(&picks);
            tries -= 1;
            if gone.is_empty() || tries == 0 {
                mix.picks.retain(|p| !gone.contains(&p.id));
                break mix;
            }
            hidden.extend(gone);
        };
        eprintln!("{}", mix_log_line(&found, len));
        let ids: Vec<i64> = found.picks.iter().map(|p| p.id).collect();
        self.mix.recents.add(today, seed, &ids);
        Some(found)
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

    /// The next list of an endless Song Swarm, without a page: paths and ids of the songs that fit `seed`, the seed first
    /// in the first list, and otherwise none that it gave before. `Ok(None)` is "not yet"; `Err` is a song that is not
    /// in the library.
    pub(super) fn swarm_songs(&mut self, seed: i64, len: usize, variation: u64) -> Result<Option<Vec<(String, i64)>>, String> {
        let key = (seed, len, variation);
        if let Some((_, songs)) = self.mix.given.take().filter(|(of, _)| *of == key) {
            return songs.map(Some);
        }
        if let Some((_, mut from)) = self.mix.held.take().filter(|(of, _)| *of == seed) {
            let songs = self.swarm_draw(&mut from, key);
            self.mix.held = Some((seed, from));
            return songs.map(Some);
        }
        let on_its_way = |want: &Asked| want.key == key;
        if !self.mix.asked.as_ref().is_some_and(on_its_way) && !matches!(&self.mix.job, Some(Job { want: Want::Endless(asked), .. }) if on_its_way(asked)) {
            self.mix.asked = Some(Asked { key, played: self.swarm_given() });
            self.mix_next();
        }
        Ok(None)
    }

    /// Draws a list of an endless Song Swarm, and counts its songs as played.
    fn swarm_draw(&mut self, from: &mut Held, key: Key) -> Songs {
        let Some(mix) = self.mix_draw(key, from) else { return Err(self.api.t("That song is not in the library any more")) };
        let ids: Vec<i64> = mix.picks.iter().map(|p| p.id).collect();
        from.played.extend(&ids);
        let rows: Vec<chilpa_api::TrackRow> = self.api.track_rows(&ids).into_iter().flatten().filter(|row| row.available).collect();
        self.ban_note(rows.iter().map(|row| (row.path.clone(), (row.artist.clone(), row.title.clone()))));
        Ok(rows.into_iter().map(|row| (row.path, row.id)).collect())
    }

    /// While it is on, the lists of an endless Song Swarm come from one reading of the library.
    pub(super) fn swarm_hold(&mut self, on: bool) {
        self.mix.hold = on;
        self.mix.held = None;
    }

    /// Whether a list is being made.
    pub fn mix_busy(&self) -> bool {
        self.mix.job.is_some() || self.mix.asked.is_some() || !self.mix.waiting.is_empty()
    }
}

impl Want {
    fn key(&self) -> Key {
        match self {
            Want::Page(_, key) => *key,
            Want::Endless(asked) => asked.key,
        }
    }
}

/// The composers of a song, as Chilpa writes them in one line.
fn composers(line: &str) -> Vec<String> {
    line.split(", ").filter(|c| !c.is_empty()).map(str::to_string).collect()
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

    /// Chilpa writes down late what a blacklist change hides: the open list is looked through soon, and then ever more rarely.
    #[test]
    fn after_a_blacklist_change_the_list_is_looked_through_ever_more_rarely() {
        let t0 = std::time::Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let mut mix = MixState::default();
        assert!(!mix.look_due(at(600)), "the blacklist did not change");
        (mix.block_at, mix.looked_at) = (Some(t0), Some(t0));
        let mut looks = Vec::new();
        for ms in (0..3_600_000).step_by(50) {
            if mix.look_due(at(ms)) {
                mix.looked_at = Some(at(ms));
                looks.push(ms);
            }
        }
        assert_eq!(looks.first(), Some(&250));
        assert!((10..40).contains(&looks.len()), "{} looks in an hour", looks.len());
        // What is written after six and a half seconds is seen before the tenth.
        assert!(looks.iter().any(|ms| (6_500..10_000).contains(ms)), "{looks:?}");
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
