//! The ban: Chilpa's blacklist of artists, meant as "never".
//!
//! The list is Chilpa's own and so is what it hides from the lists. This adds what it leaves open, as long as
//! `ban_strict` is on and the list is on: a song that names a banned artist as a guest ("feat.", a second name in the
//! credit or the title), another spelling of the name, a song that waits in a queue made before the ban, one that
//! infinite play adds, and the result of a plugin. The listener is told how many songs were left out, never by silence.
//!
//! Invariants: nothing here keeps a list or reads a file; the question is asked of the names the rows already carry
//! (`chilpa-chiltuipa-ban`); `start.rs`, the only door for songs, asks `sift` before anything reaches the facade, and the tick
//! takes out what came in some other way (a ban made while songs wait, songs infinite play added) before it can sound.
//! A song that names nobody plays.

use super::start::Went;
use super::playback::QueueLook;
use super::App;
use chilpa_api::TrackRow;
use chilpa_chiltuipa_ban::Names;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Rows asked of the facade at once: it answers nothing above about 32,000 ids.
const AT_ONCE: usize = 1_000;
/// Songs of a list held as ids that are looked at before it starts, and the pieces the rest is looked at in.
const WINDOW: usize = 500;
pub(super) const PIECE: usize = 1_500;

/// What the ban knows between two ticks.
#[derive(Default)]
pub struct Ban {
    /// The names on Chilpa's list (as it writes them, and as its own key writes them).
    names: Arc<Names>,
    /// The list is switched on.
    on: bool,
    /// The queues must be looked through again.
    dirty: bool,
    /// The song the last tick saw, and the length of the queue it saw.
    heard: String,
    count: usize,
    /// When the list was last looked at, and what Chilpa said of it then (the switch and how many are on it).
    looked: Option<Instant>,
    summary: Option<String>,
    /// The rest of a queue that was started from ids, still to be looked at.
    sweep: Option<Sweep>,
    /// How many songs are looked at before a list starts, and in each piece after; 0 is the usual.
    window: usize,
    piece: usize,
    /// The artist and title of songs that were read as rows, by path: what a list of bare paths is asked by before it is sent.
    pub(super) credits: HashMap<String, (String, String)>,
}

/// Songs of a queue not looked at yet: their ids, the place of the first in the queue, how far it got, how many went.
struct Sweep {
    ids: Vec<i64>,
    base: usize,
    next: usize,
    total: usize,
    out: usize,
}

impl App {
    /// Takes the artists of the facade's document: the names, and whether the list is on. A row's `key` is Chilpa's own
    /// folded spelling of its name (`name_key` of its library), a name as well and never an id; both are taken.
    pub(super) fn ban_read(&mut self, doc: &Value) {
        let rows = doc["artists"]["rows"].as_array().into_iter().flatten();
        let names: Names = rows.flat_map(|row| [row["name"].as_str().unwrap_or_default(), row["key"].as_str().unwrap_or_default()]).collect();
        let on = doc["enabled"].as_bool().unwrap_or(true);
        // Taking a name off the list lets nothing new be banned: the queues need no look then.
        if on && (!self.ban.on || names.adds_to(&self.ban.names)) {
            self.ban.dirty = true;
        }
        (self.ban.names, self.ban.on) = (Arc::new(names), on);
    }

    /// Whether a banned artist is never played: the switch is on, the list is on, somebody is on it.
    pub(super) fn bans_any(&mut self) -> bool {
        self.config.ban_strict && self.listed_now()
    }

    /// The list as it is now, not as the last tick read it: the last gate before songs are sent asks this. Chilpa's own
    /// library reads (and the DB it hides songs by) follow a change later; its list in memory is changed at once.
    pub(super) fn ban_fresh(&mut self) {
        let doc: Value = serde_json::from_str(&self.api.blacklist_json(0, "")).unwrap_or_default();
        self.ban_read(&doc);
    }

    /// `listed_any` with the list read now.
    pub(super) fn listed_now(&mut self) -> bool {
        self.ban_fresh();
        self.listed_any()
    }

    /// Whether anybody is on a list that is on; what Chilpa does not ask itself (a plugin's result) is asked then too.
    pub(super) fn listed_any(&self) -> bool {
        self.ban.on && !self.ban.names.is_empty()
    }

    fn banned_by(&mut self, credit: &str, title: &str) -> bool {
        let names = self.ban.names.clone();
        names.bans(credit, title, |credit| self.api.credit_names(credit))
    }

