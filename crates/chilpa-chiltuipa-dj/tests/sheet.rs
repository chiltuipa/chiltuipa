//! The sheet of the mixer: the texts in the README are sheets, and what cannot be played is refused with its place.
use chilpa_chiltuipa_dj::{Change, Enter, Error, Kind, Leave, MixSheet, Point, Repeat, Song, PAUSE_MOST, SHEET_VERSION};

fn at(at: f64, value: f64) -> Point { Point { at, value } }

fn song(file: &str) -> Song { Song { duration: Some(100.0), ..Song::new(file) } }

/// A blend of 8 s from 80 s of the old song to 10 s of the new one.
fn blend() -> Change {
    Change {
        kind: Kind::LongBlend,
        reason: "The notes fit.".into(),
        leave: Leave { begin: 80.0, end: 88.0, gain: vec![at(8.0, 0.0)], music: vec![], speed: vec![] },
        enter: Enter { after: 0.0, from: 10.0, gain: vec![at(0.0, 0.0), at(8.0, 1.0)], music: vec![], speed: vec![] },
        bass: Some(4.0),
        repeats: vec![],
    }
}

/// Cut at 80 s, the last half second again four times, the next song after 2 s.
fn echo() -> Change {
    Change {
        kind: Kind::EchoAndDrop,
        reason: "A line ends.".into(),
        leave: Leave { begin: 80.0, end: 80.0, gain: vec![], music: vec![], speed: vec![] },
        enter: Enter { after: 2.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
        bass: None,
        repeats: vec![Repeat { from: 79.5, to: 80.0, at: 0.0, every: 0.5, times: 4, fade: 0.62, without_bass: true }],
    }
}

fn sheet() -> MixSheet { MixSheet::new(vec![song("a.flac"), song("b.flac"), song("c.flac")], vec![blend(), echo()]) }

/// The message about the sheet after one thing in it was changed.
fn refused(change: impl FnOnce(&mut MixSheet)) -> String {
    let mut sheet = sheet();
    change(&mut sheet);
    let message = sheet.check().unwrap_err().to_string();
    assert_eq!(sheet.to_json().unwrap_err().to_string(), message, "what is refused is not written either");
    message
}

#[test]
fn the_texts_in_the_readme_are_read() {
    // Git on Windows may check the file out with CR LF.
    let readme = include_str!("../README.md").replace("\r\n", "\n");
    let texts: Vec<&str> = readme.split("```json\n").skip(2).map(|t| t.split("```").next().unwrap()).collect();
    assert_eq!(texts.len(), 2);
    let sheets: Vec<MixSheet> = texts.iter().map(|t| MixSheet::from_json(t).unwrap()).collect();
    assert_eq!(sheets[0].changes[0].kind, Kind::EchoAndDrop);
    assert_eq!((sheets[0].songs[0].gain, sheets[0].songs[1].gain), (0.8, 1.0));
    assert_eq!(sheets[1].changes[0].bass, Some(8.0));
    for sheet in sheets { assert_eq!(MixSheet::from_json(&sheet.to_json().unwrap()), Ok(sheet)); }
}

#[test]
fn a_sheet_comes_back_as_it_was_written() {
    let text = sheet().to_json().unwrap();
    assert_eq!(MixSheet::from_json(&text), Ok(sheet()));
    assert_eq!(MixSheet::from_json(&text).unwrap().to_json().unwrap(), text);
    // One song needs no change.
    let one = MixSheet::new(vec![Song::new("a.flac")], vec![]);
    assert_eq!(MixSheet::from_json(r#"{ "version": 1, "songs": [{ "file": "a.flac" }] }"#), Ok(one));
}

#[test]
fn unknown_versions_fields_and_kinds_are_refused() {
    let text = sheet().to_json().unwrap();
    let later = text.replacen("\"version\": 1", "\"version\": 2, \"colour\": 1", 1);
    assert_eq!(MixSheet::from_json(&later), Err(Error::Version { found: 2, known: SHEET_VERSION }));
    assert_eq!(MixSheet::from_json(r#"{ "songs": [] }"#), Err(Error::NoVersion));
    for (known, unknown) in [("\"reason\"", "\"raeson\""), ("\"every\"", "\"evry\""), ("\"long_blend\"", "\"backspin\"")] {
        let message = MixSheet::from_json(&text.replacen(known, unknown, 1)).unwrap_err().to_string();
        assert!(message.contains(unknown.trim_matches('"')) && message.contains("line "), "{message}");
    }
}

#[test]
fn songs_and_changes_have_to_match() {
    assert_eq!(MixSheet::new(vec![], vec![]).check(), Err(Error::NoSongs));
    assert_eq!(refused(|s| s.changes.truncate(1)), "3 songs need 2 changes between them, the sheet has 1");
    assert_eq!(refused(|s| s.songs.truncate(2)), "2 songs need 1 changes between them, the sheet has 2");
}

#[test]
fn times_out_of_order_are_refused() {
    assert!(refused(|s| s.changes[0].leave.end = 79.0).starts_with("changes[0].leave.end: 79 s is out of order"));
    assert!(refused(|s| s.changes[0].enter.gain[1].at = 0.0).starts_with("changes[0].enter.gain[1].at: 0 s is out of order"));
    assert!(refused(|s| s.changes[1].repeats[0].to = 79.5).starts_with("changes[1].repeats[0].to: 79.5 s is out of order"));
    // A gain of the new song before it is there.
    assert!(refused(|s| s.changes[1].enter.gain = vec![at(1.0, 1.0)]).starts_with("changes[1].enter.gain[0].at: 1 s is out of order"));
    // The bass of a song that is not there yet.
    assert!(refused(|s| s.changes[1].bass = Some(1.0)).starts_with("changes[1].bass: 1 s is out of order"));
}

#[test]
fn a_change_does_not_begin_before_the_last_one_is_over() {
    // The first change is over after 8 s, at 18 s of the second song.
    let moved = |to: f64| {
        let mut sheet = sheet();
        sheet.changes[1].leave = Leave { begin: to, end: to, gain: vec![], music: vec![], speed: vec![] };
        sheet.check()
    };
    assert_eq!(moved(18.0), Ok(()));
    let error = moved(17.0).unwrap_err().to_string();
    assert!(error.starts_with("changes[1].leave.begin: 17 s is out of order"), "{error}");
}

#[test]
fn times_behind_the_end_are_refused() {
    assert_eq!(refused(|s| s.changes[0].leave.end = 101.0), "changes[0].leave.end: 101 s is behind the end at 100 s");
    assert!(refused(|s| s.changes[0].enter.from = 101.0).starts_with("changes[0].enter.from: 101 s is behind the end"));
    assert!(refused(|s| s.changes[1].repeats[0].to = 101.0).starts_with("changes[1].repeats[0].to: 101 s is behind the end"));
    // The old song is gone after 8 s; the bass has nobody to come from, and no gain moves.
    assert!(refused(|s| s.changes[0].bass = Some(9.0)).starts_with("changes[0].bass: 9 s is behind the end at 8 s"));
    assert!(refused(|s| s.changes[0].leave.gain[0].at = 9.0).starts_with("changes[0].leave.gain[0].at: 9 s is behind the end at 8 s"));
    // The new song ends within the change.
    assert!(refused(|s| s.changes[0].enter.from = 95.0).starts_with("changes[0].enter, when the change is over: 103 s is behind"));
    // Without a duration there is no end to check.
    let mut open = sheet();
    for song in &mut open.songs { song.duration = None; }
    open.changes[0].leave = Leave { begin: 5000.0, end: 5008.0, ..open.changes[0].leave.clone() };
    assert_eq!(open.check(), Ok(()));
}

#[test]
fn a_faster_song_is_gone_sooner() {
    // 8 s of the song at 1.25 last 6.4 s.
    let fast = |last: f64| {
        let mut sheet = sheet();
        sheet.changes[0].leave.speed = vec![at(0.0, 1.0), at(0.001, 1.25)];
        sheet.changes[0].leave.gain = vec![at(last, 0.0)];
        sheet.check()
    };
    assert_eq!(fast(6.4), Ok(()));
    assert!(matches!(fast(6.5), Err(Error::BehindEnd { .. })));
}

#[test]
fn a_gap_is_refused() {
    let gap = refused(|s| s.changes[1].repeats.clear());
    assert_eq!(gap, "changes[1].enter.after: nothing is heard from 0 s to 2 s, before the next song");
    let late = refused(|s| s.changes[0].enter = Enter { after: 9.0, from: 0.0, gain: vec![], music: vec![], speed: vec![] });
    assert_eq!(late, "changes[0].enter.after: nothing is heard from 8 s to 9 s, before the next song");
}

/// The sheet with these repeats in its second change, where the old song is cut at 0, and the next song after `after`.
fn repeated(repeats: Vec<Repeat>, after: f64) -> Result<(), Error> {
    let mut sheet = sheet();
    sheet.changes[1].repeats = repeats;
    sheet.changes[1].enter.after = after;
    sheet.check()
}

fn gap(from: f64, to: f64) -> Result<(), Error> { Err(Error::Gap { place: "changes[1].enter.after".into(), from, to }) }

#[test]
fn a_gap_before_or_within_the_repeats_is_refused() {
    let half = Repeat { from: 79.5, to: 80.0, at: 0.0, every: 0.5, times: 4, fade: 0.62, without_bass: false };
    // The first time is late.
    assert_eq!(repeated(vec![Repeat { at: 5.0, ..half }], 6.0), gap(0.0, 5.0));
    // Nothing between the two times.
    assert_eq!(repeated(vec![Repeat { every: 10.0, times: 2, ..half }], 10.5), gap(0.5, 10.0));
    // What starts after the new song does not count, and a pause after it is none.
    assert_eq!(repeated(vec![Repeat { at: 5.0, ..half }], 2.0), gap(0.0, 2.0));
    assert_eq!(repeated(vec![Repeat { every: 10.0, times: 2, ..half }], 0.5), Ok(()));
}

#[test]
fn repeats_fill_the_time_together_in_any_order() {
    let half = Repeat { from: 79.5, to: 80.0, at: 0.0, every: 0.5, times: 2, fade: 0.62, without_bass: false };
    let next = Repeat { at: 1.0, ..half };
    assert_eq!(repeated(vec![next, half], 2.0), Ok(()));
    assert_eq!(repeated(vec![half, next], 2.0), Ok(()));
    assert_eq!(repeated(vec![Repeat { at: 1.25, ..half }, half], 2.0), gap(1.0, 1.25));
    // One fills the pauses of the other.
    let apart = Repeat { every: 1.0, ..half };
    assert_eq!(repeated(vec![Repeat { at: 0.5, ..apart }, apart], 2.0), Ok(()));
}

#[test]
fn only_a_short_pause_between_the_times_of_a_repeat_is_taken() {
    let half = Repeat { from: 79.5, to: 80.0, at: 0.0, every: 0.5 + PAUSE_MOST, times: 2, fade: 0.62, without_bass: false };
    assert_eq!(repeated(vec![half], 1.1), Ok(()));
    assert!(matches!(repeated(vec![Repeat { every: 0.75, ..half }], 1.25), Err(Error::Gap { .. })));
    // Not before the first time, and not after the last one.
    assert_eq!(repeated(vec![Repeat { at: 0.0625, every: 0.5, ..half }], 1.0), gap(0.0, 0.0625));
    assert_eq!(repeated(vec![Repeat { every: 0.5, ..half }], 1.0625), gap(1.0, 1.0625));
}

#[test]
fn a_voice_can_be_without_its_music() {
    // The old voice finishes its line over the next song, whose own voice comes in before its beat.
    let mut voices = sheet();
    voices.changes[0].leave.music = vec![at(0.0, 1.0), at(1.2, 0.0)];
    voices.changes[0].enter.music = vec![at(0.0, 0.0), at(8.0, 0.5)];
    voices.changes[1].leave.music = vec![at(0.0, 0.5)];
    assert_eq!(MixSheet::from_json(&voices.to_json().unwrap()), Ok(voices.clone()));
    // The second song kept what the first change gave it.
    voices.changes[1].leave.music = vec![at(0.0, 1.0)];
    assert_eq!(voices.check().unwrap_err().to_string(), "changes[1].leave.music[0]: jumps from 0.5 to 1 where the change begins");
    assert!(refused(|s| s.changes[0].leave.music = vec![at(1.0, 1.1)]).starts_with("changes[0].leave.music[0].value: 1.1 is not between 0 and 1"));
    assert!(refused(|s| s.changes[0].leave.music = vec![at(9.0, 0.0)]).starts_with("changes[0].leave.music[0].at: 9 s is behind the end at 8 s"));
    assert!(refused(|s| s.changes[1].enter.music = vec![at(1.0, 0.0)]).starts_with("changes[1].enter.music[0].at: 1 s is out of order"));
    // The change is over when the music has come to rest.
    let early = refused(|s| {
        s.changes[0].enter.music = vec![at(9.0, 1.0)];
        s.changes[1].leave = Leave { begin: 18.0, end: 18.0, gain: vec![], music: vec![], speed: vec![] };
    });
    assert!(early.starts_with("changes[1].leave.begin: 18 s is out of order"), "{early}");
}

#[test]
fn nothing_jumps_where_a_change_begins() {
    assert_eq!(refused(|s| s.changes[0].leave.gain.insert(0, at(0.0, 0.5))), "changes[0].leave.gain[0]: jumps from 1 to 0.5 where the change begins");
    // The second song kept what the first change gave it.
    let mut kept = sheet();
    kept.changes[0].enter.gain = vec![at(0.0, 0.0), at(8.0, 0.7)];
    kept.changes[0].enter.speed = vec![at(0.0, 1.05), at(8.0, 0.98)];
    kept.changes[1].leave.gain = vec![at(0.0, 0.7)];
    kept.changes[1].leave.speed = vec![at(0.0, 0.98)];
    assert_eq!(kept.check(), Ok(()));
    kept.changes[1].leave.speed = vec![at(0.0, 1.0)];
    assert!(matches!(kept.check(), Err(Error::Jump { .. })));
}

#[test]
fn numbers_out_of_range_are_refused() {
    assert_eq!(refused(|s| s.songs[1].gain = 5.0), "songs[1].gain: 5 is not between 0 and 4");
    assert!(refused(|s| s.songs[0].duration = Some(f64::NAN)).starts_with("songs[0].duration: NaN is not between"));
    assert!(refused(|s| s.changes[0].leave.begin = -1.0).starts_with("changes[0].leave.begin: -1 is not between"));
    assert!(refused(|s| s.changes[0].enter.gain[1].value = f64::INFINITY).starts_with("changes[0].enter.gain[1].value: inf is"));
    assert!(refused(|s| s.changes[0].enter.speed = vec![at(1.0, 0.0)]).starts_with("changes[0].enter.speed[0].value: 0 is not"));
    assert!(refused(|s| s.changes[1].repeats[0].times = 0).starts_with("changes[1].repeats[0].times: 0 is not between"));
    assert!(refused(|s| s.changes[1].repeats[0].times = 65).starts_with("changes[1].repeats[0].times: 65 is not between"));
    assert!(refused(|s| s.changes[1].repeats[0].fade = 1.1).starts_with("changes[1].repeats[0].fade: 1.1 is not between"));
}
