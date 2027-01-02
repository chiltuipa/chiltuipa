//! Whatever the notes say and whatever the listener does: no panic, and a change that can be played.
mod common;
use common::Made;
use proptest::prelude::*;
use chilpa_chiltuipa_dj_plan::*;

fn number() -> impl Strategy<Value = f64> {
    prop_oneof![8 => 0.0f64..400.0, 1 => any::<f64>(), 1 => prop::sample::select(vec![0.0, f64::NAN, f64::INFINITY, -1.0, 1e300])]
}

fn certainty() -> impl Strategy<Value = f64> { prop_oneof![5 => 0.0f64..=1.0, 1 => number()] }

fn mark() -> impl Strategy<Value = Option<Mark>> { prop::option::of((number(), certainty()).prop_map(|(time, certainty)| Mark { time, certainty })) }

fn kind() -> impl Strategy<Value = EndingKind> {
    prop::sample::select(vec![EndingKind::Hit, EndingKind::LongChord, EndingKind::Fade, EndingKind::Cut, EndingKind::Unknown])
}

/// Notes without any sense.
fn nonsense() -> impl Strategy<Value = SongNotes> {
    let list = 0..40usize;
    (
        prop::option::of(number()),
        prop::option::of(prop::collection::vec(prop_oneof![5 => -70.0f64..0.0, 1 => number()], 0..3000)),
        prop::array::uniform4(mark()),
        prop::option::of((kind(), certainty()).prop_map(|(kind, certainty)| Ending { kind, certainty })),
        prop::option::of(prop::collection::vec((number(), any::<u8>(), certainty()).prop_map(|(time, place, certainty)| Beat { time, place, certainty }), list.clone())),
        prop::option::of(prop::collection::vec((number(), number(), certainty()).prop_map(|(from, to, certainty)| Stretch { from, to, certainty }), list.clone())),
        prop::option::of(prop::collection::vec((number(), certainty()).prop_map(|(time, certainty)| Mark { time, certainty }), list.clone())),
        prop::option::of(prop::collection::vec((number(), number(), certainty()).prop_map(|(from, to, certainty)| Voice { from, to, certainty }), list.clone())),
        prop::option::of(prop::collection::vec(
            (number(), number(), prop::array::uniform12(certainty()), certainty())
                .prop_map(|(from, to, strength, certainty)| Chroma { from, to, strength, certainty }),
            list,
        )),
    )
        .prop_map(|(loudness, level, m, ending, beats, stretches, phrases, voices, notes)| SongNotes {
            loudness,
            level,
            marks: Marks { first_sound: m[0], intro_end: m[1], outro_start: m[2], last_sound: m[3] },
            ending,
            beats,
            stretches,
            phrases,
            voices,
            notes,
        })
}

/// A song that could be, with a field or two that could not.
fn song() -> impl Strategy<Value = Song> {
    let made = (60.0f64..180.0, 5.0f64..300.0, 0usize..12, kind(), 0usize..9, 0usize..17, 0usize..30, any::<bool>());
    let made = made.prop_map(|(bpm, seconds, key, ending, bare_bars, before_voice, after_voice, sung)| {
        Made { bpm, seconds, key, ending, bare_bars, before_voice, after_voice, sung, ..Made::default() }.song()
    });
    let album = prop::option::of((0u64..2, any::<u32>()).prop_map(|(album, number)| Place { album, number }));
    (made, nonsense(), any::<u8>(), prop_oneof![9 => Just(None), 1 => number().prop_map(Some)], album, prop::bool::weighted(0.1)).prop_map(
        |(mut song, nonsense, which, length, album, as_is)| {
            let notes = &mut song.notes;
            if which & 1 > 0 && which & 128 > 0 { (notes.level, notes.loudness) = (nonsense.level, nonsense.loudness); }
            if which & 2 > 0 && which & 64 > 0 { notes.marks = nonsense.marks; }
            if which & 4 > 0 && which & 128 > 0 { notes.beats = nonsense.beats; }
            if which & 4 > 0 && which & 64 > 0 { notes.stretches = nonsense.stretches; }
            if which & 8 > 0 && which & 64 > 0 { notes.voices = nonsense.voices; }
            if which & 16 > 0 && which & 128 > 0 { notes.notes = nonsense.notes; }
            if which & 32 > 0 && which & 64 > 0 { notes.phrases = nonsense.phrases; }
            (song.album, song.as_is) = (album, as_is);
            song.length = length.unwrap_or(song.length);
            song
        },
    )
}

