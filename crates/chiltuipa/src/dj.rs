//! DJ mode where the music is made: in a window that plays by itself, or in the player process, which takes it over
//! when the window goes.
//!
//! One thread looks at the songs that come next and writes each of them as a file that begins with the change out of
//! the song before it (`chilpa_chiltuipa_dj_stream::set`). Here those files take the place of the songs in Chilpa's own
//! queue, behind the song that plays. Chilpa plays files of one format one behind the other without a gap, so DJ mode
//! never touches what sounds: switching it on or off only changes what comes later, and while it is off nothing here
//! runs.
//!
//! Invariants:
//! - What is in the queue can always be played to its end. A file that stops where the next change begins is followed by
//!   the next song's file or by the rest of its own song.
//! - Nothing is trusted to be as it was: before every step the queue is compared with what was put there. When somebody
//!   changed it, all that has not sounded yet is put back as the listener had it, and it is planned anew.
//! - Only songs that were in the queue already come into it again, so a rule about what may play holds as before.
//! - The files are in a folder of this run that is locked. What a run that was killed left in a saved queue is put back
//!   when the next one starts.

use chilpa_api::{Chilpa, Repeat, TrackEntry, TrackRow};
use chilpa_chiltuipa_dj_models::{load, Model};
use chilpa_chiltuipa_dj_stream::set::{BeatsModel, Entry, Made, Models, SetMaker, Sound, VoicesModel};
use chilpa_chiltuipa_dj_stream::SampleOut;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;

/// From so many songs the one that comes next is chosen.
const WINDOW: usize = 8;
/// The next file is not put behind a song any more that ends within this many seconds: it may be opening already.
const TOO_LATE: f64 = 1.5;
/// After so many songs in a row that could not be written something is wrong, and not with the songs.
const FAILURES: u32 = 3;
/// A higher rate is halved: nobody hears it in a mix, and the files would be large.
const FASTEST: u32 = 96_000;
/// The name of the switch when a window asks its player for it.
pub const KEY: &str = "dj";
/// The name of the list, in the folder of a run, that says which song each file stands for.
const LIST: &str = "songs.json";
const LOCK: &str = "lock";
/// These hold more than one song or no samples the mixer can read.
const PLAYED_AS_THEY_ARE: &[&str] = &["cue", "iso", "dsf", "dff", "m3u", "m3u8", "pls", "mid", "midi", "mod", "xm", "it", "s3m"];

/// What DJ mode did at one look.
#[derive(Debug, Default)]
pub struct Turn {
    /// The rows of the queue are other ones now.
    pub changed: bool,
    /// A sentence for the listener.
    pub said: Option<String>,
}

/// How a row of the queue is shown.
pub enum Listed<'a> {
    /// It is no file of ours.
    AsItIs,
    /// As the song the file was made from.
    Song(&'a TrackRow),
    /// Not at all: it is the other part of a song that has a row already.
    Hidden,
}

/// The song that is heard, in place of the file that plays.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub row: TrackRow,
    pub seconds: f64,
    pub total: f64,
}

/// A song that stands in the queue as files of ours. The numbers are places in the facade's list, which never change.
struct Mixed {
    song: usize,
    tail: Option<usize>,
    made: Made,
    /// The song as the listener had it in the queue.
    row: TrackRow,
    /// The place of the song that comes in where this one is left.
    next: Option<usize>,
    /// What it follows, and only that.
    behind: usize,
    /// It begins with the end of that song; else it follows at the end of it.
    change: bool,
}

impl Mixed {
    fn is_at(&self, index: usize) -> bool { self.song == index || self.tail == Some(index) }
}

/// What the thread was asked for.
struct Asked {
    /// The place of the song that is made, and the song.
    song: usize,
    row: TrackRow,
    /// What played then. The files go behind it.
    behind: usize,
    /// The song goes on with a change from what plays; else it follows at the end.
    change: bool,
}

enum Job {
    Make {
        number: u64,
        /// The place of the song that is made.
        song: u64,
        /// The song the set begins behind, for its loudness.
        before: Option<PathBuf>,
        /// The set begins (again) with this song.
        begin: Option<Box<(Entry, Sound)>>,
        next: Vec<Entry>,
    },
}

enum Done {
    Ready { voices: bool },
    Made { number: u64, made: Box<Made>, next: Option<u64> },
    /// The song cannot be mixed.
    AsItIs { number: u64 },
    /// The thread stands at another song: the set has to begin again.
    Lost { number: u64 },
    /// It could be read but not written.
    Failed { number: u64, why: String },
    /// The thread is gone.
    Broken,
}

struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    /// The work under way is not wanted any more.
    stop: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The folder of this run.
