//! Any notes and any sheet that can be come back as they were written; anything else is refused and never a panic.
use proptest::prelude::*;
use chilpa_chiltuipa_dj::{
    Beat, Change, Chroma, Ending, EndingKind, Enter, Error, Kind, Leave, Mark, Marks, MixSheet, Point, Repeat, Song, SongNotes, Stretch, Voice,
    PAUSE_MOST,
};
use serde_json::{json, Value};

const END: f64 = 500.0;

/// Times in order, each later than the one before, all before [`END`].
fn times(most: usize) -> impl Strategy<Value = Vec<f64>> {
    prop::collection::vec(0.001f64..1.0, 0..most).prop_map(|steps| {
        let mut at = 0.0;
        steps.into_iter().map(|step| { at += step; at }).collect()
    })
}

fn mark() -> impl Strategy<Value = f64> { 0.0f64..=1.0 }

fn marks() -> impl Strategy<Value = Marks> {
    (prop::array::uniform4(0.0f64..END), prop::array::uniform4(prop::option::of(mark()))).prop_map(|(mut at, sure)| {
        at.sort_by(f64::total_cmp);
        let mark = |n: usize| sure[n].map(|certainty| Mark { time: at[n], certainty });
        Marks { first_sound: mark(0), intro_end: mark(1), outro_start: mark(2), last_sound: mark(3) }
    })
}

fn ending() -> impl Strategy<Value = Ending> {
    let kinds = vec![EndingKind::Hit, EndingKind::LongChord, EndingKind::Fade, EndingKind::Cut, EndingKind::Unknown];
    (prop::sample::select(kinds), mark()).prop_map(|(kind, certainty)| Ending { kind, certainty })
}

fn notes() -> impl Strategy<Value = SongNotes> {
    let measured = (
        prop::option::of(Just(END)),
        prop::option::of(1u32..=768_000),
        prop::option::of(-120.0f64..=40.0),
        prop::option::of(prop::collection::vec(-120.0f64..=40.0, 0..50)),
    );
    let judged = (
        prop::option::of(times(60)),
        prop::option::of(times(20)),
        prop::option::of(times(40)),
        prop::option::of(times(20)),
        prop::array::uniform12(0.0f64..=1.0),
        any::<u8>(),
        mark(),
    );
    (measured, marks(), prop::option::of(ending()), judged).prop_map(|(measured, marks, ending, judged)| {
        let (duration, rate, loudness, level) = measured;
        let (beats, phrases, voices, notes, strength, place, certainty) = judged;
        let pairs = |at: Vec<f64>| -> Vec<(f64, f64)> { at.windows(2).map(|w| (w[0], w[1])).collect() };
        SongNotes {
            duration,
            rate,
            loudness,
            level,
            marks,
            ending,
            beats: beats.map(|b| b.into_iter().map(|time| Beat { time, place, certainty }).collect()),
            stretches: voices.clone().map(|v| pairs(v).into_iter().map(|(from, to)| Stretch { from, to, certainty }).collect()),
            phrases: phrases.map(|p| p.into_iter().map(|time| Mark { time, certainty }).collect()),
            voices: voices.map(|v| pairs(v).into_iter().map(|(from, to)| Voice { from, to, certainty }).collect()),
            notes: notes.map(|n| pairs(n).into_iter().map(|(from, to)| Chroma { from, to, strength, certainty }).collect()),
            ..SongNotes::default()
        }
    })
}

/// Points between two times of the change, in order.
fn points(from: f64, to: f64, least: f64, most: f64) -> impl Strategy<Value = Vec<Point>> {
    prop::collection::vec((0.01f64..1.0, least..most), 0..5).prop_map(move |steps| {
        let step = (to - from) / 5.0;
        let mut at = from;
        steps.into_iter().map(|(part, value)| { at += part * step; Point { at, value } }).collect()
    })
}

fn repeat() -> impl Strategy<Value = Repeat> {
    (0.0f64..1.0, 0.1f64..1.0, 0.0f64..5.0, 0.1f64..1.0, 1u32..8, 0.0f64..=1.0, any::<bool>()).prop_map(
        |(from, length, at, every, times, fade, without_bass)| Repeat { from, to: from + length, at, every, times, fade, without_bass },
    )
}

