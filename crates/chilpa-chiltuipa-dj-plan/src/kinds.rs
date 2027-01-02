//! The kinds of change, each with what has to be true before it may be used.
//!
//! [`Pair::good`] lists every change whose conditions are met; [`Pair::plain`] always has one, whatever is known. The
//! next song is always entered at its first sound: nothing of its beginning is cut away.
use crate::format::{Change, EndingKind, Enter, Kind, Leave, Point, Repeat};
use crate::reason::Reason;
use crate::rub::rub;
use crate::song::{apart, likeness, Known};

/// A song is heard this long before it is left early, in seconds.
pub const SHORTEST: f64 = 150.0;
/// The most that is cut away from the end of a song, in seconds.
pub const LOST_MOST: f64 = 60.0;
/// The most a song is played faster or slower.
pub const STRETCH_MOST: f64 = 0.05;
/// How far a beat of one song may be from that of the other while both play, in seconds.
pub const BEATS_APART: f64 = 0.02;
/// Notes at least this alike may sound together.
pub const NOTES_FIT: f64 = 0.6;
/// The most the notes may rub in the worst two seconds of a blend ([`rub`]); the limit of the judge.
pub const NOTES_RUB: f64 = 0.2;
/// Notes less alike than this clash.
pub const NOTES_CLASH: f64 = 0.2;
/// The pause after a cold ending whose notes clash with the next song, in seconds.
pub const BREATH: f64 = 0.3;

/// A cut keeps this distance from a voice, in seconds: ends of lines are not found more exactly.
const VOICE_MARGIN: f64 = 0.1;
/// A song that was played faster or slower takes this long to come back to its own speed, in seconds.
const RETURN: f64 = 16.0;
/// How loud an echo is one beat later.
const ECHO: f64 = 0.62;
/// An echo is heard for so many beats.
const ECHO_BEATS: u32 = 8;
/// The longest pause between two times of an echo, in seconds.
const ECHO_PAUSE: f64 = 0.09;

/// The old voice is over this long before the new one, in seconds.
const BEFORE_VOICE: f64 = 0.4;

/// What bounds the place where a song is left. All are places in the old song.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Bounds {
    /// Where the song came in.
    pub entered: f64,
    /// Until here the change into it is not over.
    pub free: f64,
    /// Before this there is no time to prepare anything but a plain change.
    pub prepared: f64,
    /// Before this there is no time for any change.
    pub soon: f64,
}

#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub change: Change,
    pub why: Reason,
    pub score: f64,
}

/// A place where the old song can be left.
struct Exit {
    at: f64,
    beat: f64,
    /// Since the last line ended; `None` when no line ended shortly before.
    since_line: Option<f64>,
    /// The first beat of a bar.
    down: bool,
    score: f64,
}

pub(crate) struct Pair<'a> {
    pub old: &'a Known<'a>,
    pub new: &'a Known<'a>,
    pub bounds: Bounds,
}