struct Folder {
    path: PathBuf,
    /// No queue has a file of it any more: it goes with the last thing that uses it. Else the next run needs its list.
    spent: AtomicBool,
    _lock: File,
}

impl Drop for Folder {
    fn drop(&mut self) {
        if self.spent.load(Ordering::Relaxed) { let _ = std::fs::remove_dir_all(&self.path); }
    }
}

/// DJ mode: whether it is on, and what stands in the queue because of it.
#[derive(Default)]
pub struct Dj {
    on: bool,
    worker: Option<Worker>,
    folder: Option<Arc<Folder>>,
    /// Counts what is asked of the thread: an answer with another number is an old one.
    number: u64,
    asked: Option<Asked>,
    /// In the order they play. The first may be playing; of the ones behind it nothing has sounded.
    mixed: Vec<Mixed>,
    /// Songs that are played as they are, by their path.
    as_they_are: HashSet<String>,
    sound: Option<Sound>,
    /// The loudness of the set is known.
    begun: bool,
    failures: u32,
    voices: bool,
}

impl Dj {
    /// Puts back what a run that was killed left in the saved queue. Call it when the facade has opened.
    pub fn mend(api: &mut Chilpa) {
        for folder in left_behind() {
            put_back_everywhere(api, &folder);
            let _ = std::fs::remove_dir_all(folder);
        }
    }

    pub fn is_on(&self) -> bool { self.on }

    /// Songs of the set are in the queue, which they can still be for a while when it is off.
    pub fn is_in_queue(&self) -> bool { !self.mixed.is_empty() }

    /// What was asked for in a word: `on`, `off`, or anything else for the other way round.
    pub fn switch(&mut self, api: &mut Chilpa, to: &str) -> Result<String, String> {
        match to {
            "on" => self.switch_on(api),
            "off" => Ok(self.switch_off(api)),
            _ if self.on => Ok(self.switch_off(api)),
            _ => self.switch_on(api),
        }
    }

    /// Switches it on. What plays goes on; the change after it is the first. The sentence for the listener.
    pub fn switch_on(&mut self, api: &mut Chilpa) -> Result<String, String> {
        if self.on { return Ok(chilpa_i18n::t("DJ mode is on already.")); }
        self.may_be_on(api)?;
        let folder = match &self.folder {
            Some(folder) => folder.clone(),
            None => self.folder.insert(Arc::new(new_folder().map_err(|why| chilpa_i18n::t_args("DJ mode cannot write its files: {}", &[&why.to_string()]))?)).clone(),
        };
        self.worker = Some(start_worker(folder).map_err(|why| chilpa_i18n::t_args("DJ mode cannot start: {}", &[&why.to_string()]))?);
        (self.on, self.begun, self.failures) = (true, false, 0);
        self.as_they_are.clear();
        Ok(chilpa_i18n::t("DJ mode is on. The song that plays goes on; the next ones are mixed."))
    }

    /// Switches it off. What plays goes on to its end, and then the queue as it is without DJ mode.
    pub fn switch_off(&mut self, api: &mut Chilpa) -> String {
        if !self.on { return chilpa_i18n::t("DJ mode is off already."); }
        self.stop_mixing(api);
        chilpa_i18n::t("DJ mode is off. The song that plays goes on.")
    }

    fn stop_mixing(&mut self, api: &mut Chilpa) {
        self.on = false;
        self.start_over(api);
        self.worker = None;
        self.let_go();
    }

    fn may_be_on(&self, api: &Chilpa) -> Result<(), String> {
        if api.repeat() == Repeat::One { return Err(chilpa_i18n::t("DJ mode does not work while one song is repeated.")); }
        if api.cast_destination().is_some() { return Err(chilpa_i18n::t("DJ mode does not work on a network speaker yet.")); }
        Ok(())
    }

    /// Why the order of the queue cannot be changed as a whole now, or `None`.
    pub fn holds_order(&self) -> Option<String> {
        (self.on || self.is_in_queue()).then(|| chilpa_i18n::t("Shuffle and repeating one song cannot be changed while DJ mode plays. :dj off ends it."))
    }

    /// What the listener is told beside the song: that DJ mode is on, and what comes.
    pub fn words(&self, index: usize) -> String {
        if !self.on { return String::new(); }
        match self.mixed.iter().find(|m| !m.is_at(index)) {
            Some(next) => chilpa_i18n::t_args("DJ mode, next: {}", &[&next.row.title]),
            None if self.asked.is_some() => chilpa_i18n::t("DJ mode, preparing the next song"),
            None => chilpa_i18n::t("DJ mode"),
        }
    }

