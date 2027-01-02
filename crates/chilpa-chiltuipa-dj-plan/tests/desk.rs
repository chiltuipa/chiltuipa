//! The planner while music plays, against a clock of the test: late notes, slow computers, and a listener who interferes.
mod common;
use common::{check, thirty, Made};
use chilpa_chiltuipa_dj_plan::*;

fn bare(mut song: Song) -> Song {
    song.notes = SongNotes::default();
    song
}

/// The notes that a look finds.
fn found(all: &Song, known: &SongNotes, what: What) -> SongNotes {
    let mut notes = known.clone();
    match what {
        What::Loudness => {
            (notes.loudness, notes.level) = (all.notes.loudness, all.notes.level.clone());
            (notes.marks, notes.ending) = (all.notes.marks, all.notes.ending);
        }
        What::Beats => {
            (notes.beats, notes.stretches) = (all.notes.beats.clone(), all.notes.stretches.clone());
            (notes.phrases, notes.notes) = (all.notes.phrases.clone(), all.notes.notes.clone());
        }
        What::Voices => notes.voices = all.notes.voices.clone(),
    }
    // Looked at, also when there is nothing.
    if what == What::Beats { notes.beats.get_or_insert_default(); }
    if what == What::Voices { notes.voices.get_or_insert_default(); }
    if what == What::Loudness { notes.level.get_or_insert_default(); }
    notes
}

struct Evening {
    kinds: Vec<Kind>,
    looks: usize,
    /// The most work for one song, as a part of its playing time.
    most: f64,
}

/// Plays all songs on a computer that takes `slow` times as long as a desktop, a quarter of a second at a time.
fn evening(songs: &[Song], slow: f64) -> Evening {
    const STEP: f64 = 0.25;
    // What the looks have found so far.
    let mut known: Vec<Song> = songs.iter().cloned().map(bare).collect();
    let mut desk = Desk::new(known[0].clone(), known[1..].iter().cloned());
    let mut evening = Evening { kinds: Vec::new(), looks: 0, most: 0.0 };
    let (mut entered, mut free) = (0.0, 0.0);
    let mut work: Option<(Look, f64, f64)> = None;
    for (n, song) in songs.iter().enumerate() {
        assert_eq!(desk.playing().id, song.id);
        let (mut position, mut spent) = (entered, 0.0);
        loop {
            desk.at(position);
            if let Some((_, _, left)) = &mut work { *left -= STEP; }
            if let Some((look, takes, _)) = work.take_if(|w| w.2 <= 0.0) {
                spent += takes;
                desk.looked(takes);
                let place = songs.iter().position(|s| s.id == look.song).unwrap();
                known[place].notes = found(&songs[place], &known[place].notes, look.what);
                desk.notes(look.song, known[place].notes.clone());
            }
            if work.is_none() {
                if let Some(look) = desk.look() {
                    let rate = match look.what { What::Loudness => 0.01, What::Beats => 0.1, What::Voices => 0.07 };
                    let takes = rate * slow * look.parts.iter().map(|p| p.1 - p.0).sum::<f64>();
                    evening.looks += 1;
                    work = Some((look, takes, takes));
                }
            }
            if n + 1 == songs.len() {
                assert!(desk.ready().is_none());
                if position >= song.length { break; }
            } else {
                // There is always a change, and it is never in the past.
                let ready = desk.ready().expect("a change is ready");
                assert_eq!((ready.old, ready.new), (song.id, songs[n + 1].id));
                if position + STEP > ready.change.leave.begin {
                    assert!(position <= ready.change.leave.begin, "missed at {position}: {ready:?}");
                    break;
                }
            }
            position += STEP;
        }
        evening.most = evening.most.max(spent / song.length);
        let Some(plan) = desk.ready().cloned() else { continue };
        // Against what was known then: nobody can keep away from a voice that was never looked for.
        free = check(&known[n], &known[n + 1], &plan.change, entered, free);
        entered = plan.change.enter.from;
        evening.kinds.push(plan.change.kind);
        desk.at(plan.change.leave.begin);
        desk.changed(entered);
    }
    evening
}

#[test]
fn a_slow_computer_does_less_and_never_has_a_gap() {
    let more = |k: &&Kind| !matches!(k, Kind::Fade | Kind::Joined | Kind::LastHit);
    // With everything known from the start.
    let most: usize = (0..4).map(|seed| plan(&thirty(seed), &[]).sheet.changes.iter().map(|c| c.kind).filter(|k| more(&k)).count()).sum();
    let mut tricks = Vec::new();
    for slow in [1.0, 2.0, 4.0, 20.0, 1000.0] {
        let mut sum = 0;
        for seed in 0..4 {
            let evening = evening(&thirty(seed), slow);
            assert_eq!(evening.kinds.len(), 29);
            assert!(evening.looks > 0);
            // A first guess about the computer can be wrong once; after that the budget holds.
            assert!(slow > 4.0 || evening.most <= BUDGET + 1e-9, "{slow}: {}", evening.most);
            sum += evening.kinds.iter().filter(more).count();
        }
        tricks.push(sum);
    }
    println!("changes that need more than loudness, of 116: {tricks:?}, with everything known {most}");
    assert!(tricks[0] * 4 > most * 3 && tricks.windows(2).all(|w| w[1] <= w[0]) && tricks[4] == 0, "{tricks:?}");
}

