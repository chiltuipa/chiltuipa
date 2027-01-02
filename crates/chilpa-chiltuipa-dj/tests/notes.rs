//! The notes of a song: the text in the README is one, and what cannot be is refused with its place.
use chilpa_chiltuipa_dj::{Beat, Chroma, Ending, EndingKind, Error, Mark, Marks, SongNotes, Stretch, Voice, NOTES_VERSION, SILENCE};

fn sure(time: f64) -> Mark { Mark { time, certainty: 1.0 } }

fn song() -> SongNotes {
    SongNotes {
        duration: Some(10.0),
        rate: Some(44_100),
        loudness: Some(-9.0),
        level: Some(vec![SILENCE, -20.0]),
        marks: Marks { first_sound: Some(sure(0.5)), intro_end: Some(sure(2.0)), outro_start: Some(sure(8.0)), last_sound: Some(sure(9.5)) },
        ending: Some(Ending { kind: EndingKind::Hit, certainty: 0.9 }),
        beats: Some(vec![Beat { time: 0.5, place: 1, certainty: 0.9 }, Beat { time: 1.0, place: 2, certainty: 0.8 }]),
        phrases: Some(vec![sure(0.5), sure(4.5)]),
        voices: Some(vec![Voice { from: 2.0, to: 4.0, certainty: 0.7 }, Voice { from: 3.0, to: 3.5, certainty: 0.7 }]),
        notes: Some(vec![
            Chroma { from: 0.5, to: 2.5, strength: [0.5; 12], certainty: 0.5 },
            Chroma { from: 2.5, to: 4.5, strength: [0.0; 12], certainty: 0.5 },
        ]),
        ..SongNotes::default()
    }
}

/// The message about the notes after one thing in them was changed.
fn refused(change: impl FnOnce(&mut SongNotes)) -> String {
    let mut notes = song();
    change(&mut notes);
    let message = notes.check().unwrap_err().to_string();
    assert_eq!(notes.to_json().unwrap_err().to_string(), message, "what is refused is not written either");
    message
}

#[test]
fn the_text_in_the_readme_is_read() {
    // Git on Windows may check the file out with CR LF.
    let readme = include_str!("../README.md").replace("\r\n", "\n");
    let text = readme.split("```json\n").nth(1).unwrap().split("```").next().unwrap();
    let notes = SongNotes::from_json(text).unwrap();
    assert_eq!(notes.duration, Some(200.0));
    assert_eq!(notes.ending, Some(Ending { kind: EndingKind::LongChord, certainty: 0.8 }));
    assert_eq!(notes.beats.as_ref().map(Vec::len), Some(2));
    assert_eq!(SongNotes::from_json(&notes.to_json().unwrap()), Ok(notes));
}

