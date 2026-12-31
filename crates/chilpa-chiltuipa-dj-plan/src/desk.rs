//! The planner while music plays: a queue that changes, notes that come late, and always a change that is ready.
use crate::format::{Kind, SongNotes};
use crate::kinds::{Bounds, Pair};
use crate::looks::{Look, Pace, What, BUDGET};
use crate::plan::{asked, choose, gain, Fault, Plan, Refused};
use crate::reason::Reason;
use crate::song::{Known, Song};
use std::collections::{BTreeSet, VecDeque};

/// A change is not replaced any more when it begins within this many seconds: the mixer prepares it now.
pub const PREPARE: f64 = 10.0;
/// No change begins sooner than this after it was planned, in seconds.
pub const SOONEST: f64 = 0.5;
/// So many times a rehearsed change is repaired; then the plain one is taken.
pub const TRIES: usize = 3;
/// So many songs behind the next one are looked at when there is time.
const AHEAD: usize = 3;

/// Plans the change out of the song that plays, anew whenever something is different. It has no clock and no thread:
/// the caller says what happened, every call returns at once, and [`Desk::ready`] never has to be waited for.
#[derive(Debug, Clone)]
pub struct Desk {
    playing: Song,
    gain: f64,
    /// Where it came in, and until where that change is not over.
    entered: f64,
    free: f64,
    position: f64,
    queue: VecDeque<Song>,
    history: Vec<Kind>,
    ready: Option<Plan>,
    /// The gain the next song has in the ready change. What is found out once the change is prepared does not move it.
    next_gain: Option<f64>,
    refused: Vec<Refused>,
    /// The songs between which the refused changes were.
    refused_for: Option<(u64, u64)>,
    pace: Pace,
    given: BTreeSet<(u64, What)>,
    out: Option<Look>,
}

impl Desk {
    /// `playing` plays from its beginning, or is about to.
    pub fn new(playing: Song, queue: impl IntoIterator<Item = Song>) -> Desk {
        let gain = gain(&playing, None);
        let mut desk = Desk {
            playing,
            gain,
            entered: 0.0,
            free: 0.0,
            position: 0.0,
            queue: queue.into_iter().collect(),
            history: Vec::new(),
            ready: None,
            next_gain: None,
            refused: Vec::new(),
            refused_for: None,
            pace: Pace::default(),
            given: BTreeSet::new(),
            out: None,
        };
        desk.plan();
        desk
    }

    /// The change into the next song. `None` only when there is no next song.
    pub fn ready(&self) -> Option<&Plan> { self.ready.as_ref() }

    pub fn playing(&self) -> &Song { &self.playing }

    /// The gain of the song that plays, and the one the next song will have.
    pub fn gains(&self) -> (f64, Option<f64>) { (self.gain, self.next_gain) }

    /// The kinds of the changes so far, the newest last.
    pub fn history(&self) -> &[Kind] { &self.history }

    /// The song has played on to this place.
    pub fn at(&mut self, position: f64) {
        if position.is_finite() { self.position = self.position.max(position); }
    }

    /// The listener went to another place in the song that plays.
    pub fn jumped(&mut self, position: f64) {
        if !position.is_finite() { return; }
        self.position = position.max(0.0);
        // Going back undoes nothing: the song is known from here on. What was left of the change into it is over.
        self.entered = self.entered.min(self.position);
        self.free = self.free.min(self.position);
        self.plan();
    }

    /// The queue behind the song that plays is now this one. While a change runs, its song has to stay the first: it is
    /// heard already. Returns false, and changes nothing, when it is not.
    pub fn queue(&mut self, songs: impl IntoIterator<Item = Song>) -> bool {
        let mut queue: VecDeque<Song> = songs.into_iter().collect();
        if self.changing() && queue.front().map(|s| s.id) != self.ready.as_ref().map(|p| p.new) { return false; }
        // Who changes the queue need not know the notes.
        for song in queue.iter_mut().filter(|s| s.notes == SongNotes::default()) {
            if let Some(known) = self.queue.iter().find(|k| k.id == song.id) { song.notes = known.notes.clone(); }
        }
        let same = queue.front() == self.queue.front();
        self.queue = queue;
        self.forget();
        if !(same || self.changing()) {
            let again = self.asked() && self.queue.front().map(|s| s.id) == self.ready.as_ref().map(|p| p.new);
            self.plan();
            if again { self.skip(); }
        }
        true
    }

    /// All that is known about a song now, in place of what was known. For a song that is gone nothing happens. A field
    /// is only filled in when all parts of its [`Look`] were looked at.
    pub fn notes(&mut self, song: u64, notes: SongNotes) {
        for known in self.queue.iter_mut().chain([&mut self.playing]).filter(|s| s.id == song) { known.notes = notes.clone(); }
        let concerns = song == self.playing.id || self.queue.front().is_some_and(|next| next.id == song);
        if concerns && !self.fixed() { self.plan(); }
    }

