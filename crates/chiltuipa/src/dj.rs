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
//! - The order is the listener's too. A song that was moved up because of its tempo is written down with the songs it
//!   went past, and goes back behind them when it has not sounded by the time the mix is put back.
//! - A change that the listener wants otherwise is written while the one that is ready stays where it is, and takes its place
//!   only when it is there. Only "now" leaves the file that plays before its end, as the key for the next song does.
//! - A song that is left out goes at once, before the file that takes its place is written: whatever happens to that file,
//!   the song does not play. Until it is there the rest of the song that plays follows, as always when nothing is ready.
//! - Only songs that were in the queue already come into it again, so a rule about what may play holds as before.
//! - No file name is used twice: each thread writes into a folder of its own, because a file of the one before it may still
//!   play when DJ mode is switched on again.
//! - The files are in a folder of this run that is locked. What a run that was killed left in a saved queue is put back
//!   when the next one starts.

use crate::app::Playing;
use chilpa_api::{Chilpa, NowPlaying, Repeat, TrackEntry, TrackRow};
use chilpa_chiltuipa_dj_models::{load, Model};
use chilpa_chiltuipa_dj_stream::set::{self, BeatsModel, BEATS_THREAD, Entry, Kind, Made, Models, Part, Reason, SetMaker, Sound, VoicesModel};
use chilpa_chiltuipa_dj_stream::SampleOut;
use chilpa_chiltuipa_remote::state::DjState;
use chilpa_chiltuipa_timers::clock;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// From so many songs the one that comes next is chosen.
const WINDOW: usize = 8;
/// The next file is not put behind a song any more that ends within this many seconds: it may be opening already.
const TOO_LATE: f64 = 1.5;
/// A change that is wanted now is given so many seconds to be written in, until it is known how long that takes here.
const WRITING: f64 = 3.0;
/// A song that was started is waited for so long, to go to a place in it.
const STARTING: Duration = Duration::from_secs(5);
/// So often it is tried again with twice the time.
const TRIES: u32 = 3;
/// After so many songs in a row that could not be written something is wrong, and not with the songs.
const FAILURES: u32 = 3;
/// A higher rate is halved: nobody hears it in a mix, and the files would be large.
const FASTEST: u32 = 96_000;
/// The name of the switch when a window asks its player for it.
pub const KEY: &str = "dj";
/// The name of the list, in the folder of a run, that says which song each file stands for.
const LIST: &str = "songs.json";
const LOCK: &str = "lock";
const THREAD: &str = "dj";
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

/// What the listener can want of the change that comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Now,
    Later,
    /// Another kind of change.
    Other,
    /// The song that comes next is left out.
    Skip,
}

impl Wish {
    /// The word for it behind `:dj`.
    pub fn named(word: &str) -> Option<Wish> {
        Some(match word {
            "now" => Wish::Now,
            "later" => Wish::Later,
            "other" => Wish::Other,
            "skip" => Wish::Skip,
            _ => return None,
        })
    }
}

/// What comes, in words for the listener.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Coming {
    pub on: bool,
    /// The next song is being written.
    pub preparing: bool,
    pub title: String,
    pub artist: String,
    /// What kind of change it is, and why this one. Without a reason the next song just follows.
    pub how: String,
    pub why: String,
    /// The place in the song that is heard at which the change begins, in seconds.
    pub at: Option<f64>,
}

impl Coming {
    /// What the listener is told beside the song: that DJ mode is on, and what comes.
    pub fn words(&self) -> String {
        match (self.on, self.preparing) {
            (false, _) => String::new(),
            (_, true) => chilpa_i18n::t("DJ mode, preparing the next song"),
            _ if self.title.is_empty() => chilpa_i18n::t("DJ mode"),
            _ => chilpa_i18n::t_args("DJ mode, next: {}", &[&self.title]),
        }
    }
}

impl From<Coming> for DjState {
    fn from(c: Coming) -> DjState {
        let at_ms = c.at.map(|at| (at.max(0.0) * 1000.0) as u64);
        DjState { on: c.on, preparing: c.preparing, title: c.title, artist: c.artist, how: c.how, why: c.why, at_ms }
    }
}

impl From<DjState> for Coming {
    fn from(s: DjState) -> Coming {
        let at = s.at_ms.map(|ms| ms as f64 / 1000.0);
        Coming { on: s.on, preparing: s.preparing, title: s.title, artist: s.artist, how: s.how, why: s.why, at }
    }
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

impl Heard {
    /// Puts the song in place of the file, for everything that shows what plays: the window and the desktop's media controls.
    pub fn show(self, shown: &mut Playing) {
        shown.path = self.row.path;
        shown.title = self.row.title;
        shown.artist = self.row.artist;
        shown.album = self.row.album;
        shown.artwork = self.row.artwork_path;
        shown.seconds = self.seconds.floor();
        shown.total = self.total.floor();
        shown.bit_perfect = false;
    }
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
    /// That song and its length, when its file may begin with more of it than the change.
    before: Option<(TrackRow, f64)>,
}

impl Mixed {
    fn is_at(&self, index: usize) -> bool { self.song == index || self.tail == Some(index) }

    /// The part of the song that the row at `index` is, when it is one.
    fn part(&self, index: usize) -> &Part { self.made.tail.as_ref().filter(|_| self.song != index).unwrap_or(&self.made.song) }