    /// The song that is heard when the row at `index` plays and is at `seconds`, or `None`: it is no file of ours.
    pub fn heard(&self, index: usize, seconds: f64) -> Option<Heard> {
        let mixed = self.mixed.iter().find(|m| m.is_at(index))?;
        let part = mixed.made.tail.as_ref().filter(|_| mixed.song != index).unwrap_or(&mixed.made.song);
        Some(Heard { row: mixed.row.clone(), seconds: part.place(seconds).min(mixed.made.length), total: mixed.made.length })
    }

    /// The second of the file that plays for a place in its song. A place that is not in the file is the nearest one in
    /// it: behind it comes the change, which is not jumped over.
    pub fn second(&self, index: usize, place: f64) -> Option<f64> {
        let mixed = self.mixed.iter().find(|m| m.is_at(index))?;
        let part = mixed.made.tail.as_ref().filter(|_| mixed.song != index).unwrap_or(&mixed.made.song);
        Some(part.second(place.max(part.place(0.0))).unwrap_or((part.seconds - 0.5).max(0.0)))
    }

    /// What a list of the queue shows for the row at `index`.
    pub fn listed(&self, index: usize, playing: usize, path: &str) -> Listed<'_> {
        let Some(mixed) = self.mixed.iter().find(|m| m.is_at(index)) else { return Listed::AsItIs };
        let part = if mixed.song == index { Some(&mixed.made.song) } else { mixed.made.tail.as_ref() };
        // A row of another queue has the same number.
        if part.is_none_or(|part| part.file != Path::new(path)) { return Listed::AsItIs; }
        let hidden = if mixed.tail == Some(playing) { mixed.song == index } else { mixed.song != index };
        if hidden { Listed::Hidden } else { Listed::Song(&mixed.row) }
    }

    /// The place of the first row of the song at `index`: both rows of a song are one thing to somebody who counts songs.
    pub fn first_row(&self, index: usize) -> usize { self.mixed.iter().find(|m| m.is_at(index)).map_or(index, |m| m.song) }

    /// Why the queue cannot be saved as a playlist now, or `None`.
    pub fn holds_saving(&self) -> Option<String> {
        self.is_in_queue().then(|| chilpa_i18n::t("The queue cannot be saved as a playlist while DJ mode plays. :dj off ends it after this song."))
    }

    /// How many rows of the queue are not shown, and how many of them are still to come.
    pub fn hidden(&self, api: &Chilpa) -> (usize, usize) {
        if self.mixed.is_empty() { return (0, 0); }
        let (playing, removed) = (api.now_playing().index, api.queue_removed());
        let there = |index: usize| !removed.get(index).copied().unwrap_or(true);
        let mut hidden = (0, 0);
        for mixed in &self.mixed {
            if mixed.tail == Some(playing) { hidden.0 += usize::from(there(mixed.song)); }
            else if mixed.tail.is_some_and(there) { hidden = (hidden.0 + 1, hidden.1 + 1); }
        }
        hidden
    }

    /// Whether the music stops behind the song that is heard.
    pub fn is_last(&self, api: &Chilpa) -> bool {
        let (last, playing) = (api.stop_after(), api.now_playing().index);
        last.is_some_and(|last| last == playing || self.mixed.iter().any(|m| m.is_at(playing) && m.is_at(last)))
    }

    /// Before the listener goes to the next song: the rest of this one does not come then.
    pub fn before_next(&mut self, api: &mut Chilpa) {
        let playing = api.now_playing().index;
        if let Some(tail) = self.mixed.iter().find(|m| m.song == playing).and_then(|m| m.tail) { take_out(api, tail); }
    }

    /// The program ends: the queue that is saved has the songs of the listener and nothing of ours.
    pub fn leave(&mut self, api: &mut Chilpa) {
        (self.on, self.worker, self.asked) = (false, None, None);
        self.number += 1;
        if let Some(folder) = self.folder.take() {
            if !self.mixed.is_empty() {
                api.stop();
                put_back_everywhere(api, &folder.path);
            }
            folder.spent.store(true, Ordering::Relaxed);
        }
        self.mixed.clear();
    }

    /// One look, after the facade was polled.
    pub fn tick(&mut self, api: &mut Chilpa) -> Turn {
        let mut turn = Turn::default();
        if !self.on && self.mixed.is_empty() { return turn; }
        if self.on {
            if let Err(why) = self.may_be_on(api) {
                self.stop_mixing(api);
                (turn.changed, turn.said) = (true, Some(format!("{} {why}", chilpa_i18n::t("DJ mode is off."))));
            }
        }
        turn.changed |= self.look_at_queue(api);
        while let Some(done) = self.worker.as_ref().and_then(|w| match w.done.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Done::Broken),
        }) {
            turn.changed |= self.take(api, done, &mut turn.said);
        }
        self.ask(api);
        self.let_go();
        turn
    }

    /// Off, and nothing of ours is in the queue any more: the folder goes when the thread is done with it.
    fn let_go(&mut self) {
        if self.on || !self.mixed.is_empty() { return; }
        if let Some(folder) = self.folder.take() { folder.spent.store(true, Ordering::Relaxed); }
    }

    /// Compares the queue with what was put there.
    fn look_at_queue(&mut self, api: &mut Chilpa) -> bool {
        // Another queue plays: in the one that waits nothing of ours may be left.
        let same = |m: &Mixed| api.queue_paths().get(m.song).is_some_and(|path| m.made.song.file == Path::new(path));
        if !self.mixed.iter().all(same) {
            self.forget();
            if let Some(folder) = &self.folder { put_back_everywhere(api, &folder.path); }
            self.clean();
            return true;
        }
        let playing = api.now_playing().index;
        let order = api.queue_order();
        let mut changed = false;

        // What has sounded is the listener's song again.
        while let Some(at) = self.mixed.iter().position(|m| !m.is_at(playing) && !order.contains(&m.song) && !is_out(api, m.song)) {
            let mixed = self.mixed.remove(at);
            put_back(api, &mixed);
            (changed, self.failures) = (true, 0);
        }
        // In the order they stand: first what belongs to the song that plays, then the song behind it.
        let mut due: Vec<usize> = Vec::new();
        let mut in_place = true;
        let current = self.mixed.iter().find(|m| m.is_at(playing));
        if let Some(tail) = current.and_then(|m| m.tail).filter(|tail| *tail != playing) { due.push(tail); }
        if let Some(next) = self.mixed.iter().find(|m| !m.is_at(playing)) {
            in_place = next.behind == playing || !next.change && current.is_some_and(|m| m.is_at(next.behind));
            due.extend([Some(next.song), next.tail].into_iter().flatten());
        }
        let ahead = order.iter().filter(|i| **i != playing).take(due.len());
        if !(in_place && due.iter().eq(ahead)) {
            self.start_over(api);
            changed = true;
        } else if self.asked.as_ref().is_some_and(|a| a.behind != playing && !self.mixed.iter().any(|m| m.is_at(a.behind) && m.is_at(playing))) {
            self.forget();
        }
        // "Stop after this song" means the whole song.
        let whole = self.mixed.iter().find(|m| m.song == playing).and_then(|m| if m.tail.is_some() { m.tail } else { None });
        if let Some(tail) = whole.filter(|_| api.stop_after() == Some(playing)) { api.set_stop_after(Some(tail)); }
        if changed { self.clean(); }
        changed
    }

    /// Nothing that is under way is wanted any more.
    fn forget(&mut self) {
        self.number += 1;
        self.asked = None;
        for mixed in &mut self.mixed { mixed.next = None; }
        if let Some(worker) = &self.worker { worker.stop.store(true, Ordering::Relaxed); }
    }

    /// Puts back what has not sounded yet. The song that plays goes on to its own end.
    fn start_over(&mut self, api: &mut Chilpa) {
        self.forget();
        let playing = api.now_playing().index;
        let (now, later): (Vec<Mixed>, Vec<Mixed>) = std::mem::take(&mut self.mixed).into_iter().partition(|m| m.is_at(playing));
        self.mixed = now;
        for mixed in &later { put_back(api, mixed); }
        if let Some(current) = self.mixed.first_mut().filter(|m| m.song == playing) {
            let rest = current.made.tail.as_ref().map(|part| part.file.display().to_string());
            match (rest, current.tail.filter(|tail| !is_out(api, *tail))) {
                (Some(_), Some(tail)) => arrange(api, &[tail]),
                // It went when the next song took its place.
                (Some(rest), None) => current.tail = add(api, &[rest]).inspect(|tail| arrange(api, &[*tail])),
                (None, _) => {}
            }
        }
        self.clean();
    }

    /// Asks for the next file when none is ready and there is something to make it from.
    fn ask(&mut self, api: &mut Chilpa) {
        if !self.on || self.asked.is_some() || self.worker.is_none() { return; }
        let now = api.now_playing();
        let (playing, path) = (now.index, now.path.clone());
        if !now.playing || now.live || path.is_empty() || api.stop_after().is_some() { return; }
        if self.mixed.iter().any(|m| !m.is_at(playing)) { return; }
        let current = self.mixed.first();
        if current.is_none() {
            // The set sounds like the song it begins behind.
            let Some(rate) = now.quality.rate_hz.filter(|rate| *rate >= 8_000) else { return };
            let sample = match now.quality.bits {
                Some(8..=16) => SampleOut::I16,
                Some(..=24) => SampleOut::I24,
                _ => SampleOut::F32,
            };
            self.sound = Some(Sound { rate: std::iter::successors(Some(rate), |r| Some(r / 2)).find(|r| *r <= FASTEST).unwrap_or(rate), sample });
        }
        let Some(sound) = self.sound else { return };
        let order = api.queue_order();
        let Some(front) = self.front(&order, playing) else { return };
        // Cheap questions first: the rows are read only when there is something to ask.
        if api.queue_paths().get(front).is_none_or(|path| !self.can_mix(path)) { return; }
        let songs = upcoming(api, front);
        let Some((song, row)) = songs.first().cloned().filter(|(song, _)| *song == front) else { return };
        let change = current.is_some_and(|m| m.song == playing && m.next == Some(front));
        // A song that has a file is always followed by a change: when the thread has lost its place, the set begins again.
        let entries: Vec<Entry> = songs.iter().take_while(|(_, row)| self.can_mix(&row.path)).take(WINDOW + 1).map(|(i, row)| entry(*i, row)).collect();
        let Some((first, next)) = entries.split_first() else { return };
        let begin = (!change).then(|| Box::new((first.clone(), sound)));
        let before = (!self.begun && current.is_none()).then(|| PathBuf::from(path));
        self.number += 1;
        let job = Job::Make { number: self.number, song: song as u64, before, begin, next: next.to_vec() };
        if self.worker.as_ref().is_some_and(|w| w.jobs.send(job).is_ok()) {
            self.begun = true;
            self.asked = Some(Asked { song, row, behind: playing, change });
        }
    }

    /// The first song behind the one that plays that is the listener's own.
    fn front(&self, order: &[usize], playing: usize) -> Option<usize> {
        order.iter().copied().find(|i| *i != playing && !self.mixed.iter().any(|m| m.is_at(*i)))
    }

    fn can_mix(&self, path: &str) -> bool {
        let file = Path::new(path);
        let kind = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        file.is_absolute() && !self.as_they_are.contains(path) && !PLAYED_AS_THEY_ARE.contains(&kind.as_str())
    }

    /// An answer of the thread. True when the queue changed.
    fn take(&mut self, api: &mut Chilpa, done: Done, said: &mut Option<String>) -> bool {
        let number = match &done {
            Done::Ready { voices } => {
                self.voices = *voices;
                if !voices { *said = Some(chilpa_i18n::t("DJ mode has no models, so the changes are plain. The guide says how to get them.")); }
                return false;
            }
            Done::Broken => {
                self.stop_mixing(api);
                *said = Some(chilpa_i18n::t("DJ mode stopped because of a fault. The music goes on without it."));
                return true;
            }
            Done::Made { number, .. } | Done::AsItIs { number } | Done::Lost { number } | Done::Failed { number, .. } => *number,
        };
        let asked = if number == self.number { self.asked.take() } else { None };
        let Some(asked) = asked else {
            if let Done::Made { made, .. } = done { remove_files(&made); }
            return false;
        };
        match done {
            Done::Made { made, next, .. } => {
                if let Err(made) = self.put_in(api, &asked, *made, next.and_then(|n| usize::try_from(n).ok())) {
                    remove_files(&made);
                    // The thread is a song further than the queue: the change out of this one is lost.
                    if let Some(current) = self.mixed.first_mut() { current.next = None; }
                    return false;
                }
                true
            }
            Done::Failed { why, .. } => {
                self.failures += 1;
                if let Some(current) = self.mixed.first_mut() { current.next = None; }
                if self.failures < FAILURES {
                    self.as_they_are.insert(asked.row.path);
                    return false;
                }
                self.stop_mixing(api);
                *said = Some(chilpa_i18n::t_args("DJ mode is off: {}", &[&why]));
                true
            }
            answer => {
                if let Some(current) = self.mixed.first_mut() { current.next = None; }
                if matches!(answer, Done::AsItIs { .. }) { self.as_they_are.insert(asked.row.path); }
                false
            }
        }
    }

    /// Puts the files of a song in its place. Gives them back when the music has gone on in the meantime.
    fn put_in(&mut self, api: &mut Chilpa, asked: &Asked, made: Made, next: Option<usize>) -> Result<(), Made> {
        let now = api.now_playing();
        let (playing, left) = (now.index, now.total_seconds - now.seconds);
        let order = api.queue_order();
        let front = self.front(&order, playing);
        let current = self.mixed.first();
        let in_time = now.playing && left >= TOO_LATE && front == Some(asked.song);
        let in_place = if asked.change { current.is_some_and(|m| m.song == playing) } else { current.is_none_or(|m| m.is_at(playing)) };
        if !(in_time && in_place) || api.stop_after() == Some(playing) { return Err(made); }

        let files: Vec<String> = [Some(&made.song), made.tail.as_ref()].into_iter().flatten().map(|part| part.file.display().to_string()).collect();
        self.write_down(&files, &asked.row.path);
        let Some(song) = add(api, &files) else { return Err(made) };
        let tail = made.tail.as_ref().map(|_| song + 1);
        let rest = self.mixed.first().and_then(|m| m.tail).filter(|tail| *tail != playing);
        // The rest of the song that plays goes only when what follows in its place is there.
        let keep = if asked.change { None } else { rest };
        let places: Vec<usize> = [keep, Some(song), tail, next].into_iter().flatten().collect();
        arrange(api, &places);
        if let Some(rest) = rest.filter(|_| asked.change) {
            take_out(api, rest);
            if let Some(current) = self.mixed.first_mut() { current.tail = None; }
        }
        if api.stop_after() == Some(asked.song) { api.set_stop_after(Some(song)); }
        take_out(api, asked.song);
        self.mixed.push(Mixed { song, tail, made, row: asked.row.clone(), next, behind: asked.behind, change: asked.change });
        Ok(())
    }

    /// Writes down which song the files stand for, before they are in a queue that Chilpa saves.
    fn write_down(&self, files: &[String], song: &str) {
        let Some(folder) = &self.folder else { return };
        let list = folder.path.join(LIST);
        let mut songs = read_list(&list);
        songs.retain(|file, _| Path::new(file).exists());
        songs.extend(files.iter().map(|file| (file.clone(), song.to_string())));
        let _ = serde_json::to_vec(&songs).map(|text| std::fs::write(list, text));
    }

    /// Deletes the files nothing in the queue needs.
    fn clean(&self) {
        let Some(folder) = &self.folder else { return };
        let used: HashSet<&Path> = self.mixed.iter().flat_map(|m| [Some(&m.made.song), m.made.tail.as_ref()]).flatten().map(|part| part.file.as_path()).collect();
        for file in read_list(&folder.path.join(LIST)).keys().map(Path::new) {
            if !used.contains(file) && file.starts_with(&folder.path) { let _ = std::fs::remove_file(file); }
        }
    }
}