/// It can be played: numbers, in order, inside the songs, without a gap.
fn playable(old: &Song, new: &Song, plan: &Plan, free: f64) -> Result<(), TestCaseError> {
    let (change, inside) = (&plan.change, |s: &Song| if s.length.is_finite() { s.length.clamp(0.0, 1e7) } else { 0.0 });
    let (leave, enter) = (&change.leave, &change.enter);
    prop_assert!(leave.begin >= free && leave.begin <= leave.end && leave.end <= inside(old), "{:?}", plan);
    prop_assert!(enter.from >= 0.0 && enter.from <= plan.free && plan.free <= inside(new), "{:?}", plan);
    let echo = change.repeats.iter().map(|r| r.at + r.every * f64::from(r.times)).fold(0.0, f64::max);
    prop_assert!(enter.after >= 0.0 && enter.after <= echo.max(leave.end - leave.begin), "{:?}", plan);
    for points in [&leave.gain, &enter.gain, &enter.speed] {
        prop_assert!(points.iter().all(|p| p.at.is_finite() && (0.0..=1.05).contains(&p.value)), "{:?}", plan);
        prop_assert!(points.windows(2).all(|w| w[0].at < w[1].at), "{:?}", plan);
    }
    Ok(())
}

#[derive(Debug, Clone)]
enum Event {
    Plays(f64),
    Jump(f64),
    Notes(usize, Box<SongNotes>),
    Queue(Vec<usize>),
    Refuse,
    Skip,
    Change,
    Look(f64),
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        4 => (0.0f64..60.0).prop_map(Event::Plays),
        1 => number().prop_map(Event::Jump),
        2 => (0usize..5, nonsense()).prop_map(|(n, notes)| Event::Notes(n, Box::new(notes))),
        1 => prop::collection::vec(0usize..5, 0..4).prop_map(Event::Queue),
        1 => Just(Event::Refuse),
        1 => Just(Event::Skip),
        2 => Just(Event::Change),
        2 => number().prop_map(Event::Look),
    ]
}