/// A change that begins between 100 and 150 s of the old song and is over within 40 s of the new one.
fn change() -> impl Strategy<Value = Change> {
    let kinds = vec![
        Kind::Joined, Kind::LastHit, Kind::CleanCut, Kind::EchoAndDrop, Kind::Fade, Kind::CallAndAnswer, Kind::BassHandover,
        Kind::LongBlend, Kind::HalfOrDouble, Kind::SpeedingUp,
    ];
    // The old song is heard for 10 s of its own, so for at least 9 s at any speed up to 1.1.
    let leave = (100.0f64..150.0, points(0.0, 9.0, 0.0, 4.0), points(0.0, 9.0, 0.0, 1.0), points(0.0, 9.0, 0.9, 1.1))
        .prop_map(|(begin, gain, music, speed)| Leave { begin, end: begin + 10.0, gain, music, speed });
    let enter = (0.0f64..5.0, 0.0f64..10.0, points(5.0, 9.0, 0.0, 4.0), points(5.0, 9.0, 0.0, 1.0), points(5.0, 9.0, 0.9, 1.1))
        .prop_map(|(after, from, gain, music, speed)| Enter { after, from, gain, music, speed });
    (prop::sample::select(kinds), any::<String>(), leave, enter, prop::option::of(5.0f64..9.0), prop::collection::vec(repeat(), 0..3))
        .prop_map(|(kind, reason, leave, enter, bass, repeats)| Change { kind, reason, leave, enter, bass, repeats })
}

fn sheet() -> impl Strategy<Value = MixSheet> {
    let song = (any::<String>(), prop::option::of(200.0f64..END), 0.0f64..=4.0)
        .prop_map(|(file, duration, gain)| Song { file, duration, gain });
    (song.clone(), prop::collection::vec((change(), song), 0..5)).prop_map(|(first, rest)| {
        let (changes, mut songs): (Vec<Change>, Vec<Song>) = rest.into_iter().unzip();
        songs.insert(0, first);
        MixSheet::new(songs, changes)
    })
}

/// The number of objects in a text; the one with the number `which` gets a field nobody knows.
fn add_field(value: &mut Value, which: usize, seen: &mut usize) {
    match value {
        Value::Object(fields) => {
            let here = *seen == which;
            *seen += 1;
            for value in fields.values_mut() { add_field(value, which, seen); }
            if here { fields.insert("nobody_knows".into(), json!(1)); }
        }
        Value::Array(values) => for value in values { add_field(value, which, seen); },
        _ => {}
    }
}

/// The text with a field too many in one of its objects.
fn with_a_field_more(text: &str, pick: prop::sample::Index) -> String {
    let mut value: Value = serde_json::from_str(text).unwrap();
    let mut objects = 0;
    add_field(&mut value, usize::MAX, &mut objects);
    add_field(&mut value, pick.index(objects), &mut 0);
    value.to_string()
}