/// The verdict on the sound of a file of ours: it is not the listener's file any more, whatever the way to the output did.
pub fn mark_sound(status: &mut String, summary: &mut String, processing: &mut String) {
    let name = chilpa_i18n::t("DJ mode");
    if status == "processed" && !processing.is_empty() {
        *processing = format!("{name}, {processing}");
        return;
    }
    if status != "unchanged" { return; }
    (*status, *summary, *processing) = ("processed".to_string(), chilpa_i18n::t("Changed"), name);
}

fn remove_files(made: &Made) {
    for part in [Some(&made.song), made.tail.as_ref()].into_iter().flatten() { let _ = std::fs::remove_file(&part.file); }
}

fn entry(index: usize, row: &TrackRow) -> Entry {
    Entry {
        id: index as u64,
        file: PathBuf::from(&row.path),
        album: u64::try_from(row.album_id).ok().filter(|id| *id > 0 && row.number > 0).map(|id| (id, u32::from(row.disc.max(1)) * 1000 + u32::from(row.number))),
        title: row.title.clone(),
        artist: row.artist.clone(),
        album_title: row.album.clone(),
    }
}

/// The place in the facade's list a row's key stands for.
pub fn place_of(key: &str) -> Option<usize> { key.rsplit(':').next()?.parse().ok() }