    /// Which of the rows name a banned artist. A credit is looked at once, unless the title may state a guest.
    fn banned_rows<'a>(&mut self, rows: impl Iterator<Item = &'a TrackRow>) -> Vec<bool> {
        let names = self.ban.names.clone();
        let mut known: HashMap<&str, bool> = HashMap::new();
        rows.map(|row| {
            if Names::title_matters(&row.title) {
                return names.bans(&row.artist, &row.title, |credit| self.api.credit_names(credit));
            }
            *known.entry(row.artist.as_str()).or_insert_with(|| names.bans(&row.artist, "", |credit| self.api.credit_names(credit)))
        })
        .collect()
    }

    /// Remembers the artist and title of rows whose paths may go to the player later as bare paths.
    pub(super) fn ban_note(&mut self, credits: impl IntoIterator<Item = (String, (String, String))>) {
        if self.ban.credits.len() > 200_000 {
            self.ban.credits.clear();
        }
        self.ban.credits.extend(credits);
    }

    /// The last gate for paths made of rows: what a banned artist names is left out, by the list as it is now, before
    /// anything is sent. A path no row was read for goes on (the tick looks at it).
    pub(super) fn sieve_paths(&mut self, paths: Vec<String>) -> Vec<String> {
        if !self.bans_any() {
            return paths;
        }
        let credits = std::mem::take(&mut self.ban.credits);
        let before = paths.len();
        let kept: Vec<String> = paths.into_iter().filter(|path| match credits.get(path) {
            Some((artist, title)) => !self.banned_by(artist, title),
            None => true,
        }).collect();
        self.ban.credits = credits;
        if kept.len() < before {
            self.notice = self.left_out(before - kept.len());
        }
        kept
    }

    /// The sentence for songs that were left out.
    pub(super) fn left_out(&self, songs: usize) -> String {
        chilpa_i18n::tf("{} song by a banned artist left out (B on the artist or :strictban off ends the ban)", "{} songs by a banned artist left out (B on the artist or :strictban off ends the ban)", songs as i64, &[&songs.to_string()])
    }

    /// The rows of these ids, in order; none for an id the library does not know.
    pub(super) fn rows_of(&mut self, ids: &[i64]) -> Vec<Option<TrackRow>> {
        ids.chunks(AT_ONCE).flat_map(|piece| self.api.track_rows(piece)).collect()
    }


    /// The page of all songs, held as ids: the songs from the chosen one on are looked at in a window (their rows are
    /// read), the rest of the queue is looked at by `ban_sweep` a piece at a time, so that Enter does not wait for
    /// a library to be read. Gives the paths to start with, where the chosen one is, and what was left out.
    pub(super) fn sift_ids(&mut self, ids: &[i64], at: usize) -> Option<(Vec<String>, usize, Went)> {
        self.ban.sweep = None;
        let (paths, start) = self.api.reader()?.paths_with_start(ids, at);
        let start = start?;
        if paths.len() != ids.len() {
            // Ids the library does not know leave no place to count from: every row is read.
            let rows: Vec<TrackRow> = self.rows_of(ids).into_iter().flatten().collect();
            return Some(self.sift(&rows, Some(start)));
        }
        let end = (at + if self.ban.window > 0 { self.ban.window } else { WINDOW }).min(ids.len());
        let rows = self.rows_of(&ids[at..end]);
        let bad: Vec<bool> = {
            let flags = self.banned_rows(rows.iter().flatten());
            let mut flags = flags.into_iter();
            rows.iter().map(|row| row.is_some() && flags.next() == Some(true)).collect()
        };
        let out = bad.iter().filter(|bad| **bad).count();
        let left_out = if out > 0 { self.left_out(out) } else { String::new() };
        if out > 0 {
            self.notice = left_out.clone();
        }
        if bad[0] {
            return Some((Vec::new(), 0, Went { songs: 0, left_out }));
        }
        let mut queue = paths[..at].to_vec();
        queue.extend(paths[at..end].iter().zip(&bad).filter(|(_, bad)| !**bad).map(|(path, _)| path.clone()));
        let base = queue.len();
        queue.extend_from_slice(&paths[end..]);
        if end < ids.len() {
            self.ban.sweep = Some(Sweep { ids: ids[end..].to_vec(), base, next: 0, total: queue.len(), out });
        }
        let songs = queue.len();
        Some((queue, at, Went { songs, left_out }))
    }

    /// Looks at the next `piece` songs of a queue that was started from ids, and takes the banned ones out ahead of
    /// what plays. The queue keeps its places when a row goes, so a row is found by its place; if the queue is
    /// not what it was started as, the whole queue is looked through instead.
    pub(super) fn ban_sweep(&mut self, piece: usize) {
        let Some(mut sweep) = self.ban.sweep.take() else { return };
        if self.queue_length() != sweep.total {
            self.ban.dirty = true;
            return;
        }
        let end = (sweep.next + piece).min(sweep.ids.len());
        let rows = self.rows_of(&sweep.ids[sweep.next..end]);
        let present: Vec<(usize, &TrackRow)> = rows.iter().enumerate().filter_map(|(at, row)| row.as_ref().map(|row| (at, row))).collect();
        let bad = self.banned_rows(present.iter().map(|(_, row)| *row));
        let gone: Vec<(usize, &TrackRow)> = present.iter().zip(&bad).filter(|(_, bad)| **bad).map(|((at, row), _)| (sweep.base + sweep.next + at, *row)).collect();
        match self.drop_swept(&gone) {
            Some(dropped) => sweep.out += dropped,
            None => {
                self.ban.dirty = true;
                return;
            }
        }
        sweep.next = end;
        if sweep.out > 0 {
            self.notice = self.left_out(sweep.out);
        }
        if sweep.next < sweep.ids.len() {
            self.ban.sweep = Some(sweep);
        }
    }

    /// What of `rows` may play: their paths, where the song at `at` is among them, and what was left out. A song
    /// that was chosen and is banned starts nothing.
    pub(super) fn sift(&mut self, rows: &[TrackRow], at: Option<usize>) -> (Vec<String>, usize, Went) {
        // The queue changes: what was not looked at yet is looked at with the whole queue.
        self.ban.dirty |= self.ban.sweep.take().is_some();
        let bad = self.banned_rows(rows.iter());
        let out = bad.iter().filter(|bad| **bad).count();
        let left_out = if out > 0 { self.left_out(out) } else { String::new() };
        if out > 0 {
            self.notice = left_out.clone();
        }
        if at.is_some_and(|at| bad.get(at) == Some(&true)) {
            return (Vec::new(), 0, Went { songs: 0, left_out });
        }
        let start = bad[..at.unwrap_or(0).min(bad.len())].iter().filter(|bad| !**bad).count();
        let paths: Vec<String> = rows.iter().zip(&bad).filter(|(_, bad)| !**bad).map(|(row, _)| row.path.clone()).collect();
        (paths.clone(), start, Went { songs: paths.len(), left_out })
    }

    /// The result of a plugin or a server: false (and said) when it names a banned artist. Chilpa does not ask there.
    pub(super) fn may_play_hit(&mut self, artist: &str, title: &str) -> bool {
        if !self.listed_now() || !self.banned_by(artist, title) {
            return true;
        }
        self.notice = self.left_out(1);
        false
    }

    /// Whether a song of a service may go to the player; no sentence (the caller says how many were left out).
    pub(super) fn song_allowed(&mut self, artist: &str, title: &str) -> bool {
        !self.listed_now() || !self.banned_by(artist, title)
    }

    /// Whether the song of a card may go to the player: its artist is the one the service names in the hit itself, else every
    /// part of the line under the title (`artist · album`) is asked.
    pub(super) fn card_allowed(&mut self, card: &chilpa_chiltuipa_remote::FoundCard) -> bool {
        if !self.listed_now() {
            return true;
        }
        let mut credits: Vec<String> = card.detail.split(" · ").map(str::to_string).collect();
        if let Some(artist) = serde_json::from_str::<serde_json::Value>(&card.item).ok().and_then(|v| v.get("artist").and_then(|a| a.as_str().map(str::to_string))) {
            credits.push(artist);
        }
        credits.iter().all(|credit| self.song_allowed(credit, &card.title))
    }

    /// Whether the row at `key` of its queue may be played; says so when not.
    pub(super) fn may_play_row(&mut self, key: &str) -> bool {
        let Some(id) = key.split(':').next().and_then(|id| id.parse::<u64>().ok()) else { return true };
        let id = if self.is_remote() { 0 } else { id };
        let Some((_, row)) = self.queue_look(id).songs.into_iter().find(|(k, _)| k == key) else { return true };
        let banned = self.banned_rows(std::iter::once(&row))[0];
        if banned {
            self.notice = self.left_out(1);
        }
        // What plays on behind it is looked through when it has started.
        self.ban.dirty = true;
        !banned
    }

    /// For tests: a short window and short pieces, so that a small library has a rest to look at.
    pub fn ban_pieces(&mut self, window: usize, piece: usize) {
        (self.ban.window, self.ban.piece) = (window, piece);
    }

    /// Something was started that may have brought songs of its own: the next tick looks through the queue.
    pub(super) fn ban_looks(&mut self) {
        self.ban.dirty = true;
    }

    /// Takes the banned songs out of the queue `id`: those ahead of what plays (`all`: those behind too), and what
    /// plays itself when it sounds or `sound` says that sound is wanted now; then the next allowed song starts, in
    /// the same queue, before the banned one is dropped so that there is no gap. True when what played was left.
    pub(super) fn ban_clean(&mut self, id: u64, all: bool, sound: bool) -> bool {
        self.ban.sweep = None;
        let QueueLook { songs, playing } = self.queue_look(id);
        let mut bad = self.banned_rows(songs.iter().map(|(_, row)| row));
        let current = songs.iter().position(|(key, _)| *key == playing);
        // What the transport says may be more than the row does (a file's own tags).
        if let Some(at) = current.filter(|&at| !bad[at] && !self.now.live && !self.now.artist.is_empty()) {
            let (artist, title) = (self.now.artist.clone(), self.now.title.clone());
            bad[at] = self.banned_by(&artist, &title);
        }
        let goes = current.is_some_and(|at| bad[at]) && (sound || (self.now.playing && !self.now.paused));
        let gone: Vec<usize> = (0..songs.len()).filter(|&at| bad[at] && Some(at) != current && (all || current.is_none_or(|current| at > current))).collect();
        if gone.is_empty() && !goes {
            return false;
        }
        let keys: Vec<&str> = gone.iter().map(|&at| songs[at].0.as_str()).collect();
        self.drop_many(&keys);
        if let (true, Some(at)) = (goes, current) {
            match (at + 1..songs.len()).find(|&next| !bad[next]) {
                // The next song starts first and the banned one is dropped behind it: no gap, and no read-ahead of it.
                Some(next) if self.play_row(&songs[next].0) => {}
                _ => self.stop_playing(),
            }
            self.drop_row(&songs[at].0);
        }
        self.notice = self.left_out(gone.len() + usize::from(goes));
        goes
    }

    /// Called with every tick, after the facade was polled. True when something drawn changed.
    pub(super) fn ban_tick(&mut self, library_changed: bool) -> bool {
        // Chilpa's copy of the list changes at once, its library later: so the list is looked at often, not only when the library says.
        if library_changed || self.ban.looked.is_none_or(|at| at.elapsed() >= Duration::from_millis(200)) {
            // The whole list is read (and sorted by Chilpa) only when its switch or its counts changed: asking for them costs nothing.
            let summary = self.api.blacklist_summary_json();
            if library_changed || self.ban.summary.as_ref() != Some(&summary) {
                self.blocked_read();
            }
            self.ban.summary = Some(summary);
            self.ban.looked = Some(Instant::now());
        }
        if !(self.config.ban_strict && self.listed_any()) {
            return false;
        }
        if self.ban.sweep.is_some() {
            // With shuffle the next song may be any of them: all at once.
            let piece = if self.shuffling() { usize::MAX } else if self.ban.piece > 0 { self.ban.piece } else { PIECE };
            self.ban_sweep(piece);
        }
        let moved = std::mem::replace(&mut self.ban.heard, self.now.path.clone()) != self.now.path;
        // Infinite play puts songs of its own choosing at the end.
        let grown = std::mem::replace(&mut self.ban.count, self.now.count) != self.now.count && (self.infinite_on() || self.is_remote());
        let mut clean = std::mem::take(&mut self.ban.dirty) || grown;
        // The net under the gate: a song is looked at once more when it starts, by what the transport says of it.
        if !clean && moved && self.now.playing && !self.now.live && !self.now.artist.is_empty() {
            let (artist, title) = (self.now.artist.clone(), self.now.title.clone());
            clean = self.banned_by(&artist, &title);
        }
        if !clean {
            return false;
        }
        let before = self.notice.clone();
        let id = self.ban_queue();
        self.ban_clean(id, false, false);
        self.notice != before
    }

    /// `:strictban on|off`, saved, with the answer said.
    pub(super) fn strict_command(&mut self, rest: &str) -> Result<(), String> {
        let on = match rest {
            "on" => true,
            "off" => false,
            _ => return Err(chilpa_i18n::t("Use :strictban on or :strictban off")),
        };
        self.config.ban_strict = on;
        self.config.save()?;
        self.ban.dirty = on;
        self.notice = if on { chilpa_i18n::t("A banned artist is never played, not as a guest either") } else { chilpa_i18n::t("Chilpa's blacklist alone decides: a banned artist may still play as a guest") };
        Ok(())
    }
}