    /// The song before and where it is, as long as the change has not begun and only that song is heard.
    fn still_before(&self, index: usize, seconds: f64) -> Option<Heard> {
        let ((row, total), opening) = (self.before.as_ref()?, self.made.opening?);
        (self.song == index && seconds < opening.begin).then(|| Heard { row: row.clone(), seconds: opening.place + seconds, total: *total })
    }
}

/// What was heard when the back key was pressed.
pub struct Pressed {
    /// The row that played.
    played: usize,
    /// The file of the song before, when that one was still heard.
    before: Option<String>,
}

/// A song that was moved up because its tempo fits, and has not sounded yet.
struct Moved {
    place: usize,
    song: String,
    /// The songs that stood before it, in their order.
    over: Vec<String>,
}

/// What a run writes down beside its files: the song each file stands for, and the songs moved up with those they went
/// past, in the order that was done.
type Notes = (HashMap<String, String>, Vec<(String, Vec<String>)>);

/// What the thread was asked for.
struct Asked {
    /// The place of the song that is made, and the song.
    song: usize,
    row: TrackRow,
    /// What played then. The files go behind it.
    behind: usize,
    /// The song goes on with a change from what plays; else it follows at the end.
    change: bool,
    since: Instant,
    /// The listener wants another change than the one that is ready.
    again: Option<Again>,
}

/// A change that is written once more.
struct Again {
    wish: Wish,
    /// The song that is heard, and its length.
    heard: Option<(TrackRow, f64)>,
    /// How often it came too late already.
    late: u32,
}

impl Again {
    fn new(wish: Wish) -> Again { Again { wish, heard: None, late: 0 } }
}

/// What the songs of a set are made as loud as.
enum Loud {
    /// The song it begins behind.
    Song(PathBuf),
    /// The set that was switched off while one of its songs plays, in LUFS.
    Set(f64),
}

enum Job {
    Make {
        number: u64,
        /// The place of the song that is made.
        song: u64,
        /// For a thread that does not know it yet.
        loud: Option<Loud>,
        /// The set begins (again) with this song.
        begin: Option<Box<(Entry, Sound)>>,
        /// It does not begin with it: the change into it is planned once more.
        again: Option<Box<(set::Playing, set::Wish)>>,
        next: Vec<Entry>,
        /// What is known about these is kept too: the change between them may be wanted otherwise.
        keep: Vec<PathBuf>,
    },
}

enum Done {
    Ready { voices: bool },
    Made { number: u64, made: Box<Made>, next: Option<u64> },
    /// The song cannot be mixed.
    AsItIs { number: u64 },
    /// There is no change as the listener wants it. The set is where it was.
    NoOther { number: u64 },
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
        for done in self.done.try_iter() { remove_unwanted(&done); }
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
    moved: Vec<Moved>,
    /// Songs that are played as they are, by their path.
    as_they_are: HashSet<String>,
    sound: Option<Sound>,
    /// The thread knows the loudness of the set: it answered since it was told. A job that was stopped may have ended before.
    begun: bool,
    failures: u32,
    voices: bool,
    /// How long it took to write a song, in seconds.
    writing: Option<f64>,
    /// The row that plays and the second of its file at which the next song's file goes on, when that is before its end.
    jump: Option<(usize, f64)>,
    /// The row that was just started, the second of its file to go to, and when that was asked.
    start: Option<(usize, f64, Instant)>,
    /// The kinds of change the listener did not want between these two songs.
    unwanted: (String, String, Vec<Kind>),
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