/// A change of two songs at any places, with any gains and speed.
fn any_change() -> impl Strategy<Value = Change> {
    let points = || prop::collection::vec((number(), number()).prop_map(|(at, value)| Point { at, value }), 0..3);
    (number(), number(), number(), number(), points(), points(), points()).prop_map(|(begin, end, after, from, out, gain, speed)| Change {
        kind: Kind::LongBlend,
        reason: String::new(),
        leave: Leave { begin, end, gain: out },
        enter: Enter { after, from, gain, speed },
        bass: None,
        repeats: Vec::new(),
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn notes_rub_between_nothing_and_all(old in nonsense(), new in nonsense(), change in any_change(), seconds in number()) {
        // Gains that are no numbers give no number, which is no figure the planner accepts.
        let rubs = rub(&old, &new, &change, seconds);
        prop_assert!(rubs.is_none_or(|r| r.is_nan() || (0.0..=1.0 + 1e-9).contains(&r)), "{rubs:?}");
    }

    #[test]
    fn any_songs_have_a_plan(songs in prop::collection::vec(song(), 0..6)) {
        let set = plan(&songs, &[]);
        prop_assert_eq!(set.sheet.changes.len(), songs.len().saturating_sub(1));
        prop_assert!(set.sheet.songs.iter().all(|s| s.gain > 0.0 && s.gain <= 1.0));
        let mut free = 0.0;
        for (pair, plan) in songs.windows(2).zip(&set.plans) {
            playable(&pair[0], &pair[1], plan, free)?;
            free = plan.free;
        }
    }

    #[test]
    fn any_evening_has_a_change_ready(songs in prop::collection::vec(song(), 5), events in prop::collection::vec(event(), 0..40)) {
        let mut songs = songs;
        for (n, song) in songs.iter_mut().enumerate() { song.id = n as u64; }
        let mut desk = Desk::new(songs[0].clone(), songs[1..].iter().cloned());
        let mut queue: Vec<usize> = (1..5).collect();
        let mut position = 0.0f64;
        for event in events {
            match event {
                Event::Plays(seconds) => { position += seconds; desk.at(position); }
                Event::Jump(to) => { desk.jumped(to); if to.is_finite() { position = to.max(0.0); } }
                Event::Notes(n, notes) => { songs[n].notes = (*notes).clone(); desk.notes(n as u64, *notes); }
                Event::Queue(to) => if desk.queue(to.iter().map(|n| songs[*n].clone())) { queue = to; },
                Event::Refuse => { desk.refuse(Fault::VoiceCut); }
                Event::Skip => { desk.skip(); }
                Event::Change => if let Some(plan) = desk.ready().cloned() {
                    desk.changed(plan.change.enter.from);
                    position = plan.change.enter.from;
                    queue.remove(0);
                },
                Event::Look(seconds) => { desk.look(); desk.looked(seconds); }
            }
            let ready = desk.ready();
            prop_assert_eq!(ready.map(|p| p.new), queue.first().map(|n| *n as u64));
            if let Some(plan) = ready {
                let new = &songs[queue[0]];
                playable(desk.playing(), new, plan, 0.0)?;
            }
        }
    }
}

/// Regression for `Pair::faded` rounding past `old.length` (from seed
/// `cc 397a6d7961fbd2f584de55d1773bb17d3ece4f1094268f8efa952f1c14995408`):
/// ending the last voice line at 0.264 makes `fade()` start at `at = 0.264` with
/// `length = 2.9983323823563754`, whose sum `3.2623323823563757` rounds one ULP
/// past `old.length` (`3.2623323823563752`). Without clamping in `faded()`,
/// `free_after` rejects the fade and `last_resort` turns it into `AtTheEnd`.
#[test]
fn fade_does_not_round_past_song_length() {
    let mut level = vec![-120.0, -17.0];
    level.extend((0..43).map(|i| -32.100003 - f64::from(i) * 0.3));
    level.extend([-120.0; 5]);
    let old = Song {
        id: 0,
        file: "0.flac".into(),
        length: 3.2623323823563752,
        notes: SongNotes {
            loudness: Some(-9.0),
            level: Some(level),
            marks: Marks { first_sound: Some(Mark { time: 0.2, certainty: 0.9 }), ..Marks::default() },
            ending: Some(Ending { kind: EndingKind::Fade, certainty: 0.9 }),
            voices: Some(vec![Voice { from: 0.0, to: 0.264, certainty: 1.0 }]),
            ..SongNotes::default()
        },
        ..Song::default()
    };
    let new = Song {
        id: 4,
        file: "4.flac".into(),
        length: 197.99077674743546,
        notes: SongNotes {
            loudness: Some(-9.0),
            level: Some(vec![-120.0, -17.0, -17.0]),
            ..SongNotes::default()
        },
        ..Song::default()
    };
    let desk = Desk::new(old.clone(), [new.clone()]);
    let ready = desk.ready().expect("a change is ready");
    assert_eq!(ready.why, Reason::FadesByItself, "{ready:?}");
    assert_eq!(ready.change.leave.begin, 0.264, "{ready:?}");
    assert_eq!(ready.change.leave.end, old.length, "{ready:?}");
    playable(&old, &new, ready, 0.0).expect("plan is playable");
    let set = plan(&[old.clone(), new.clone()], &[]);
    assert_eq!(set.plans[0].why, Reason::FadesByItself, "{:?}", set.plans[0]);
    assert_eq!(set.plans[0].change.leave.end, old.length, "{:?}", set.plans[0]);
    playable(&old, &new, &set.plans[0], 0.0).expect("set plan is playable");
}