impl Pair<'_> {
    /// Nothing of the two may be mixed.
    fn left_alone(&self) -> bool {
        self.old.song.as_is || self.new.song.as_is || self.old.song.leads_to(self.new.song)
    }

    /// An ending that is played, whatever else would fit.
    fn worth_hearing(&self) -> bool { matches!(self.old.ending, EndingKind::Hit | EndingKind::LongChord) }

    pub fn good(&self) -> Vec<Candidate> {
        let mut found = Vec::new();
        if self.left_alone() { return found; }
        if self.worth_hearing() {
            let hit = self.last_stroke();
            if !self.old.sung(hit, self.old.last_sound) { found.extend(self.under(hit, self.old.last_sound, 0.5)); }
            return found;
        }
        // The song has to have told all it has, and most of it has to have been heard.
        let Some(told) = self.old.told_all() else { return found };
        let told = told.max(self.old.last_sound - LOST_MOST);
        let heard = self.bounds.entered + SHORTEST;
        for exit in self.exits(told.max(heard)) {
            if exit.at - self.bare_beginning() >= heard { found.extend(self.under(exit.at, exit.at, exit.score)); }
            found.extend(self.cut(&exit));
            found.extend(self.echo(&exit));
        }
        self.matched(told, heard, &mut found);
        found
    }

    /// The change that is always there.
    pub fn plain(&self) -> Candidate {
        let (old, new) = (self.old, self.new);
        if old.song.leads_to(new.song) { return self.behind(old.length, 0.0, Kind::Joined, Reason::SameAlbum); }
        if self.left_alone() { return self.behind(old.length, 0.0, Kind::Joined, Reason::AsItIs); }
        if self.worth_hearing() { return self.last_hit(); }
        if old.level.is_none() && old.ending == EndingKind::Unknown {
            return self.behind(old.last_sound, new.first_sound, Kind::Fade, Reason::NothingKnown);
        }
        self.fade()
    }

    /// The next song as soon as possible, because the listener wants it.
    pub fn asked(&self) -> Candidate {
        let soon = self.earliest(0.0);
        let beat = self.old.beats.iter().map(|b| b.0).find(|b| *b >= soon).filter(|b| *b < soon + 1.5);
        let at = beat.unwrap_or(soon);
        let length = 0.5f64.min(self.old.length - at).max(0.0);
        let after = if self.new.starts_soft() { length } else { 0.0 };
        self.faded(at, length, after, Reason::Asked)
    }

    /// The first place not before `at` where the old song can be left at all.
    fn earliest(&self, at: f64) -> f64 { at.max(self.bounds.free).max(self.bounds.soon).min(self.old.length) }

    /// There is time to prepare a change that begins at `at`.
    fn in_time(&self, at: f64) -> bool { at >= self.bounds.free && at >= self.bounds.prepared }

    /// The next song right behind the old one.
    fn behind(&self, at: f64, from: f64, kind: Kind, why: Reason) -> Candidate {
        let at = self.earliest(at);
        Candidate { change: change(kind, at, at, 0.0, from), why, score: 0.0 }
    }

    /// A fade that begins at `at`; the new song comes in `after` its beginning.
    fn faded(&self, at: f64, length: f64, after: f64, why: Reason) -> Candidate {
        // `at + (last - at)` can round one ULP past `old.length` (seen at 3.2623323823563752).
        let end = (at + length).min(self.old.length);
        let length = (end - at).max(0.0);
        let after = after.clamp(0.0, length);
        let mut change = change(Kind::Fade, at, end, after, self.new.first_sound);
        if length > 0.0 {
            change.leave.gain.push(Point { at: length, value: 0.0 });
            change.bass = Some(after);
        }
        Candidate { change, why, score: 0.0 }
    }

    fn fade(&self) -> Candidate {
        let (old, new) = (self.old, self.new);
        let own = old.ending == EndingKind::Fade;
        let last_voice = old.last_voice_end();
        let end = old.audible_end().max(last_voice.unwrap_or(0.0)).min(old.last_sound);
        let mut at = match &old.level {
            Some(level) => level.fades_from(end).min(end - 3.0),
            None => end - 4.0,
        };
        // Not inside the last line, when it leaves time for a fade; otherwise wait so the fade does not end before the line.
        if let Some(voice_end) = last_voice {
            if voice_end > at && voice_end < end - 1.0 { at = voice_end; }
            else if voice_end > at + 4.0 { at = voice_end - 4.0; }
        }
        let at = self.earliest(at.max(0.0));
        let length = 4.0f64.min(end - at);
        if length < 0.5 { return self.behind(end, new.first_sound, Kind::Fade, Reason::AtTheEnd); }
        let after = if own { 0.0 } else { length / 2.0 };
        let voices_meet = old.voices.is_some()
            && new.voices.is_some()
            && old.sung(at + after, at + length)
            && new.sung(new.first_sound, new.first_sound + length - after);
        let after = if new.starts_soft() || voices_meet { length } else { after };
        let why = match (own, old.looked_at() && new.looked_at()) {
            (true, _) => Reason::FadesByItself,
            (false, true) => Reason::NothingFits,
            (false, false) => Reason::NotSure,
        };
        self.faded(at, length, after, why)
    }

    /// Where the ending has its last hit, or its last chord begins.
    fn last_stroke(&self) -> f64 {
        let old = self.old;
        let end = old.audible_end();
        let seconds = if old.ending == EndingKind::Hit { 3.0 } else { 12.0 };
        let last_beat = old.beats.last().map(|b| b.0).filter(|b| *b < end && *b > end - seconds);
        let stroke = old.level.as_ref().and_then(|l| l.last_stroke(end, seconds)).or(last_beat).unwrap_or(end);
        // The loudness is known for each tenth of a second, a beat more exactly.
        let near = old.beats.iter().map(|b| b.0).find(|b| (b - stroke).abs() <= 0.12);
        near.unwrap_or(stroke).min(end)
    }

    fn last_hit(&self) -> Candidate {
        let (old, new) = (self.old, self.new);
        let (stroke, last, audible) = (self.last_stroke(), old.last_sound, old.audible_end());
        let from = new.first_sound;
        let clash = likeness(old, ((stroke - 4.0).max(0.0), last), new, (from, from + 8.0)).is_some_and(|l| l < NOTES_CLASH);
        let still_sung = old.voices.is_some() && old.sung(stroke + VOICE_MARGIN, last);
        let (at, why) = if clash {
            // The change begins inside the old song, so the breath is only there when the file goes on that long.
            let breath = last + BREATH;
            if breath <= old.length { (breath, Reason::Breath) } else { (old.length, Reason::PlayedOut) }
        } else if new.starts_soft() || still_sung || stroke >= last {
            let enter = if still_sung {
                audible.max(old.last_voice_end().unwrap_or(0.0)).clamp(stroke.min(last), last)
            } else {
                audible.clamp(stroke.min(last), last)
            };
            (enter, Reason::PlayedOut)
        } else if old.ending == EndingKind::Hit {
            (stroke, Reason::LastHit)
        } else {
            ((stroke + audible) / 2.0, Reason::LastChord)
        };
        // What the next song has before its first full beat comes before the hit.
        let upbeat = if why == Reason::LastHit { new.upbeat() } else { 0.0 };
        let upbeat = if old.sung(at - upbeat, at) && new.sung(from, from + upbeat) { 0.0 } else { upbeat };
        let begin = self.earliest(at - upbeat);
        let mut change = change(Kind::LastHit, begin, last.max(begin), 0.0, from);
        if change.leave.end > begin { change.bass = Some((at - begin).clamp(0.0, change.leave.end - begin)); }
        Candidate { change, why, score: 0.0 }
    }

    /// The beats from `least` on where nobody is in the middle of a word and a line or a phrase has just ended.
    fn exits(&self, least: f64) -> Vec<Exit> {
        let old = self.old;
        if old.voices.is_none() { return Vec::new(); }
        let from = old.beats.partition_point(|b| b.0 < least);
        let beats = old.beats.iter().skip(from).take_while(|b| b.0 < old.last_sound - 0.5);
        let exits = beats.filter_map(|&(at, place)| {
            if old.sung(at - VOICE_MARGIN, at + VOICE_MARGIN) { return None; }
            let beat = old.beat_at(at)?;
            let since = old.line_end(at).map(|end| at - end);
            let since_line = since.filter(|s| *s <= beat * old.bar as f64);
            let phrase = old.phrases.iter().any(|p| (p - at).abs() < 0.1);
            // Without a line before it, only a phrase in a longer stretch without a voice.
            if since_line.is_none() && !(phrase && since.is_none_or(|s| s > 8.0)) { return None; }
            let down = place == 1;
            let score = if down { 0.4 } else { 0.0 } + if phrase { 0.3 } else { 0.0 }
                - since_line.map_or(0.0, |s| (s / beat - 1.0).max(0.0) * 0.2)
                - self.lost(at);
            Some(Exit { at, beat, since_line, down, score })
        });
        exits.collect()
    }

    /// What leaving at `at` costs: the later the better.
    fn lost(&self, at: f64) -> f64 { (self.old.last_sound - at).max(0.0) / LOST_MOST }

    /// The old song is loud right before `at`.
    fn leaves_strong(&self, at: f64) -> bool {
        self.old.level.as_ref().is_some_and(|l| l.mean(at - 2.0, at).is_some_and(|m| m > l.loud - 8.0))
    }

    /// Straight over.
    fn cut(&self, exit: &Exit) -> Option<Candidate> {
        let (old, new) = (self.old, self.new);
        if !(new.starts_strong() && self.leaves_strong(exit.at)) { return None; }
        let from = new.first_sound;
        let near = new.first_downbeat().and_then(|down| new.beat_at(down)).is_some_and(|beat| apart(exit.beat, beat) < 0.04);
        let like = likeness(old, (exit.at - 8.0, exit.at), new, (from, from + 8.0));
        if !near && like.is_none_or(|l| l < NOTES_FIT) { return None; }
        let upbeat = new.upbeat();
        // Two voices would meet over the upbeat.
        if upbeat > 0.0 && new.sung(from, from + upbeat) && old.sung(exit.at - upbeat - VOICE_MARGIN, exit.at) { return None; }
        let begin = exit.at - upbeat;
        if !self.in_time(begin) { return None; }
        let mut change = change(Kind::CleanCut, begin, exit.at, 0.0, from);
        if upbeat > 0.0 { change.bass = Some(upbeat); }
        let score = 2.0 + exit.score + like.unwrap_or(0.0) * 0.3;
        Some(Candidate { change, why: Reason::StraightOver { line: exit.since_line.is_some() }, score })
    }

    /// The last beat repeats in the tempo of the next song and fades, and the next song drops in one bar later, its
    /// beats on those of the echo.
    fn echo(&self, exit: &Exit) -> Option<Candidate> {
        let (old, new) = (self.old, self.new);
        // The beat that repeats has the end of the line in it.
        if !exit.down || exit.since_line.is_none_or(|s| s > exit.beat) { return None; }
        if !(new.starts_strong() && self.leaves_strong(exit.at) && self.in_time(exit.at)) { return None; }
        let next = new.first_downbeat().and_then(|down| new.beat_at(down))?;
        if apart(exit.beat, next) <= STRETCH_MOST { return None; }
        let before = old.beats.iter().map(|b| b.0).take_while(|b| *b < exit.at).last()?;
        let piece = exit.at - before;
        if (piece - exit.beat).abs() > exit.beat * 0.12 { return None; }
        // A beat of the next song may be much longer than the piece: then it comes twice or more in each.
        let steps = (1..=4u32).find(|n| next / f64::from(*n) - piece <= ECHO_PAUSE)?;
        let (every, fade) = (next / f64::from(steps), ECHO.powf(1.0 / f64::from(steps)));
        let after = next * new.bar as f64 - new.upbeat();
        if after < 0.0 { return None; }
        let mut change = change(Kind::EchoAndDrop, exit.at, exit.at, after, new.first_sound);
        change.repeats.push(Repeat { from: before, to: exit.at, at: 0.0, every, times: ECHO_BEATS * steps, fade, without_bass: true });
        let why = Reason::FarTempos { old: 60.0 / exit.beat, new: 60.0 / next };
        Some(Candidate { change, why, score: 2.6 + exit.score })
    }

    /// How long the next song goes on before its drums or its voice begin.
    fn bare_beginning(&self) -> f64 {
        let new = self.new;
        let down = |at: f64| new.beats.iter().filter(|b| b.1 == 1).map(|b| b.0).find(|b| (b - at).abs() < 0.5);
        let drums = new.intro_end.map(|end| down(end).unwrap_or(end)).or(new.first_full_beat());
        let voice = new.first_voice().map(|v| v - BEFORE_VOICE);
        let busy = [drums, voice].into_iter().flatten().fold(f64::INFINITY, f64::min);
        if busy.is_finite() { (busy - new.first_sound).max(0.0) } else { 0.0 }
    }

    /// The bare beginning of the next song under the old one, which is gone (all but its last chord, until `end`) when
    /// the drums or the voice of the new one begin.
    fn under(&self, at: f64, end: f64, score: f64) -> Option<Candidate> {
        let (old, new) = (self.old, self.new);
        let bare = self.bare_beginning();
        if !(3.0..=30.0).contains(&bare) || new.voices.is_none() { return None; }
        let (from, begin) = (new.first_sound, at - bare);
        if begin < self.bounds.entered || !self.in_time(begin) { return None; }
        let level = new.level.as_ref()?;
        // Almost bare, but not so soft that the old song would cover it.
        if new.starts_soft() || level.mean(from, from + bare)? > level.loud - 3.0 { return None; }
        if end <= at && !old.level.as_ref()?.steady(begin, at) { return None; }
        let like = likeness(old, (begin, at), new, (from, from + bare)).filter(|l| *l >= NOTES_FIT)?;
        let mut change = change(Kind::LongBlend, begin, end, 0.0, from);
        change.bass = Some(bare);
        let calm = self.calm(&change, bare)?;
        Some(Candidate { change, why: Reason::BareBeginning { seconds: bare }, score: 2.8 + score + (like - NOTES_FIT) + calm })
    }

    /// What it is worth that the chords of both songs meet: of two bars with the same mean the one in which they do wins.
    /// `None` when they rub too much somewhere in the first `seconds`, or when it is not known.
    fn calm(&self, change: &Change, seconds: f64) -> Option<f64> {
        let rub = rub(&self.old.song.notes, &self.new.song.notes, change, seconds).filter(|r| *r <= NOTES_RUB)?;
        Some(NOTES_RUB / 2.0 - rub)
    }

    /// Both play with their beats together, and the bass changes over once.
    fn matched(&self, told: f64, heard: f64, found: &mut Vec<Candidate>) {
        let (old, new) = (self.old, self.new);
        let (Some(old_level), Some(new_down)) = (&old.level, new.first_downbeat()) else { return };
        let from = new.first_sound;
        // The beat has to be there from the start; a bare beginning is for `under`.
        if new_down - from > new.beat_at(new_down).unwrap_or(0.0) * new.bar as f64 || old.bar != new.bar || new.starts_soft() { return; }
        let new_beats: Vec<f64> = new.beats.iter().map(|b| b.0).skip_while(|b| *b < new_down).collect();
        // Beats of the old song for so many beats of the new one.
        for (old_step, new_step) in [(1, 1), (2, 1), (1, 2)] {
            for bars in [4, 8] {
                let beats = bars * old.bar;
                for (n, _) in old.beats.iter().enumerate().filter(|(_, b)| b.1 == 1 && b.0 >= heard) {
                    let Some(stretch) = old.beats.get(n..=n + beats) else { break };
                    let places = stretch.iter().step_by(old_step).map(|b| b.0);
                    let pairs: Vec<(f64, f64)> = places.zip(new_beats.iter().copied().step_by(new_step)).collect();
                    if pairs.len() != beats / old_step + 1 { continue; }
                    let (Some(&(start, new_start)), Some(&(end, new_end)), Some(&(middle, _))) = (pairs.first(), pairs.last(), pairs.get(pairs.len() / 2))
                    else { continue };
                    if middle < told { continue; }
                    // One wrong beat on either side is heard as two drummers who are not together.
                    if !(old.sure_through(start, end) && new.sure_through(new_start, new_end)) { continue; }
                    let Some((speed, meets)) = together(&pairs) else { continue };
                    // The place in the old song where the new one comes in, so that the beats meet.
                    let begin = start + (from - meets) / speed;
                    if !self.in_time(begin) || end > old.last_sound || begin < heard { continue; }
                    let (length, over) = (end - begin, middle - begin);
                    // The old voice is over when the bass changes, and the new one has not begun.
                    if old.sung(middle - VOICE_MARGIN, end + VOICE_MARGIN) || new.sung(from, from + over * speed + BEFORE_VOICE) { continue; }
                    if !old_level.steady(begin, end) { continue; }
                    let like = likeness(old, (begin, end), new, (from, from + length * speed)).filter(|l| *l >= NOTES_FIT);
                    let Some(like) = like else { continue };
                    let kind = match (old_step == new_step, bars) {
                        (false, _) => Kind::HalfOrDouble,
                        (true, 4) => Kind::BassHandover,
                        (true, _) => Kind::LongBlend,
                    };
                    let mut change = change(kind, begin, end, 0.0, from);
                    change.leave.gain = vec![Point { at: over, value: 0.75 }, Point { at: length, value: 0.0 }];
                    change.enter.gain =
                        vec![Point { at: 0.0, value: 0.4 }, Point { at: over, value: 0.75 }, Point { at: length, value: 1.0 }];
                    if speed != 1.0 {
                        change.enter.speed = vec![
                            Point { at: 0.0, value: speed },
                            Point { at: length, value: speed },
                            Point { at: length + RETURN, value: 1.0 },
                        ];
                    }
                    change.bass = Some(over);
                    let Some(calm) = self.calm(&change, length) else { continue };
                    let phrase = old.phrases.iter().any(|p| (p - end).abs() < 0.1);
                    // The best changes sit where one of the two is almost bare.
                    let bare = old_level.mean(begin, end).is_some_and(|m| m < old_level.loud - 4.0) || new.opening().is_some_and(|o| o < -4.0);
                    let score = 2.6 + (like - NOTES_FIT) + calm + if phrase { 0.2 } else { 0.0 } + if bare { 0.4 } else { 0.0 } - self.lost(end);
                    let why = if old_step == new_step { Reason::TogetherFor { bars } } else { Reason::TwiceTheTempo { bars } };
                    found.push(Candidate { change, why, score });
                }
            }
        }
    }

    /// Where the next change in the new song can begin at the earliest, or `None` when this one cannot be played: a time
    /// out of order or outside its song, or a moment in which nothing is heard.
    pub fn free_after(&self, change: &Change) -> Option<f64> {
        let (leave, enter) = (&change.leave, &change.enter);
        let begins = leave.begin >= self.bounds.free && leave.begin >= self.bounds.soon.min(self.old.length);
        if !(begins && leave.begin <= leave.end && leave.end <= self.old.length && enter.after >= 0.0 && enter.from >= 0.0) { return None; }
        // The old song has its own speed again: the change into it is over.
        let gone = leave.end - leave.begin;
        let echo = change.repeats.iter().map(|r| r.at + r.every * f64::from(r.times)).fold(0.0, f64::max);
        let silent = gone.max(echo);
        if enter.after > silent { return None; }
        let last = [enter.gain.last(), enter.speed.last()].into_iter().flatten().map(|p| p.at);
        let over = last.fold(silent, f64::max);
        let passed = match enter.speed.as_slice() {
            [a, b, c] => a.value * (b.at - enter.after) + (b.value + c.value) / 2.0 * (c.at - b.at) + c.value * (over - c.at),
            _ => over - enter.after,
        };
        let free = enter.from + passed;
        (free <= self.new.length).then_some(free)
    }
}