    /// A rehearsal of the ready change found a fault: another place or another kind, and after [`TRIES`] the plain
    /// change. Returns false when the change stays: it is too late, or it is the plain one already. That one has nothing
    /// simpler behind it, so refusing it does not count as a try.
    pub fn refuse(&mut self, fault: Fault) -> bool {
        if self.fixed() { return false; }
        let Some(plan) = self.ready.clone() else { return false };
        self.refused.push((fault, plan.change.clone(), plan.why));
        self.plan();
        if self.ready.as_ref().is_some_and(|p| p.change != plan.change) { return true; }
        self.refused.pop();
        self.ready = Some(plan);
        false
    }

    /// The listener wants the next song now. False when there is none, or it is already coming in. Asking twice does not
    /// move the change.
    pub fn skip(&mut self) -> bool {
        if self.changing() { return false; }
        if self.asked() { return true; }
        let plan = self.pair_plan(true);
        let there = plan.is_some();
        if there { self.take(plan); }
        there
    }

    /// The change is over; the next song plays, and is at `position`.
    pub fn changed(&mut self, position: f64) {
        let (Some(plan), Some(next)) = (self.ready.take(), self.queue.pop_front()) else { return };
        // The one it came in with.
        self.gain = self.next_gain.take().unwrap_or_else(|| gain(&next, Some((&self.playing, self.gain))));
        self.playing = next;
        self.entered = plan.change.enter.from;
        self.free = plan.free;
        self.position = if position.is_finite() { position.max(self.entered) } else { self.entered };
        self.history.push(plan.change.kind);
        self.pace.spent = 0.0;
        self.forget();
        self.plan();
    }

    /// What was looked at in songs that are gone.
    fn forget(&mut self) {
        let (playing, queue) = (self.playing.id, &self.queue);
        self.given.retain(|(id, _)| *id == playing || queue.iter().any(|s| s.id == *id));
    }

    /// The next piece of work, or `None`: one is still out, nothing is left, or there is no time for more. What cannot be
    /// ready before it is needed is not begun, and all of it together stays within [`BUDGET`].
    pub fn look(&mut self) -> Option<Look> {
        if self.out.is_some() { return None; }
        let left = self.playing.length * BUDGET - self.pace.spent;
        // Without a next song there may still come one, until this song is over.
        let before_change = self.ready.as_ref().map_or(self.playing.length, |p| p.change.leave.begin) - PREPARE - self.position;
        let near = [Some(&self.playing), self.queue.front()];
        let kinds = [What::Loudness, What::Beats, What::Voices];
        // First what the next change needs, the simplest first; then the songs behind it.
        let now = kinds.iter().flat_map(|what| near.iter().flatten().map(move |song| (*song, *what)));
        let later = self.queue.iter().skip(1).take(AHEAD).flat_map(|song| kinds.iter().map(move |what| (song, *what)));
        let look = now.chain(later).find_map(|(song, what)| {
            let known = match what {
                What::Loudness => song.notes.level.is_some(),
                What::Beats => song.notes.beats.is_some(),
                What::Voices => song.notes.voices.is_some(),
            };
            if known || song.as_is || self.given.contains(&(song.id, what)) { return None; }
            let look = Look::new(song, what);
            let takes = self.pace.expect(&look);
            (takes <= left && takes <= before_change).then_some(look)
        })?;
        self.given.insert((look.song, look.what));
        self.out = Some(look.clone());
        Some(look)
    }

    /// The piece of work that was out is done, or has failed, after so many seconds. What it found comes with
    /// [`Desk::notes`]. Nothing is looked at twice.
    pub fn looked(&mut self, seconds: f64) {
        if let Some(look) = self.out.take() { self.pace.learn(&look, seconds); }
    }

    /// The change has begun.
    fn changing(&self) -> bool { self.ready.as_ref().is_some_and(|p| self.position >= p.change.leave.begin) }

    /// The listener asked for the ready change.
    fn asked(&self) -> bool { self.ready.as_ref().is_some_and(|p| p.why == Reason::Asked) }

    /// The change is about to begin, or has, or the listener asked for it: nothing better takes its place.
    fn fixed(&self) -> bool { self.asked() || self.ready.as_ref().is_some_and(|p| self.position >= p.change.leave.begin - PREPARE) }

    fn plan(&mut self) {
        let pair = self.queue.front().map(|next| (self.playing.id, next.id));
        if self.refused_for != pair {
            self.refused.clear();
            self.refused_for = pair;
        }
        let plan = self.pair_plan(false);
        self.take(plan);
    }

    fn take(&mut self, plan: Option<Plan>) {
        self.ready = plan;
        self.next_gain = self.queue.front().map(|next| gain(next, Some((&self.playing, self.gain))));
    }

    fn pair_plan(&self, now: bool) -> Option<Plan> {
        let next = self.queue.front()?;
        let (old, new) = (Known::new(&self.playing), Known::new(next));
        // Before the song has begun nothing has to be soon, unless somebody asks.
        let soon = if now || self.position > 0.0 { self.position + SOONEST } else { 0.0 };
        let bounds = Bounds { entered: self.entered, free: self.free.min(old.length), prepared: self.position + PREPARE, soon };
        let pair = Pair { old: &old, new: &new, bounds };
        Some(if now { asked(&pair) } else { choose(&pair, &self.history, &self.refused, self.refused.len() < TRIES) })
    }
}