    /// What was asked for in a word: `on`, `off`, `toggle`, or a [`Wish`]. The sentence for the listener.
    pub fn switch(&mut self, api: &mut Chilpa, to: &str) -> Result<String, String> {
        match (to, Wish::named(to)) {
            (_, Some(wish)) => self.want(api, wish),
            ("on", _) => self.switch_on(api),
            ("off", _) => Ok(self.switch_off(api)),
            ("toggle", _) if self.on => Ok(self.switch_off(api)),
            ("toggle", _) => self.switch_on(api),
            _ => Err(usage()),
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
    pub fn words(&self, index: usize, seconds: f64) -> String {
        if !self.on { return String::new(); }
        match self.next(index, seconds) {
            Some(next) => chilpa_i18n::t_args("DJ mode, next: {}", &[&next.row.title]),
            None if self.asked.is_some() => chilpa_i18n::t("DJ mode, preparing the next song"),
            None => chilpa_i18n::t("DJ mode"),
        }
    }

    /// The song that comes next, when it is ready.
    fn next(&self, index: usize, seconds: f64) -> Option<&Mixed> {
        self.mixed.iter().find(|m| !m.is_at(index) || m.still_before(index, seconds).is_some())
    }

    /// What the page of DJ mode says about the next change.
    pub fn coming(&self, api: &Chilpa) -> Coming {
        if !self.on { return Coming::default(); }
        let now = api.now_playing();
        let mut coming = Coming { on: true, ..Coming::default() };
        if !now.playing { return coming; }
        if let Some(next) = self.next(now.index, now.seconds) {
            (coming.title, coming.artist) = (next.row.title.clone(), next.row.artist.clone());
            match next.made.opening.filter(|_| next.change) {
                Some(opening) => {
                    (coming.how, coming.why) = (next.made.kind.map(how).unwrap_or_default(), why(opening.why));
                    coming.at = Some(opening.place + opening.begin);
                }
                None => {
                    coming.how = chilpa_i18n::t("the next song follows at the end of this one");
                    coming.at = Some(self.heard(now.index, now.seconds).map_or(now.total_seconds, |heard| heard.total)).filter(|at| *at > 0.0);
                }
            }
        } else if let Some(asked) = &self.asked {
            coming.preparing = true;
            (coming.title, coming.artist) = (asked.row.title.clone(), asked.row.artist.clone());
        }
        coming
    }

    /// The song that is heard when the row at `index` plays and is at `seconds`, or `None`: it is no file of ours.
    pub fn heard(&self, index: usize, seconds: f64) -> Option<Heard> {
        let mixed = self.mixed.iter().find(|m| m.is_at(index))?;
        if let Some(before) = mixed.still_before(index, seconds) { return Some(before); }
        let part = mixed.part(index);
        Some(Heard { row: mixed.row.clone(), seconds: part.place(seconds).min(mixed.made.length), total: mixed.made.length })
    }

    /// The second of the file that plays for a place in its song. A place that is not in the file is the nearest one in
    /// it: behind it comes the change, which is not jumped over.
    pub fn second(&self, index: usize, place: f64) -> Option<f64> {
        let mixed = self.mixed.iter().find(|m| m.is_at(index))?;
        let part = mixed.part(index);
        Some(part.second(place.max(part.place(0.0))).unwrap_or((part.seconds - 0.5).max(0.0)))
    }

    /// Goes to this place in the song that is heard.
    pub fn seek(&self, api: &mut Chilpa, place: f64) {
        let (index, seconds) = (api.now_playing().index, api.now_playing().seconds);
        let mixed = self.mixed.iter().find(|m| m.still_before(index, seconds).is_some());
        let second = match mixed.and_then(|m| m.made.opening) {
            Some(opening) => (place - opening.place).clamp(0.0, opening.begin),
            None => self.second(index, place).unwrap_or(place),
        };
        api.seek(second);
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

    /// Before the listener goes to the next song: the rest of this one does not come then. True when it is there already:
    /// its file plays, and the song before it was heard to its change.
    pub fn before_next(&mut self, api: &mut Chilpa) -> bool {
        self.jump = None;
        if self.begin_change(api) { return true; }
        let playing = api.now_playing().index;
        if let Some(tail) = self.mixed.iter().find(|m| m.song == playing).and_then(|m| m.tail) { take_out(api, tail); }
        false
    }

    /// The next song's file plays already, but the song before it is still heard: on to the change. False when it is not so.
    fn begin_change(&self, api: &mut Chilpa) -> bool {
        let (index, seconds) = (api.now_playing().index, api.now_playing().seconds);
        let Some(opening) = self.mixed.iter().find(|m| m.still_before(index, seconds).is_some()).and_then(|m| m.made.opening) else { return false };
        api.seek(opening.begin);
        true
    }

    /// What is heard when the back key is pressed, for [`Dj::after_back`].
    pub fn before_back(&self, api: &Chilpa) -> Pressed {
        let now = api.now_playing();
        let before = self.mixed.iter().find_map(|m| m.still_before(now.index, now.seconds));
        Pressed { played: now.index, before: before.map(|heard| heard.row.path) }
    }

    /// After the back key. When it went to the start of the file that played, which can begin with the end of the song
    /// before, the song that is heard begins again instead; also when the rest of it played, which is a file of its own, and
    /// when the song before was still heard out of that file.
    pub fn after_back(&mut self, api: &mut Chilpa, pressed: Pressed) {
        let played = pressed.played;
        if let Some(path) = pressed.before {
            // Else the key went to that song itself. When its row is gone the file begins again, and with it that song goes on.
            if api.now_playing().index == played {
                if let Some(key) = row_before(api, played, &path) { api.listen_row_action(&key, "play", ""); }
            }
            return;
        }
        let Some((song, rest)) = self.mixed.iter().find(|m| m.is_at(played)).map(|m| (m.song, m.song != played)) else { return };
        let Some(start) = self.second(song, 0.0) else { return };
        if !rest {
            if api.now_playing().index == played { api.seek(start); }
        } else if let Some(key) = key_of(api, song) {
            // A file that was only just started is not there to jump in yet.
            if api.listen_row_action(&key, "play", "") { self.start = Some((song, start, Instant::now())); }
        }
    }

    /// Before the row with this key is played because somebody chose it. A file of ours can begin with the end of the song
    /// before it, which then must not sound: the listener's song goes back into its place. The key of the row to play.
    pub fn before_play(&mut self, api: &mut Chilpa, key: &str) -> String {
        let playing = api.now_playing().index;
        let Some(place) = place_of(key).filter(|place| key_of(api, *place).as_deref() == Some(key)) else { return key.to_string() };
        let Some(song) = self.mixed.iter().find(|m| m.change && m.is_at(place) && !m.is_at(playing)).map(|m| m.song) else { return key.to_string() };
        let back = self.start_over(api).into_iter().find(|(file, _)| *file == song);
        back.and_then(|(_, own)| key_of(api, own)).unwrap_or_else(|| key.to_string())
    }

    /// The program ends: the queue that is saved has the songs of the listener and nothing of ours.
    pub fn leave(&mut self, api: &mut Chilpa) {
        (self.on, self.worker, self.asked) = (false, None, None);
        self.start_over(api);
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
        turn.changed |= self.jump(api);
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
        if self.let_queue_go(api) { return true; }
        let playing = api.now_playing().index;
        let order = api.queue_order();
        let mut changed = false;

        // A song that sounds stays where it was heard.
        let waiting = self.moved.len();
        self.moved.retain(|m| m.place != playing && order.contains(&m.place));
        if self.moved.len() != waiting { self.write_down(&[], ""); }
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
        changed |= self.stop_at_its_end(api, playing);
        if changed { self.clean(); }
        changed
    }

    /// "Stop after this song" means the whole song, so the mark goes to the rest of it. The rest went when the next song took
    /// its place: that song is the listener's again then, and the rest is there. True when the queue changed.
    fn stop_at_its_end(&mut self, api: &mut Chilpa, playing: usize) -> bool {
        if api.stop_after() != Some(playing) { return false; }
        let Some(current) = self.mixed.iter().find(|m| m.song == playing && m.made.tail.is_some()) else { return false };
        let taken = current.tail.is_none() && self.mixed.len() > 1;
        if taken { self.start_over(api); }
        if let Some(tail) = self.mixed.iter().find(|m| m.song == playing).and_then(|m| m.tail) { api.set_stop_after(Some(tail)); }
        taken
    }

    /// When another queue plays: in the one that waits nothing of ours may be left. False when it is still the same.
    fn let_queue_go(&mut self, api: &mut Chilpa) -> bool {
        let same = |m: &Mixed| api.queue_paths().get(m.song).is_some_and(|path| m.made.song.file == Path::new(path));
        if self.mixed.iter().all(same) { return false; }
        self.forget();
        if let Some(folder) = &self.folder { put_back_everywhere(api, &folder.path); }
        self.mixed.clear();
        self.moved.clear();
        self.write_down(&[], "");
        self.clean();
        true
    }

    /// To the place in a song that was just started, and to the next song's file where it goes on. True for the second.
    fn jump(&mut self, api: &mut Chilpa) -> bool {
        let now = api.now_playing();
        let (playing, seconds, sounds) = (now.index, now.seconds, now.playing && !now.paused && !now.loading && now.total_seconds > 0.0);
        if let Some((index, second, since)) = self.start {
            let there = sounds && index == playing;
            if there || since.elapsed() > STARTING { self.start = None; }
            if there { api.seek(second); }
            return false;
        }
        let Some((index, second)) = self.jump else { return false };
        if index != playing || api.stop_after().is_some() {
            self.jump = None;
            return false;
        }
        if !sounds || seconds < second { return false; }
        if !self.before_next(api) { api.next_track(); }
        true
    }

    /// The listener wants another change than the one that comes. The sentence for the listener; what is ready stays until
    /// the other one is there.
    fn want(&mut self, api: &mut Chilpa, wish: Wish) -> Result<String, String> {
        if !self.on { return Err(chilpa_i18n::t("DJ mode is off. :dj switches it on.")); }
        let now = api.now_playing().clone();
        if !now.playing || now.live || now.path.is_empty() { return Err(chilpa_i18n::t("Nothing is playing")); }
        if wish == Wish::Now && self.begin_change(api) { return Ok(now_words()); }
        if self.is_last(api) { return Err(chilpa_i18n::t("The music stops after this song, so no change comes.")); }
        let not_ready = || chilpa_i18n::t("The next song is still being prepared. Try again in a moment.");
        if self.asked.as_ref().is_some_and(|asked| asked.again.is_some()) || self.jump.is_some() { return Err(not_ready()); }
        if self.mixed.iter().any(|m| m.still_before(now.index, now.seconds).is_some()) { return Err(too_late()); }

        let order = api.queue_order();
        let ready = self.mixed.iter().find(|m| !m.is_at(now.index)).map(|m| (m.song, m.row.clone(), m.change));
        let is_ready = ready.is_some();
        let front = self.front(&order, now.index);
        let mut later = front.map(|front| upcoming(api, front)).unwrap_or_default();
        let (place, row, change) = match ready {
            Some(ready) => ready,
            None if later.is_empty() => return Err(chilpa_i18n::t("There is no next song in the queue.")),
            None => {
                let (place, row) = later.remove(0);
                (place, row, self.mixed.first().is_some_and(|m| m.next == Some(place)))
            }
        };
        if wish != Wish::Now {
            let from = self.mixed.first().filter(|m| m.song == now.index).and_then(|m| m.made.cut).filter(|_| change);
            let in_time = now.total_seconds - now.seconds > TOO_LATE + self.writing();
            let than = self.mixed.iter().find(|m| m.song == place).and_then(|m| Some((m.made.opening?, m.made.kind?)));
            if wish == Wish::Skip {
                let left_out = chilpa_i18n::t_args("Left out of the queue: {}", &[&row.title]);
                let next = (!later.is_empty()).then(|| later.remove(0)).filter(|(_, row)| self.can_mix(&row.path));
                // First the song goes, as the listener is told. When the change into the one behind it does not come, that one
                // follows without.
                self.leave_out(api, place);
                if let (Some(from), Some(next)) = (from.filter(|_| in_time), next) {
                    self.write_again(api, next, &later, from, set::Wish::Other(Vec::new()), Again::new(wish));
                }
                return Ok(left_out);
            }
            if !is_ready && self.asked.is_some() { return Err(not_ready()); }
            if !self.can_mix(&row.path) { return Err(no_mix()); }
            let (Some(from), Some((opening, kind))) = (from, than) else {
                return Err(chilpa_i18n::t("The next song follows at the end of this one. Here it can only come now."));
            };
            if !in_time { return Err(too_late()); }
            let (wanted, said) = if wish == Wish::Later {
                (set::Wish::Later(opening.place + opening.begin), chilpa_i18n::t("Looking for a later place."))
            } else {
                let between = (now.path.clone(), row.path.clone());
                if (&self.unwanted.0, &self.unwanted.1) != (&between.0, &between.1) { self.unwanted = (between.0, between.1, Vec::new()); }
                if !self.unwanted.2.contains(&kind) { self.unwanted.2.push(kind); }
                (set::Wish::Other(self.unwanted.2.clone()), chilpa_i18n::t("Looking for another kind of change."))
            };
            return if self.write_again(api, (place, row), &later, from, wanted, Again::new(wish)) { Ok(said) } else { Err(not_ready()) };
        }
        self.want_now(api, (place, row), &later, 0)
    }

    /// The change into this song comes as soon as its file can be written.
    fn want_now(&mut self, api: &mut Chilpa, next: (usize, TrackRow), later: &[(usize, TrackRow)], late: u32) -> Result<String, String> {
        let now = api.now_playing().clone();
        let ours = self.mixed.first().filter(|m| m.is_at(now.index));
        if !self.can_mix(&next.1.path) || ours.is_none() && !self.can_mix(&now.path) {
            return Err(no_mix());
        }
        // Not before the change into the song that is heard is over.
        let over = ours.and_then(|m| Some(m.made.song.place(m.made.opening?.end))).unwrap_or(0.0);
        let heard = self.heard(now.index, now.seconds);
        let (place, total) = heard.map_or((now.seconds, now.total_seconds), |heard| (heard.seconds, heard.total));
        let from = (place + self.writing() * f64::from(1 << late.min(TRIES))).max(over);
        let left = now.total_seconds - now.seconds;
        if from - place > left - TOO_LATE || from > total - TOO_LATE { return Err(too_late()); }
        if self.sound.is_none() || ours.is_none() { self.sound = sound_of(&now); }
        let Some(sound) = self.sound else { return Err(too_late()) };
        let from = (from * f64::from(sound.rate)) as u64;
        if self.write_again(api, next, later, from, set::Wish::Now, Again { late, ..Again::new(Wish::Now) }) { Ok(now_words()) } else { Err(too_late()) }
    }

    /// How long the next file will take, with room to spare.
    fn writing(&self) -> f64 { self.writing.map_or(WRITING, |seconds| seconds * 1.5 + 0.5) }

    /// Asks the thread for the change into `next` as it is wanted now. False when that cannot be asked.
    fn write_again(&mut self, api: &mut Chilpa, next: (usize, TrackRow), later: &[(usize, TrackRow)], from: u64, wanted: set::Wish, again: Again) -> bool {
        let now = api.now_playing().clone();
        let current = self.mixed.first().filter(|m| m.is_at(now.index));
        let (gain, loudness) = current.map_or((1.0, None), |m| (m.made.gain, Some(m.made.loudness)));
        let heard = match current {
            Some(m) => Some((m.row.clone(), m.made.length)),
            None => upcoming(api, now.index).into_iter().next().filter(|(place, _)| *place == now.index).map(|(_, row)| (row, now.total_seconds)),
        };
        let (Some(heard), Some(sound)) = (heard, self.sound) else { return false };
        // What the thread does for the time without a wish only keeps the listener waiting.
        if self.asked.is_some() { self.forget(); }
        let Some(worker) = &self.worker else { return false };
        worker.stop.store(true, Ordering::Relaxed);
        self.number += 1;
        let (song, row) = next;
        let playing = set::Playing { entry: entry(now.index, &heard.0), gain, from };
        let job = Job::Make {
            number: self.number,
            song: song as u64,
            loud: (!self.begun).then(|| loudness.map_or_else(|| Loud::Song(PathBuf::from(&now.path)), Loud::Set)),
            begin: Some(Box::new((entry(song, &row), sound))),
            again: Some(Box::new((playing, wanted))),
            next: later.iter().take_while(|(_, row)| self.can_mix(&row.path)).take(WINDOW).map(|(place, row)| entry(*place, row)).collect(),
            keep: vec![PathBuf::from(&heard.0.path), PathBuf::from(&row.path)],
        };
        if worker.jobs.send(job).is_err() { return false; }
        self.asked = Some(Asked { song, row, behind: now.index, change: true, since: Instant::now(), again: Some(Again { heard: Some(heard), ..again }) });
        true
    }

    /// Takes the next song out of the queue, whether it is ready or not.
    fn leave_out(&mut self, api: &mut Chilpa, place: usize) {
        let back = self.start_over(api);
        take_out(api, own_place(&back, place));
    }

    /// An answer to what the listener wanted. True when the queue changed.
    fn take_again(&mut self, api: &mut Chilpa, mut asked: Asked, again: Again, done: Done, said: &mut Option<String>) -> bool {
        let Done::Made { made, next, .. } = done else {
            if !matches!(done, Done::NoOther { .. }) {
                // The thread has lost its place.
                for mixed in &mut self.mixed { mixed.next = None; }
            }
            *said = Some(match again.wish {
                Wish::Later => chilpa_i18n::t("The change cannot come later: the song ends there."),
                Wish::Other => {
                    // The next wish begins with the first one again.
                    self.unwanted.2.clear();
                    chilpa_i18n::t("No other kind of change fits these two songs.")
                }
                Wish::Now => too_late(),
                // The song is out already, and the next one follows at the end.
                Wish::Skip => return false,
            });
            return false;
        };
        let now = api.now_playing().clone();
        let heard = self.heard(now.index, now.seconds).map_or(now.seconds, |heard| heard.seconds);
        // Where the file that plays is left: for "now" before its end.
        let leaves = made.opening.map_or(0.0, |opening| opening.place);
        let late = again.wish == Wish::Now && heard > leaves || now.total_seconds - now.seconds < TOO_LATE;
        // The place for it is behind the one where the file that plays ends: then the change that is ready comes sooner.
        let ends = self.mixed.first().filter(|m| m.is_at(now.index)).map_or(now.total_seconds, |m| m.part(now.index).place(m.part(now.index).seconds));
        if again.wish == Wish::Now && leaves > ends {
            remove_files(&made);
            for mixed in &mut self.mixed { mixed.next = None; }
            *said = Some(too_late());
            return false;
        }
        if late || now.index != asked.behind {
            remove_files(&made);
            for mixed in &mut self.mixed { mixed.next = None; }
            if again.wish == Wish::Now && now.index == asked.behind && again.late < TRIES {
                let later = self.front(&api.queue_order(), now.index).map(|front| upcoming(api, front)).unwrap_or_default();
                let later: Vec<_> = later.into_iter().filter(|(place, _)| *place != asked.song).collect();
                if self.want_now(api, (asked.song, asked.row), &later, again.late + 1).is_ok() { return false; }
            }
            if again.wish != Wish::Skip { *said = Some(too_late()); }
            return false;
        }
        // Now the one that was ready goes, and this one takes its place.
        let back = self.start_over(api);
        asked.song = own_place(&back, asked.song);
        self.bring_up(api, asked.song);
        let wish = again.wish;
        match self.put_in(api, &asked, made, next.and_then(|n| usize::try_from(n).ok())) {
            Ok(()) => {
                if let Some(mixed) = self.mixed.last_mut() { mixed.before = again.heard; }
                if wish == Wish::Now {
                    self.jump = Some((now.index, self.second(now.index, leaves).unwrap_or(leaves)));
                } else {
                    let coming = self.coming(api);
                    *said = coming.at.map(|at| chilpa_i18n::t_args("Change at {}: {}", &[&clock(at), &coming.how]));
                }
            }
            Err(made) => {
                remove_files(&made);
                if let Some(current) = self.mixed.first_mut() { current.next = None; }
            }
        }
        true
    }

    /// Lets this song of the listener be the next one, and writes down what it went past.
    fn bring_up(&mut self, api: &mut Chilpa, place: usize) {
        let (playing, order) = (api.now_playing().index, api.queue_order());
        let path = |place: &usize| api.queue_paths().get(*place).cloned();
        let ahead = order.iter().take_while(|i| **i != place).filter(|i| **i != playing && !self.mixed.iter().any(|m| m.is_at(**i)));
        let over: Vec<String> = ahead.filter_map(path).collect();
        let Some(song) = path(&place).filter(|_| !over.is_empty() && order.contains(&place)) else { return };
        self.moved.push(Moved { place, song, over });
        self.write_down(&[], "");
        let rest = self.mixed.first().and_then(|m| m.tail).filter(|tail| *tail != playing);
        arrange(api, &[rest, Some(place)].into_iter().flatten().collect::<Vec<_>>());
    }

    /// Nothing that is under way is wanted any more.
    fn forget(&mut self) {
        self.number += 1;
        self.asked = None;
        for mixed in &mut self.mixed { mixed.next = None; }
        if let Some(worker) = &self.worker { worker.stop.store(true, Ordering::Relaxed); }
    }

    /// Puts back what has not sounded yet, in the listener's order. The song that plays goes on to its own end. The places
    /// of the files that went, each with that of the song that is there again.
    fn start_over(&mut self, api: &mut Chilpa) -> Vec<(usize, usize)> {
        self.jump = None;
        if self.let_queue_go(api) { return Vec::new(); }
        self.forget();
        let playing = api.now_playing().index;
        let (now, later): (Vec<Mixed>, Vec<Mixed>) = std::mem::take(&mut self.mixed).into_iter().partition(|m| m.is_at(playing));
        self.mixed = now;
        let back = later.iter().filter_map(|mixed| Some((mixed.song, put_back(api, mixed)?))).collect();
        if !self.moved.is_empty() {
            let moved: Vec<_> = std::mem::take(&mut self.moved).into_iter().map(|m| (m.song, m.over)).collect();
            if let Some(active) = active_queue(api) { back_in_order(api, active, &moved, Some(playing)); }
            self.write_down(&[], "");
        }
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
        back
    }

    /// Asks for the next file when none is ready and there is something to make it from.
    fn ask(&mut self, api: &mut Chilpa) {
        if !self.on || self.asked.is_some() || self.worker.is_none() { return; }
        let now = api.now_playing();
        let (playing, path) = (now.index, now.path.clone());
        // Too late for a file, or nobody knows when the song ends: what is written would be thrown away again.
        if now.total_seconds - now.seconds < TOO_LATE { return; }
        if !now.playing || now.live || path.is_empty() || api.stop_after().is_some() { return; }
        if self.mixed.iter().any(|m| !m.is_at(playing)) { return; }
        let current = self.mixed.first();
        if current.is_none() {
            // The set sounds like the song it begins behind.
            let Some(sound) = sound_of(now) else { return };
            self.sound = Some(sound);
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
        let keep = vec![PathBuf::from(current.map_or(&path, |m| &m.row.path)), PathBuf::from(&row.path)];
        let loud = (!self.begun).then(|| current.map_or_else(|| Loud::Song(PathBuf::from(path)), |m| Loud::Set(m.made.loudness)));
        self.number += 1;
        let job = Job::Make { number: self.number, song: song as u64, loud, begin, again: None, next: next.to_vec(), keep };
        if self.worker.as_ref().is_some_and(|w| w.jobs.send(job).is_ok()) {
            self.asked = Some(Asked { song, row, behind: playing, change, since: Instant::now(), again: None });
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
            Done::Made { number, .. } | Done::AsItIs { number } | Done::NoOther { number } | Done::Lost { number } | Done::Failed { number, .. } => *number,
        };
        let asked = if number == self.number { self.asked.take() } else { None };
        let Some(mut asked) = asked else {
            remove_unwanted(&done);
            return false;
        };
        self.begun = true;
        if matches!(done, Done::Made { .. }) { self.writing = Some(asked.since.elapsed().as_secs_f64()); }
        if let Some(again) = asked.again.take() { return self.take_again(api, asked, again, done, said); }
        match done {
            Done::Made { made, next, .. } => {
                if let Err(made) = self.put_in(api, &asked, made, next.and_then(|n| usize::try_from(n).ok())) {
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
    fn put_in(&mut self, api: &mut Chilpa, asked: &Asked, made: Box<Made>, next: Option<usize>) -> Result<(), Box<Made>> {
        let now = api.now_playing();
        let (playing, left) = (now.index, now.total_seconds - now.seconds);
        let order = api.queue_order();
        let front = self.front(&order, playing);
        let current = self.mixed.first();
        let in_time = now.playing && left >= TOO_LATE && front == Some(asked.song);
        let in_place = current.is_none_or(|m| m.is_at(playing)) && (!asked.change || asked.behind == playing);
        // Nothing follows a song the music stops behind, and its rest has to stay.
        if !(in_time && in_place) || self.is_last(api) { return Err(made); }

        let files: Vec<String> = [Some(&made.song), made.tail.as_ref()].into_iter().flatten().map(|part| part.file.display().to_string()).collect();
        // The listener may have taken it out since.
        let next = next.filter(|next| order.contains(next));
        let went_up = next.and_then(|next| moved_up(api, &order, asked.song, next));
        let moves = self.moved.len();
        self.moved.extend(went_up);
        self.write_down(&files, &asked.row.path);
        let Some(song) = add(api, &files) else {
            self.moved.truncate(moves);
            return Err(made);
        };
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
        for moved in self.moved.iter_mut().filter(|m| m.place == asked.song) { moved.place = song; }
        self.mixed.push(Mixed { song, tail, made: *made, row: asked.row.clone(), next, behind: asked.behind, change: asked.change, before: None });
        Ok(())
    }

    /// Writes down which song the files stand for and which songs are moved up, before a queue that Chilpa saves is so.
    fn write_down(&self, files: &[String], song: &str) {
        let Some(folder) = &self.folder else { return };
        let list = folder.path.join(LIST);
        let (mut songs, _) = read_list(&list);
        songs.retain(|file, _| Path::new(file).exists());
        songs.extend(files.iter().map(|file| (file.clone(), song.to_string())));
        let moved: Vec<_> = self.moved.iter().map(|m| (&m.song, &m.over)).collect();
        let Ok(text) = serde_json::to_vec(&(songs, moved)) else { return };
        // A run that is killed while it writes leaves the list before this one, not half of it.
        let part = list.with_extension("part");
        let _ = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &list));
    }

    /// Deletes the files nothing in the queue needs.
    fn clean(&self) {
        let Some(folder) = &self.folder else { return };
        let used: HashSet<&Path> = self.mixed.iter().flat_map(|m| [Some(&m.made.song), m.made.tail.as_ref()]).flatten().map(|part| part.file.as_path()).collect();
        for file in read_list(&folder.path.join(LIST)).0.keys().map(Path::new) {
            if !used.contains(file) && file.starts_with(&folder.path) { let _ = std::fs::remove_file(file); }
        }
    }
}

/// The song's own place again, where a file of ours stood.
fn own_place(back: &[(usize, usize)], place: usize) -> usize { back.iter().find(|(file, _)| *file == place).map_or(place, |(_, own)| *own) }

/// How the files of a set that begins behind this song are written.
fn sound_of(now: &NowPlaying) -> Option<Sound> {
    let rate = now.quality.rate_hz.filter(|rate| *rate >= 8_000)?;
    let sample = match now.quality.bits {
        Some(8..=16) => SampleOut::I16,
        Some(..=24) => SampleOut::I24,
        _ => SampleOut::F32,
    };
    Some(Sound { rate: std::iter::successors(Some(rate), |r| Some(r / 2)).find(|r| *r <= FASTEST).unwrap_or(rate), sample })
}

/// What can stand behind `:dj`.
pub fn usage() -> String { chilpa_i18n::t("Use :dj, or :dj with on, off, now, later, other or skip") }

fn now_words() -> String { chilpa_i18n::t("The change comes in a few seconds.") }

fn no_mix() -> String { chilpa_i18n::t("These two songs cannot be mixed. The next one follows at the end of this one.") }

fn too_late() -> String { chilpa_i18n::t("It is too late for that: the next change is set already.") }

/// A kind of change in plain words.
fn how(kind: Kind) -> String {
    match kind {
        Kind::Joined => chilpa_i18n::t("the songs follow each other as on the record"),
        Kind::LastHit => chilpa_i18n::t("the next song starts on the last hit"),
        Kind::CleanCut => chilpa_i18n::t("a clean cut on the beat"),
        Kind::EchoAndDrop => chilpa_i18n::t("the last beat echoes and the next song drops in"),
        Kind::Fade => chilpa_i18n::t("a short fade"),
        Kind::BassHandover => chilpa_i18n::t("both songs play together and the bass changes over once"),
        Kind::HalfOrDouble => chilpa_i18n::t("both songs play together, one twice as fast as the other"),
        _ => chilpa_i18n::t("both songs play together for a while"),
    }
}

/// Why a change was chosen, in plain words.
fn why(reason: Reason) -> String {
    match reason {
        Reason::SameAlbum => chilpa_i18n::t("These songs follow each other on the album."),
        Reason::LastHit | Reason::LastChord => chilpa_i18n::t("This song ends on a hit or a long chord."),
        Reason::Breath | Reason::PlayedOut => chilpa_i18n::t("The ending of this song is played out first."),
        Reason::BareBeginning { .. } => chilpa_i18n::t("The next song begins almost bare, and the notes fit."),
        Reason::TogetherFor { .. } | Reason::TwiceTheTempo { .. } => chilpa_i18n::t("The tempos and the notes fit, and no two voices meet."),
        Reason::StraightOver { .. } => chilpa_i18n::t("A line or a phrase ends there, and the next song starts strongly."),
        Reason::FarTempos { .. } => chilpa_i18n::t("The tempos are too far apart to play together."),
        Reason::FadesByItself => chilpa_i18n::t("This song fades out by itself."),
        Reason::NothingFits | Reason::JustUsed | Reason::DidNotPass | Reason::AtTheEnd => chilpa_i18n::t("Nothing better fits these two songs."),
        Reason::NothingKnown | Reason::NotSure | Reason::AsItIs => chilpa_i18n::t("Too little is known for sure about these two songs."),
        Reason::Asked => chilpa_i18n::t("You asked for it."),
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

/// An answer nobody waits for any more.
fn remove_unwanted(done: &Done) {
    if let Done::Made { made, .. } = done { remove_files(made); }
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

/// The key of the last row before `place` that is this song.
fn row_before(api: &mut Chilpa, place: usize, path: &str) -> Option<String> {
    let active = active_queue(api)?;
    let (rows, keys) = api.listen_rows(active, "", true);
    let before = rows.into_iter().zip(keys).take_while(|(_, key)| place_of(key) != Some(place));
    before.filter(|(row, _)| matches!(row, TrackEntry::Track(row) if row.path == path)).last().map(|(_, key)| key)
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

/// What is written down when the song at `next` goes up to just behind the one at `front`; `None` when it stands there.
fn moved_up(api: &Chilpa, order: &[usize], front: usize, next: usize) -> Option<Moved> {
    let path = |place: &usize| api.queue_paths().get(*place).cloned();
    let over: Vec<String> = order.iter().skip_while(|i| **i != front).skip(1).take_while(|i| **i != next).filter_map(path).collect();
    Some(Moved { place: next, song: path(&next)?, over }).filter(|m| !m.over.is_empty())
}

/// Songs that were moved up go back behind those they went past, in the queue `id` and behind the row at `behind`. The
/// last one goes first. One that does not stand before such a song any more was moved by the listener, and stays.
fn back_in_order(api: &mut Chilpa, id: u64, moved: &[(String, Vec<String>)], behind: Option<usize>) {
    let (rows, keys) = api.listen_rows(id, "", true);
    let songs = rows.into_iter().zip(keys).filter_map(|(row, key)| match row {
        TrackEntry::Track(row) => Some((row.path, key)),
        TrackEntry::Header(_) => None,
    });
    let mut songs: Vec<(String, String)> = songs.collect();
    if let Some(at) = songs.iter().position(|(_, key)| behind.is_some() && place_of(key) == behind) { songs.drain(..=at); }
    for (song, over) in moved.iter().rev() {
        let went_past = |pair: &[(String, String)]| matches!(pair, [a, b] if a.0 == *song && over.contains(&b.0));
        let Some(at) = songs.windows(2).position(went_past) else { continue };
        let mut over = over.clone();
        let past = songs.iter().skip(at + 1).take_while(|(path, _)| over.iter().position(|o| o == path).map(|n| over.swap_remove(n)).is_some()).count();
        let (Some((_, key)), Some((_, last))) = (songs.get(at), songs.get(at + past)) else { continue };
        if !api.listen_row_action(key, "move", last) { continue; }
        if let Some(part) = songs.get_mut(at..=at + past) { part.rotate_left(1); }
    }
}

/// The listener's song takes the place of our files, and its place is told. When the listener took ours out, it stays out.
fn put_back(api: &mut Chilpa, mixed: &Mixed) -> Option<usize> {
    let mut back = None;
    if !is_out(api, mixed.song) {
        back = add(api, std::slice::from_ref(&mixed.row.path));
        if let Some(place) = back {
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
    back
}

/// Puts the listener's songs in place of the files in `folder` and in their order, in every queue that has any. For a queue that does not play.
fn put_back_everywhere(api: &mut Chilpa, folder: &Path) {
    let (songs, moved) = read_list(&folder.join(LIST));
    let ours = |path: &str| Path::new(path).starts_with(folder);
    let lists: serde_json::Value = serde_json::from_str(&api.listen_json()).unwrap_or_default();
    let ids: Vec<u64> = lists["tabs"].as_array().into_iter().flatten().filter_map(|tab| tab["id"].as_str()?.parse().ok()).collect();
    for id in ids {
        let mut before = String::new();
        // Every round takes one row out.
        let files = api.listen_paths(id).iter().filter(|path| ours(path)).count();
        for _ in 0..files {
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
        if files > 0 && !moved.is_empty() { back_in_order(api, id, &moved, None); }
    }
}

fn read_list(list: &Path) -> Notes {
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
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(all_folders())?;
    builder.recursive(false);
    let path = loop {
        let path = all_folders().join(format!("{}-{}", std::process::id(), RUNS.fetch_add(1, Ordering::Relaxed)));
        match builder.create(&path) {
            Ok(()) => break path,
            // Of another process with the same number, which may run: in a container the numbers are its own.
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(why) => return Err(why),
        }
    };
    let lock = File::create(path.join(LOCK))?;
    lock.try_lock().map_err(std::io::Error::other)?;
    Ok(Folder { path, spent: AtomicBool::new(false), _lock: lock })
}

/// Whether this thread is the one of DJ mode or works for it. A panic there is caught and only ends DJ mode, so it is no
/// reason to restore the terminal (the program's panic hook asks).
pub fn at_work() -> bool {
    std::thread::current().name().is_some_and(|name| name == THREAD || name == BEATS_THREAD)
}

/// Starts the thread. A fault in the work ends it and nothing else.
fn start_thread(work: impl FnOnce() + Send + 'static) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().name(THREAD.to_string()).spawn(move || {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    })
}

fn start_worker(folder: Arc<Folder>) -> std::io::Result<Worker> {
    static THREADS: AtomicU64 = AtomicU64::new(0);
    let own = folder.path.join(THREADS.fetch_add(1, Ordering::Relaxed).to_string());
    std::fs::create_dir(&own)?;
    let (jobs, waiting) = channel();
    let (told, done) = channel();
    let (stop, quit) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let worker = Worker { jobs, done, stop: stop.clone(), quit: quit.clone() };
    // After a fault its channel is closed, and the music goes on without it.
    start_thread(move || {
        // The folder of the run stays as long as the thread.
        let _folder = folder;
        work(&own, &waiting, &told, &stop, &quit);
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
        let Job::Make { number, song, loud, begin, again, next, keep: pair } = job;
        later = next.iter().rev().map(|entry| entry.file.clone()).filter(|file| !set.is_known(file)).collect();
        let done = make(&mut set, number, song, loud, begin.map(|b| *b), again.map(|a| *a), &next);
        if quit.load(Ordering::Relaxed) { return remove_unwanted(&done); }
        if let Err(unheard) = told.send(done) { return remove_unwanted(&unheard.0); }
        let keep: Vec<&Path> = next.iter().map(|entry| entry.file.as_path()).chain(set.current().map(|entry| entry.file.as_path())).chain(pair.iter().map(PathBuf::as_path)).collect();
        let keep: Vec<PathBuf> = keep.into_iter().map(Path::to_path_buf).collect();
        set.keep_only(&keep.iter().map(PathBuf::as_path).collect::<Vec<_>>());
    }
}

fn make(set: &mut SetMaker, number: u64, song: u64, loud: Option<Loud>, begin: Option<(Entry, Sound)>, again: Option<(set::Playing, set::Wish)>, next: &[Entry]) -> Done {
    match loud {
        Some(Loud::Song(before)) => set.as_loud_as(&before),
        Some(Loud::Set(loudness)) => set.goes_on_as_loud_as(loudness),
        None => {}
    }
    if let Some((first, sound)) = begin {
        set.sounds_like(sound);
        if let Some((playing, wish)) = again {
            if !set.begin_again(&playing, first, &wish).unwrap_or(false) { return Done::NoOther { number }; }
        } else if set.begin(first).is_err() {
            return Done::AsItIs { number };
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_in_the_thread_is_none_of_the_terminal() {
        // The hook of the program asks the same question before it restores the terminal.
        let faults = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (seen, before) = (faults.clone(), std::panic::take_hook());
        std::panic::set_hook(Box::new(move |panic| {
            if panic.payload_as_str() == Some("a fault of this test") { seen.lock().unwrap().push(at_work()); } else { before(panic); }
        }));
        let ended = start_thread(|| panic!("a fault of this test")).unwrap().join();
        let other = std::thread::spawn(|| panic!("a fault of this test")).join();
        let _ = std::panic::take_hook();
        assert!(ended.is_ok() && other.is_err() && !at_work());
        assert_eq!(*faults.lock().unwrap(), [true, false]);
    }
}