/// Any number a program could hand over by mistake.
fn number() -> impl Strategy<Value = f64> { prop_oneof![any::<f64>(), 0.0f64..200.0, Just(0.0), Just(f64::NAN), Just(f64::INFINITY)] }

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn notes_come_back_as_they_were_written(notes in notes()) {
        prop_assert_eq!(SongNotes::from_json(&notes.to_json().unwrap()), Ok(notes));
    }

    #[test]
    fn a_sheet_comes_back_as_it_was_written(sheet in sheet()) {
        prop_assert_eq!(MixSheet::from_json(&sheet.to_json().unwrap()), Ok(sheet));
    }

    #[test]
    fn a_field_more_is_refused_wherever_it_is(notes in notes(), sheet in sheet(), pick in any::<prop::sample::Index>()) {
        for error in [
            SongNotes::from_json(&with_a_field_more(&notes.to_json().unwrap(), pick)).unwrap_err(),
            MixSheet::from_json(&with_a_field_more(&sheet.to_json().unwrap(), pick)).unwrap_err(),
        ] {
            prop_assert!(matches!(&error, Error::Json(what) if what.contains("nobody_knows")), "{}", error);
        }
    }

    #[test]
    fn another_version_is_refused(mut notes in notes(), mut sheet in sheet(), version in any::<u32>()) {
        prop_assume!(version != 1);
        notes.version = version;
        sheet.version = version;
        let refused = Error::Version { found: version.into(), known: 1 };
        prop_assert_eq!(SongNotes::from_json(&serde_json::to_string(&notes).unwrap()), Err(refused.clone()));
        prop_assert_eq!(MixSheet::from_json(&serde_json::to_string(&sheet).unwrap()), Err(refused));
    }

    #[test]
    fn beats_in_the_wrong_order_are_refused(mut notes in notes(), at in times(60), pick in any::<prop::sample::Index>()) {
        prop_assume!(at.len() > 1);
        let mut beats: Vec<Beat> = at.into_iter().map(|time| Beat { time, place: 0, certainty: 0.5 }).collect();
        let n = pick.index(beats.len() - 1);
        beats.swap(n, n + 1);
        notes.beats = Some(beats);
        let refused = matches!(notes.check(), Err(Error::Order { .. }));
        prop_assert!(refused);
    }

    #[test]
    fn a_time_behind_the_end_is_refused(mut notes in notes(), mut sheet in sheet(), more in 0.001f64..1000.0) {
        notes.duration = Some(END);
        notes.phrases = Some(vec![Mark { time: END + more, certainty: 1.0 }]);
        let refused = matches!(notes.check(), Err(Error::BehindEnd { .. }));
        prop_assert!(refused);
        prop_assume!(!sheet.changes.is_empty());
        sheet.songs[0].duration = Some(END);
        sheet.changes[0].leave.end = END + more;
        let refused = matches!(sheet.check(), Err(Error::BehindEnd { .. }));
        prop_assert!(refused);
    }

    /// Whatever the numbers are: no panic, and what is written can be read.
    #[test]
    fn any_numbers_are_taken_or_refused(mut sheet in sheet(), n in prop::collection::vec(number(), 12), times in any::<u32>()) {
        prop_assume!(!sheet.changes.is_empty());
        let change = &mut sheet.changes[0];
        change.leave = Leave { begin: n[0], end: n[1], gain: vec![], music: vec![], speed: vec![Point { at: n[2], value: n[3] }] };
        change.enter = Enter { after: n[4], from: n[5], gain: vec![], music: vec![], speed: vec![Point { at: n[6], value: n[7] }] };
        change.repeats = vec![Repeat { from: n[8], to: n[9], at: n[10], every: n[11], times, fade: 0.5, without_bass: false }];
        if let Ok(text) = sheet.to_json() { prop_assert_eq!(MixSheet::from_json(&text), Ok(sheet)); }
    }

    /// After a cut only the repeats are heard. A sheet that is taken has no silence longer than the pause that is
    /// allowed, and where a gap is named nothing is heard.
    #[test]
    fn no_silence_in_a_sheet_that_is_taken(repeats in prop::collection::vec(repeat(), 0..8), first in 0.0f64..0.5, after in 0.0f64..6.0) {
        let mut repeats = repeats;
        // Often one that starts with the cut, so that both answers come up.
        if let (true, Some(last)) = (first < 0.4, repeats.last_mut()) { last.at = 0.0; }
        let change = Change {
            kind: Kind::EchoAndDrop,
            reason: String::new(),
            leave: Leave { begin: 100.0, end: 100.0, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: repeats.clone(),
        };
        let heard = |at: f64, slack: f64| repeats.iter().any(|r| (0..r.times).any(|n| {
            let from = r.at + r.every * f64::from(n);
            (from..=from + r.to - r.from + slack).contains(&at)
        }));
        match MixSheet::new(vec![Song::new("a"), Song::new("b")], vec![change]).check() {
            Ok(()) => {
                for n in 0..600 {
                    let at = f64::from(n) / 100.0;
                    prop_assert!(at >= after || heard(at, PAUSE_MOST + 1e-5), "silent at {}", at);
                }
            }
            Err(Error::Gap { from, to, .. }) => {
                prop_assert!(from < to && to <= after && !heard((from + to) / 2.0, 0.0), "heard between {} and {}", from, to);
            }
            Err(error) => return Err(TestCaseError::fail(error.to_string())),
        }
    }

    #[test]
    fn any_text_is_read_or_refused(text in any::<String>(), cut in any::<prop::sample::Index>(), sheet in sheet()) {
        let _ = (SongNotes::from_json(&text), MixSheet::from_json(&text));
        // A text that was not written to its end.
        let whole = serde_json::to_string(&sheet).unwrap();
        let mut end = cut.index(whole.len());
        while !whole.is_char_boundary(end) { end -= 1; }
        prop_assert!(MixSheet::from_json(&whole[..end]).is_err());
    }
}