/// The one speed of the new song that brings its beats to those of the old one, and the place in the new song that falls
/// on the first pair. `None` when it is too far from 1 or a beat is too far off.
fn together(pairs: &[(f64, f64)]) -> Option<(f64, f64)> {
    let count = pairs.len() as f64;
    let start = pairs.first()?.0;
    let (mean_old, mean_new) = (pairs.iter().map(|p| p.0 - start).sum::<f64>() / count, pairs.iter().map(|p| p.1).sum::<f64>() / count);
    let both: f64 = pairs.iter().map(|p| (p.0 - start - mean_old) * (p.1 - mean_new)).sum();
    let own: f64 = pairs.iter().map(|p| (p.0 - start - mean_old).powi(2)).sum();
    if own <= 0.0 { return None; }
    let mut speed = both / own;
    // Nobody hears a thousandth of a percent; a song that needs no change gets none.
    if (speed - 1.0).abs() < 1e-5 { speed = 1.0; }
    if (speed - 1.0).abs() > STRETCH_MOST { return None; }
    let meets = mean_new - speed * mean_old;
    let worst = pairs.iter().map(|p| (p.1 - meets - speed * (p.0 - start)).abs() / speed).fold(0.0, f64::max);
    (worst <= BEATS_APART).then_some((speed, meets))
}

fn change(kind: Kind, begin: f64, end: f64, after: f64, from: f64) -> Change {
    Change {
        kind,
        reason: String::new(),
        leave: Leave { begin, end, gain: Vec::new() },
        enter: Enter { after, from, ..Enter::default() },
        bass: None,
        repeats: Vec::new(),
    }
}