/// The songs of the playing queue from the row `front` on, each with its place.
fn upcoming(api: &mut Chilpa, front: usize) -> Vec<(usize, TrackRow)> {
    let Some(active) = active_queue(api) else { return Vec::new() };
    let (rows, keys) = api.listen_rows(active, "", true);
    let songs = rows.into_iter().zip(keys).filter_map(|(row, key)| match row {
        TrackEntry::Track(row) => Some((place_of(&key)?, row)),
        TrackEntry::Header(_) => None,
    });
    songs.skip_while(|(place, _)| *place != front).take(WINDOW + 1).collect()
}

fn active_queue(api: &Chilpa) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(&api.listen_json()).ok()?["active"].as_str()?.parse().ok().filter(|id| *id != 0)
}

/// The key of a row of the queue that plays.
fn key_of(api: &mut Chilpa, place: usize) -> Option<String> {
    let mut known = api.listen_playing_key();
    if known.is_empty() {
        let active = active_queue(api)?;
        known = api.listen_rows(active, "", true).1.into_iter().find(|key| !key.is_empty())?;
    }
    known.rsplit_once(':').map(|(queue, _)| format!("{queue}:{place}"))
}

fn is_out(api: &Chilpa, place: usize) -> bool { api.queue_removed().get(place).copied().unwrap_or(place >= api.queue_paths().len()) }