fn two() -> (Song, Song) { (Made::default().song(), Made { id: 2, bpm: 122.0, ..Made::default() }.song()) }

#[test]
fn first_a_plain_change_then_a_better_one() {
    let (old, new) = two();
    let mut desk = Desk::new(bare(old.clone()), [bare(new.clone())]);
    let ready = desk.ready().unwrap().clone();
    assert_eq!((ready.why, ready.change.leave.begin), (Reason::NothingKnown, old.length));
    for song in [&old, &new] { desk.notes(song.id, found(song, &SongNotes::default(), What::Loudness)); }
    assert_eq!(desk.ready().unwrap().why, Reason::NotSure);
    desk.at(20.0);
    for song in [&old, &new] { desk.notes(song.id, song.notes.clone()); }
    let better = desk.ready().unwrap().clone();
    assert!(matches!(better.why, Reason::TogetherFor { .. }));
    // The same as planning at once.
    assert_eq!(better, plan(&[old.clone(), new.clone()], &[]).plans[0]);
    // Shortly before it nothing is exchanged any more, whatever comes.
    desk.at(better.change.leave.begin - PREPARE + 0.1);
    desk.notes(1, SongNotes::default());
    assert!(!desk.refuse(Fault::VoiceCut));
    assert_eq!(desk.ready(), Some(&better));
}

#[test]
fn notes_that_come_too_late_do_not_make_a_change_in_the_past() {
    let (old, new) = two();
    let mut desk = Desk::new(bare(old.clone()), [new.clone()]);
    desk.at(205.0);
    desk.notes(1, old.notes.clone());
    // Ten seconds are enough for a cut.
    assert_eq!(desk.ready().unwrap().change.kind, Kind::CleanCut);
    assert!(desk.ready().unwrap().change.leave.begin >= 205.0 + PREPARE);
    let mut later = Desk::new(bare(old.clone()), [new]);
    later.at(213.0);
    later.notes(1, old.notes.clone());
    let ready = later.ready().unwrap();
    assert!(ready.change.leave.begin >= 213.0 + SOONEST);
    assert_eq!(ready.change.kind, Kind::Fade, "no time to prepare more");
}

#[test]
fn the_listener_interferes() {
    let (old, new) = two();
    let other = Made { id: 3, bpm: 90.0, key: 6, ..Made::default() }.song();
    let mut desk = Desk::new(old.clone(), [new.clone(), other.clone()]);
    // Another queue, at the last moment, by somebody who does not know the notes.
    let begin = desk.ready().unwrap().change.leave.begin;
    desk.at(begin - 1.0);
    assert!(desk.queue([bare(other.clone()), bare(new.clone())]));
    let ready = desk.ready().unwrap();
    assert_eq!(ready.new, 3);
    assert!(ready.change.leave.begin >= begin - 1.0 + SOONEST);
    assert!(!ready.between || ready.why == Reason::NothingFits);
    // A jump behind every planned place, and back.
    desk.jumped(old.length - 0.2);
    assert_eq!(desk.ready().unwrap().change.leave.begin, old.length);
    desk.jumped(30.0);
    assert!(desk.ready().unwrap().change.leave.begin > 150.0);
    // The next song, now: on a beat.
    assert!(desk.skip());
    let now = desk.ready().unwrap().clone();
    assert_eq!(now.why, Reason::Asked);
    assert!((30.5..32.0).contains(&now.change.leave.begin));
    assert!(old.notes.beats.iter().flatten().any(|b| b.time == now.change.leave.begin));
    // While it runs its song stays; the rest of the queue is free.
    desk.at(now.change.leave.begin);
    assert!(!desk.skip() && !desk.queue([new.clone()]) && !desk.queue([]));
    assert!(desk.queue([other.clone()]));
    desk.changed(1.0);
    assert_eq!((desk.playing().id, desk.history(), desk.ready()), (3, [Kind::Fade].as_slice(), None));
    // A queue that was empty.
    assert!(desk.queue([new]));
    assert_eq!(desk.ready().unwrap().new, 2);
}

/// The song that came in with a blend plays on faster or slower for a while. That does not hold up a listener who went back.
#[test]
fn the_next_song_comes_at_once_after_a_jump_back() {
    let (old, new) = two();
    let other = Made { id: 3, bpm: 90.0, key: 6, ..Made::default() }.song();
    let mut desk = Desk::new(old, [new, other]);
    let blend = desk.ready().unwrap().clone();
    assert!(matches!(blend.why, Reason::TogetherFor { .. }) && blend.free > 16.0, "{blend:?}");
    desk.at(blend.change.leave.begin);
    desk.changed(blend.free);
    desk.jumped(0.0);
    assert!(desk.skip());
    let now = desk.ready().unwrap();
    assert_eq!((now.why, now.new), (Reason::Asked, 3));
    assert!((SOONEST..2.0).contains(&now.change.leave.begin), "{now:?}");
}