#[test]
fn everything_but_the_version_can_be_missing() {
    let notes = SongNotes::from_json(r#"{ "version": 1 }"#).unwrap();
    assert_eq!(notes, SongNotes::default());
    // Nobody has looked, and nothing is there, are two things.
    let none = SongNotes::from_json(r#"{ "version": 1, "voices": [] }"#).unwrap();
    assert_eq!((notes.voices, none.voices.clone()), (None, Some(vec![])));
    assert_eq!(SongNotes::from_json(&none.to_json().unwrap()), Ok(none));
}

#[test]
fn another_version_is_told_as_that() {
    assert_eq!(SongNotes::from_json("{}"), Err(Error::NoVersion));
    // Its fields may be unknown too; the version is the reason.
    let later = SongNotes::from_json(r#"{ "version": 2, "colour": "blue" }"#);
    assert_eq!(later, Err(Error::Version { found: 2, known: NOTES_VERSION }));
    assert_eq!(refused(|n| n.version = 7), "version 7 is not known here, only version 1");
}

#[test]
fn unknown_fields_and_kinds_are_refused_by_name() {
    for (text, name) in [
        (r#"{ "version": 1, "tempo": 120 }"#, "tempo"),
        (r#"{ "version": 1, "marks": { "middle": null } }"#, "middle"),
        (r#"{ "version": 1, "beats": [{ "time": 1.0, "place": 1, "certainty": 1.0, "loud": true }] }"#, "loud"),
        (r#"{ "version": 1, "ending": { "kind": "bang", "certainty": 1.0 } }"#, "bang"),
    ] {
        let message = SongNotes::from_json(text).unwrap_err().to_string();
        assert!(message.contains(name) && message.contains("line 1"), "{message}");
    }
}

#[test]
fn a_message_does_not_carry_control_characters_of_the_text() {
    let message = SongNotes::from_json(r#"{ "version": 1, "\u001b[2J": 1 }"#).unwrap_err().to_string();
    assert!(message.contains("?[2J") && !message.chars().any(char::is_control), "{message:?}");
    let turned = SongNotes::from_json(r#"{ "version": 1, "a\u202eb\u2066c": 1 }"#).unwrap_err().to_string();
    assert!(turned.contains("a?b?c"), "{turned:?}");
}

#[test]
fn a_song_that_can_be_is_taken() {
    assert_eq!(song().check(), Ok(()));
    // Without a duration nothing is behind the end.
    let mut notes = song();
    notes.duration = None;
    notes.beats = Some(vec![Beat { time: 5000.0, place: 0, certainty: 0.0 }]);
    assert_eq!(notes.check(), Ok(()));
    // The last entry of the level may be a short one.
    let mut notes = song();
    notes.duration = Some(9.95);
    notes.level = Some(vec![-20.0; 100]);
    assert_eq!(notes.check(), Ok(()));
}

#[test]
fn times_out_of_order_are_refused() {
    assert_eq!(refused(|n| n.beats.as_mut().unwrap()[1].time = 0.5), "beats[1].time: 0.5 s is out of order, it has to come after 0.5 s");
    assert!(refused(|n| n.phrases.as_mut().unwrap()[1].time = 0.1).starts_with("phrases[1].time: 0.1 s is out of order"));
    assert!(refused(|n| n.voices.as_mut().unwrap()[1].from = 1.0).starts_with("voices[1].from: 1 s is out of order"));
    assert!(refused(|n| n.voices.as_mut().unwrap()[0].to = 2.0).starts_with("voices[0].to: 2 s is out of order"));
    assert!(refused(|n| n.notes.as_mut().unwrap()[1].from = 2.0).starts_with("notes[1].from: 2 s is out of order"));
    assert!(refused(|n| n.marks.outro_start = Some(sure(1.0))).starts_with("marks.outro_start.time: 1 s is out of order"));
    // Also when the mark between them is missing.
    let far = refused(|n| {
        n.marks.intro_end = None;
        n.marks.outro_start = Some(sure(0.2));
    });
    assert!(far.starts_with("marks.outro_start.time: 0.2 s is out of order"), "{far}");
}

#[test]
fn stretches_overlap_but_begin_in_order() {
    let notes = |list: &[(f64, f64, f64)]| SongNotes {
        stretches: Some(list.iter().map(|&(from, to, certainty)| Stretch { from, to, certainty }).collect()),
        ..song()
    };
    let fine = notes(&[(0.5, 8.0, 0.9), (1.0, 8.5, 0.95)]);
    assert_eq!(SongNotes::from_json(&fine.to_json().unwrap()), Ok(fine));
    let wrong = |list| notes(list).check().unwrap_err().to_string();
    assert!(wrong(&[(1.0, 8.5, 0.9), (0.5, 8.0, 0.9)]).starts_with("stretches[1].from: 0.5 s is out of order"));
    assert!(wrong(&[(1.0, 1.0, 0.9)]).starts_with("stretches[0].to: 1 s is out of order"));
    assert!(wrong(&[(1.0, 11.0, 0.9)]).starts_with("stretches[0].to: 11 s is behind the end"));
    assert!(wrong(&[(1.0, 8.5, 1.5)]).starts_with("stretches[0].certainty"));
}

#[test]
fn times_behind_the_end_are_refused() {
    assert_eq!(refused(|n| n.marks.last_sound = Some(sure(10.5))), "marks.last_sound.time: 10.5 s is behind the end at 10 s");
    assert!(refused(|n| n.beats.as_mut().unwrap()[1].time = 11.0).starts_with("beats[1].time: 11 s is behind the end"));
    assert!(refused(|n| n.phrases.as_mut().unwrap()[1].time = 11.0).starts_with("phrases[1].time: 11 s is behind the end"));
    assert!(refused(|n| n.voices.as_mut().unwrap()[1].to = 11.0).starts_with("voices[1].to: 11 s is behind the end"));
    assert!(refused(|n| n.notes.as_mut().unwrap()[1].to = 11.0).starts_with("notes[1].to: 11 s is behind the end"));
    assert!(refused(|n| n.level = Some(vec![-20.0; 103])).starts_with("level[102]: "));
}

#[test]
fn numbers_out_of_range_are_refused() {
    assert_eq!(refused(|n| n.beats.as_mut().unwrap()[0].certainty = 1.5), "beats[0].certainty: 1.5 is not between 0 and 1");
    assert!(refused(|n| n.beats.as_mut().unwrap()[0].time = f64::NAN).starts_with("beats[0].time: NaN is not between"));
    assert!(refused(|n| n.marks.first_sound = Some(sure(-0.1))).starts_with("marks.first_sound.time: -0.1 is not between"));
    assert!(refused(|n| n.duration = Some(f64::INFINITY)).starts_with("duration: inf is not between"));
    assert!(refused(|n| n.rate = Some(0)).starts_with("rate: 0 is not between"));
    assert!(refused(|n| n.loudness = Some(f64::NEG_INFINITY)).starts_with("loudness: -inf is not between"));
    assert!(refused(|n| n.level = Some(vec![-20.0, -121.0])).starts_with("level[1]: -121 is not between"));
    assert!(refused(|n| n.ending = Some(Ending { kind: EndingKind::Cut, certainty: -1.0 })).starts_with("ending.certainty: -1 is"));
    assert!(refused(|n| n.notes.as_mut().unwrap()[1].strength[11] = 1.1).starts_with("notes[1].strength[11]: 1.1 is"));
}