fn take_out(api: &mut Chilpa, place: usize) -> bool {
    !is_out(api, place) && key_of(api, place).is_some_and(|key| api.listen_row_action(&key, "remove", ""))
}

/// Adds files to the queue that plays, without starting anything. The place of the first; they stand behind each other.
fn add(api: &mut Chilpa, files: &[String]) -> Option<usize> {
    let before = api.queue_paths().len();
    if api.now_playing().playing {
        api.play_next_here(files);
    } else {
        let active = active_queue(api)?;
        api.listen_add(active, files);
    }
    let added = api.queue_paths().get(before..)?;
    if added == files { return Some(before); }
    // Not all of them were taken. Half a song is none.
    for place in before..api.queue_paths().len() { take_out(api, place); }
    None
}

/// Lets these rows follow the one that plays, in this order.
fn arrange(api: &mut Chilpa, places: &[usize]) {
    for (n, place) in places.iter().enumerate() {
        let Some(there) = api.queue_order().get(n + 1).copied().filter(|there| there != place) else { continue };
        if let (Some(key), Some(target)) = (key_of(api, *place), key_of(api, there)) { api.listen_row_action(&key, "move", &target); }
    }
}

/// The listener's song takes the place of our files. When the listener took ours out, the song stays out.
fn put_back(api: &mut Chilpa, mixed: &Mixed) {
    if !is_out(api, mixed.song) {
        if let Some(place) = add(api, std::slice::from_ref(&mixed.row.path)) {
            if let (Some(key), Some(target)) = (key_of(api, place), key_of(api, mixed.song)) {
                api.listen_row_action(&key, "move", &target);
                // It went before ours. When nothing plays, the queue may stand at ours and then goes on with what is behind it.
                if !api.now_playing().playing { api.listen_row_action(&key, "move", &target); }
            }
            if api.stop_after().is_some_and(|last| mixed.is_at(last)) { api.set_stop_after(Some(place)); }
        }
        take_out(api, mixed.song);
    }
    if let Some(tail) = mixed.tail { take_out(api, tail); }
}