#[test]
fn what_was_asked_for_stays() {
    let (old, new) = two();
    let other = Made { id: 3, bpm: 90.0, key: 6, ..Made::default() }.song();
    let mut desk = Desk::new(old.clone(), [new, bare(other.clone())]);
    let blend = desk.ready().unwrap().clone();
    desk.at(blend.change.leave.begin);
    // The change into this song is not over yet, so the next one has to wait for it.
    desk.changed(blend.change.enter.from);
    assert!(desk.skip());
    let asked = desk.ready().unwrap().clone();
    assert!(asked.why == Reason::Asked && asked.change.leave.begin >= blend.free);
    assert!(asked.change.leave.begin > blend.change.enter.from + PREPARE);
    desk.notes(3, other.notes);
    assert!(!desk.refuse(Fault::NotesClash));
    // Asking again does not move it.
    desk.at(blend.free - 0.1);
    assert!(desk.skip());
    assert_eq!(desk.ready(), Some(&asked));
    // Another queue that begins with the same song does not call it off.
    assert!(desk.queue([Made { id: 3, bpm: 90.0, ..Made::default() }.song(), old]));
    assert_eq!((desk.ready().unwrap().why, desk.ready().unwrap().new), (Reason::Asked, 3));
}

#[test]
fn the_gain_makes_no_step() {
    let (old, _) = two();
    let new = Made { id: 2, loudness: -14.0, ..Made::default() }.song();
    // Its loudness comes in time.
    let mut desk = Desk::new(old.clone(), [bare(new.clone())]);
    let unknown = desk.gains().1;
    desk.notes(2, new.notes.clone());
    assert!(desk.gains().1 > unknown);
    // Or when the song is heard already.
    let mut desk = Desk::new(old, [bare(new.clone())]);
    desk.at(desk.ready().unwrap().change.leave.begin);
    desk.notes(2, new.notes);
    assert_eq!(desk.gains().1, unknown);
    desk.changed(1.0);
    assert_eq!(desk.gains(), (unknown.unwrap(), None));
}

/// There is nothing simpler than the plain change, so a fault in it takes nothing away from the better ones.
#[test]
fn refusing_the_plain_change_is_no_try() {
    let (old, new) = two();
    let mut desk = Desk::new(bare(old.clone()), [bare(new.clone())]);
    assert!(!desk.refuse(Fault::VoiceCut));
    for song in [&old, &new] {
        desk.notes(song.id, found(song, &SongNotes::default(), What::Loudness));
        let plain = desk.ready().unwrap().clone();
        assert!(!desk.refuse(Fault::VoiceCut));
        assert_eq!(desk.ready(), Some(&plain));
    }
    for song in [&old, &new] { desk.notes(song.id, song.notes.clone()); }
    assert_eq!(desk.ready(), Some(&plan(&[old, new], &[]).plans[0]));
}

#[test]
fn a_fault_is_repaired_three_times() {
    let (old, new) = two();
    for fault in [Fault::VoiceCut, Fault::VoicesTogether, Fault::DrumsApart, Fault::NotesClash, Fault::LoudnessDip, Fault::TailCut] {
        let mut desk = Desk::new(old.clone(), [new.clone()]);
        let mut tried = vec![desk.ready().unwrap().clone()];
        while desk.refuse(fault) {
            let ready = desk.ready().unwrap().clone();
            check(&old, &new, &ready.change, 0.0, 0.0);
            assert!(tried.iter().all(|t| t.change != ready.change), "{fault:?} tries the same again");
            let together = matches!(ready.why, Reason::TogetherFor { .. } | Reason::TwiceTheTempo { .. });
            assert!(fault != Fault::DrumsApart || !together);
            tried.push(ready);
        }
        assert!((2..=TRIES + 1).contains(&tried.len()), "{fault:?}: {}", tried.len());
        let last = tried.last().unwrap();
        assert_eq!((last.change.kind, last.why, last.between), (Kind::Fade, Reason::DidNotPass, false), "{fault:?}");
    }
}

#[test]
fn work_is_given_out_one_at_a_time_and_only_once() {
    let (old, new) = two();
    let mut desk = Desk::new(bare(old), [bare(new)]);
    let mut looks = Vec::new();
    while let Some(look) = desk.look() {
        assert_eq!(desk.look(), None);
        looks.push((look.what, look.song));
        // It failed: no notes come.
        desk.looked(0.5);
    }
    use What::*;
    assert_eq!(looks, [(Loudness, 1), (Loudness, 2), (Beats, 1), (Beats, 2), (Voices, 1), (Voices, 2)]);
}

#[test]
fn the_last_song_of_the_queue_is_looked_at_too() {
    let (old, _) = two();
    let mut desk = Desk::new(bare(old.clone()), []);
    assert_eq!(desk.look().map(|l| (l.what, l.song)), Some((What::Loudness, 1)));
    desk.looked(1.0);
    // Not when it is nearly over.
    desk.at(old.length - PREPARE);
    assert_eq!(desk.look(), None);
}
