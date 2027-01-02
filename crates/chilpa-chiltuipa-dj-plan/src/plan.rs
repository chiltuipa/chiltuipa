//! Which of the changes that fit is taken.
use crate::format::{Change, Kind, MixSheet, SheetSong};
use crate::kinds::{Bounds, Candidate, Pair};
use crate::reason::Reason;
use crate::song::{Known, Song};

/// The loudness every song is brought to, in LUFS. Only downwards: how far a quiet song could be raised without
/// clipping is not in its notes.
pub const LOUDNESS: f64 = -18.0;
/// What a song is taken for whose loudness nobody has measured. Too quiet is the smaller mistake.
const LOUDNESS_UNKNOWN: f64 = -9.0;

/// One planned change.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The songs, by [`Song::id`].
    pub old: u64,
    pub new: u64,
    pub change: Change,
    /// The same as `change.reason`, as data.
    pub why: Reason,
    /// Nothing fits these two songs well: another song between them would help.
    pub between: bool,
    /// Until this place in the new song the change is not over.
    pub free: f64,
}

/// What a rehearsal can find wrong with a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fault {
    /// A voice is cut in a word.
    VoiceCut,
    VoicesTogether,
    /// The drums of the two songs are apart.
    DrumsApart,
    NotesClash,
    LoudnessDip,
    /// The end of a sound is cut off.
    TailCut,
    /// The listener does not want this kind here.
    Unwanted,
}

/// A change that was rehearsed, and what was wrong with it.
pub(crate) type Refused = (Fault, Change, Reason);

/// Plain changes may repeat. The others are heard as a trick, and never twice in a row.
fn is_plain(kind: Kind) -> bool { matches!(kind, Kind::Joined | Kind::LastHit | Kind::Fade) }

/// The ones that draw attention: at most one change in three.
fn is_showy(kind: Kind) -> bool { matches!(kind, Kind::EchoAndDrop | Kind::HalfOrDouble) }

/// `history` has the newest change last.
fn may_follow(kind: Kind, history: &[Kind]) -> bool {
    is_plain(kind) || (history.last() != Some(&kind) && !(is_showy(kind) && history.iter().rev().take(2).any(|k| is_showy(*k))))
}

/// Whether the fault that was found would be in this change too.
fn has_fault(candidate: &Candidate, (fault, change, why): &Refused) -> bool {
    let same_place = (candidate.change.leave.end - change.leave.end).abs() < 1.0;
    let same_kind = candidate.change.kind == change.kind;
    let beats_together = |why: &Reason| matches!(why, Reason::TogetherFor { .. } | Reason::TwiceTheTempo { .. });
    let both_play = candidate.change.leave.end > candidate.change.leave.begin;
    match fault {
        // The beats of one of the two are not where the notes say.
        Fault::DrumsApart if beats_together(why) => beats_together(&candidate.why),
        Fault::VoicesTogether | Fault::NotesClash => same_place && (same_kind || both_play),
        Fault::Unwanted => same_kind,
        _ => same_place,
    }
}

/// The best change between two songs. The same input gives the same answer.
pub(crate) fn choose(pair: &Pair, history: &[Kind], refused: &[Refused], tries_left: bool) -> Plan {
    let playable = |c: Candidate| pair.free_after(&c.change).map(|free| (c, free));
    let mut good: Vec<(Candidate, f64)> = pair.good().into_iter().filter_map(playable).collect();
    let fitting = good.len();
    good.retain(|(c, _)| may_follow(c.change.kind, history));
    let fresh = good.len();
    good.retain(|(c, _)| tries_left && !refused.iter().any(|r| has_fault(c, r)));
    let best = good.into_iter().reduce(|best, next| {
        let order = next.0.score.total_cmp(&best.0.score).then(best.0.change.leave.begin.total_cmp(&next.0.change.leave.begin));
        if order.is_gt() { next } else { best }
    });
    let (mut candidate, free) = best.unwrap_or_else(|| last_resort(pair, pair.plain()));
    if candidate.why == Reason::NothingFits && fitting > 0 {
        candidate.why = if fresh == 0 { Reason::JustUsed } else { Reason::DidNotPass };
    }
    finish(pair, candidate, free)
}

/// The change for a listener who does not want to wait.
pub(crate) fn asked(pair: &Pair) -> Plan {
    let (candidate, free) = last_resort(pair, pair.asked());
    finish(pair, candidate, free)
}