/// Puts the listener's songs in place of the files in `folder`, in every queue there is. For a queue that does not play.
fn put_back_everywhere(api: &mut Chilpa, folder: &Path) {
    let songs = read_list(&folder.join(LIST));
    let ours = |path: &str| Path::new(path).starts_with(folder);
    let lists: serde_json::Value = serde_json::from_str(&api.listen_json()).unwrap_or_default();
    let ids: Vec<u64> = lists["tabs"].as_array().into_iter().flatten().filter_map(|tab| tab["id"].as_str()?.parse().ok()).collect();
    for id in ids {
        let mut before = String::new();
        // Every round takes one row out.
        for _ in 0..api.listen_paths(id).iter().filter(|path| ours(path)).count() {
            let find = |api: &mut Chilpa, want: &dyn Fn(&str) -> bool| {
                let (rows, keys) = api.listen_rows(id, "", true);
                let mut found = rows.into_iter().zip(keys).filter_map(|(row, key)| match row {
                    TrackEntry::Track(row) if want(&row.path) => Some((row.path, key)),
                    _ => None,
                });
                let first = found.next();
                (first.clone(), found.last().or(first))
            };
            let (Some((path, key)), _) = find(api, &ours) else { break };
            // The rest of a song follows its first part, and both stand for one.
            let song = songs.get(&path).filter(|song| **song != before).cloned();
            if let Some(song) = song {
                let count = api.listen_paths(id).len();
                api.listen_add(id, std::slice::from_ref(&song));
                if api.listen_paths(id).len() > count {
                    if let (_, Some((_, added))) = find(api, &|path| path == song) {
                        // Before it, and then behind it: when ours is where the queue stands, the song is that then.
                        api.listen_row_action(&added, "move", &key);
                        api.listen_row_action(&added, "move", &key);
                    }
                }
                before = song;
            }
            if !api.listen_row_action(&key, "remove", "") {
                // Chilpa keeps the row a paused queue waits at. Stopped it lets go of it, and Play goes on behind it.
                if !api.now_playing().paused { break; }
                api.stop();
                if !api.listen_row_action(&key, "remove", "") { break; }
            }
        }
    }
}

fn read_list(list: &Path) -> HashMap<String, String> {
    std::fs::read(list).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn all_folders() -> PathBuf { chilpa_dirs::cache().join("chiltuipa").join("dj") }

/// The folders of runs that are over and did not end by themselves.
fn left_behind() -> Vec<PathBuf> {
    let Ok(folders) = std::fs::read_dir(all_folders()) else { return Vec::new() };
    let over = |path: &PathBuf| File::open(path.join(LOCK)).is_ok_and(|lock| lock.try_lock().is_ok());
    folders.flatten().map(|entry| entry.path()).filter(over).collect()
}

fn new_folder() -> std::io::Result<Folder> {
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let path = all_folders().join(format!("{}-{}", std::process::id(), RUNS.fetch_add(1, Ordering::Relaxed)));
    // Of a process that had the same number.
    let _ = std::fs::remove_dir_all(&path);
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&path)?;
    let lock = File::create(path.join(LOCK))?;
    lock.try_lock().map_err(std::io::Error::other)?;
    Ok(Folder { path, spent: AtomicBool::new(false), _lock: lock })
}

fn start_worker(folder: Arc<Folder>) -> std::io::Result<Worker> {
    let (jobs, waiting) = channel();
    let (told, done) = channel();
    let (stop, quit) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let worker = Worker { jobs, done, stop: stop.clone(), quit: quit.clone() };
    std::thread::Builder::new().name("dj".to_string()).spawn(move || {
        // A fault in here ends the thread. Its channel is closed then, and the music goes on without it.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&folder.path, &waiting, &told, &stop, &quit)));
        drop(folder);
    })?;
    Ok(worker)
}

/// The models that are there and can be read.
fn read_models() -> Models {
    let bytes = |model| load(model, None).ok().map(|loaded| loaded.bytes);
    Models {
        beats: bytes(Model::Beats).and_then(|bytes| BeatsModel::read(&bytes).ok()),
        voices: bytes(Model::Voices).and_then(|bytes| VoicesModel::read(&bytes).ok()),
    }
}

fn work(folder: &Path, waiting: &Receiver<Job>, told: &Sender<Done>, stop: &Arc<AtomicBool>, quit: &AtomicBool) {
    let models = read_models();
    if told.send(Done::Ready { voices: models.beats.is_some() && models.voices.is_some() }).is_err() { return; }
    let mut set = SetMaker::new(folder.to_path_buf(), Sound { rate: 44_100, sample: SampleOut::I16 }, models, stop.clone());
    let mut later: Vec<PathBuf> = Vec::new();
    loop {
        // With nothing to do it looks at the songs that come, so that there is a choice the next time.
        let job = match waiting.try_recv() {
            Ok(job) => job,
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => match later.pop() {
                Some(file) => {
                    let _ = set.look(&file);
                    continue;
                }
                None => match waiting.recv() {
                    Ok(job) => job,
                    Err(_) => return,
                },
            },
        };
        if quit.load(Ordering::Relaxed) { return; }
        stop.store(false, Ordering::Relaxed);
        let Job::Make { number, song, before, begin, next } = job;
        later = next.iter().rev().map(|entry| entry.file.clone()).filter(|file| !set.is_known(file)).collect();
        let done = make(&mut set, number, song, before, begin.map(|b| *b), &next);
        if quit.load(Ordering::Relaxed) || told.send(done).is_err() { return; }
        let keep: Vec<&Path> = next.iter().map(|entry| entry.file.as_path()).chain(set.current().map(|entry| entry.file.as_path())).collect();
        let keep: Vec<PathBuf> = keep.into_iter().map(Path::to_path_buf).collect();
        set.keep_only(&keep.iter().map(PathBuf::as_path).collect::<Vec<_>>());
    }
}

fn make(set: &mut SetMaker, number: u64, song: u64, before: Option<PathBuf>, begin: Option<(Entry, Sound)>, next: &[Entry]) -> Done {
    if let Some(before) = before { set.as_loud_as(&before); }
    if let Some((first, sound)) = begin {
        set.sounds_like(sound);
        if set.begin(first).is_err() { return Done::AsItIs { number }; }
    }
    let Some(current) = set.current().cloned().filter(|current| current.id == song) else { return Done::Lost { number } };
    // The song in front at least is looked at; of the others those that are known by now can be chosen.
    let follows = next.first().is_some_and(|front| set.look(&front.file).is_ok());
    let next = if follows { next.get(set.choose(&current, next)).cloned() } else { None };
    let place = next.as_ref().map(|entry| entry.id);
    match set.make(next) {
        Ok(made) => Done::Made { number, made: Box::new(made), next: place },
        Err(why) => Done::Failed { number, why: why.to_string() },
    }
}