/// `candidate`, or when a very short song has no room for it, one song right behind the other.
fn last_resort(pair: &Pair, candidate: Candidate) -> (Candidate, f64) {
    if let Some(free) = pair.free_after(&candidate.change) { return (candidate, free); }
    let Candidate { mut change, why, score } = candidate;
    // The ending stays, only what overlaps goes.
    if why != Reason::Asked { change.leave.begin = change.leave.end.max(pair.bounds.free); }
    let floor = pair.bounds.free.min(pair.old.length);
    change.leave.begin = change.leave.begin.clamp(floor, pair.old.length);
    change.leave.end = change.leave.begin;
    change.leave.gain.clear();
    change.enter.after = 0.0;
    change.enter.from = change.enter.from.min(pair.new.length);
    change.bass = None;
    let why = if matches!(why, Reason::Asked | Reason::SameAlbum | Reason::AsItIs) { why } else { Reason::AtTheEnd };
    let free = change.enter.from;
    (Candidate { change, why, score }, free)
}

fn finish(pair: &Pair, candidate: Candidate, free: f64) -> Plan {
    let Candidate { mut change, why, .. } = candidate;
    let between = why == Reason::NothingFits;
    change.reason = why.to_string();
    if between { change.reason.push_str(" Another song in between would fit better."); }
    Plan { old: pair.old.song.id, new: pair.new.song.id, change, why, between, free }
}

/// The gain of a song. Songs that follow each other on an album keep the one of the song before, as on the record.
pub(crate) fn gain(song: &Song, before: Option<(&Song, f64)>) -> f64 {
    if let Some((_, gain)) = before.filter(|(before, _)| before.leads_to(song)) { return gain; }
    let loudness = song.notes.loudness.filter(|l| (-70.0..=10.0).contains(l)).unwrap_or(LOUDNESS_UNKNOWN);
    10f64.powf((LOUDNESS - loudness) / 20.0).min(1.0)
}

/// A whole queue, planned at once.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Set {
    pub sheet: MixSheet,
    /// One for each change of the sheet.
    pub plans: Vec<Plan>,
}

/// Plans the changes between all songs in their order. `history` are the kinds of the last changes before them, the
/// newest last.
pub fn plan(songs: &[Song], history: &[Kind]) -> Set {
    let mut history = history.to_vec();
    let known: Vec<Known> = songs.iter().map(Known::new).collect();
    let mut set = Set::default();
    let mut before: Option<(&Song, f64)> = None;
    for song in &known {
        let gain = gain(song.song, before);
        before = Some((song.song, gain));
        set.sheet.songs.push(SheetSong { file: song.song.file.clone(), duration: Some(song.length), gain });
    }
    let mut bounds = Bounds::default();
    for (old, new) in known.iter().zip(known.iter().skip(1)) {
        let plan = choose(&Pair { old, new, bounds }, &history, &[], true);
        bounds = Bounds { entered: plan.change.enter.from, free: plan.free, ..Bounds::default() };
        history.push(plan.change.kind);
        set.sheet.changes.push(plan.change.clone());
        set.plans.push(plan);
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{Change, Enter, Leave};

    #[test]
    fn last_resort_clamps_leave_into_song() {
        let old = Song { id: 1, length: 3.2623323823563752, ..Song::default() };
        let new = Song { id: 2, length: 10.0, ..Song::default() };
        let (old, new) = (Known::new(&old), Known::new(&new));
        let pair = Pair { old: &old, new: &new, bounds: Bounds::default() };
        let past = old.length.to_bits() + 1;
        let bad = Candidate {
            change: Change {
                kind: Kind::Fade,
                reason: String::new(),
                leave: Leave { begin: 0.25, end: f64::from_bits(past), gain: Vec::new() },
                enter: Enter { after: 0.0, from: 0.0, gain: Vec::new(), speed: Vec::new() },
                bass: None,
                repeats: Vec::new(),
            },
            why: Reason::FadesByItself,
            score: 0.0,
        };
        let (fixed, free) = last_resort(&pair, bad);
        assert_eq!(fixed.change.leave.begin, old.length);
        assert_eq!(fixed.change.leave.end, old.length);
        assert_eq!(fixed.why, Reason::AtTheEnd);
        assert_eq!(free, 0.0);
    }
}
