//! What the crate finds in music whose beats are known because the test made it.
mod common;

use chilpa_chiltuipa_beats::{look, Beat, Error, Found, CERTAIN_MOST};
use common::{Noise, Song, Tape, LOOP, RATE};

fn hear(song: &Song) -> (Found, Vec<(f64, u8)>) {
    let (samples, truth) = song.play();
    (look(&samples, song.rate, 0.0).unwrap(), truth)
}

/// The true beat nearest to a time, and how far away it is in seconds.
fn nearest(truth: &[(f64, u8)], time: f64) -> (u8, f64) {
    let (at, place) = truth.iter().min_by(|a, b| (a.0 - time).abs().total_cmp(&(b.0 - time).abs())).unwrap();
    (*place, (at - time).abs())
}

/// Every true beat is found within 15 ms. One more may stand behind the last or before the first.
fn assert_all_found(what: &str, found: &Found, truth: &[(f64, u8)]) {
    for (at, _) in truth {
        assert!(found.beats.iter().any(|b| (b.time - at).abs() <= 0.015), "{what}: no beat within 15 ms of {at:.3}");
    }
    let wrong = found.beats.iter().filter(|b| nearest(truth, b.time).1 > 0.015).count();
    assert!(wrong <= 1, "{what}: {wrong} beats where there is none");
}

fn middle(values: impl Iterator<Item = f64>) -> f64 {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

fn certainty(found: &Found) -> f64 { middle(found.beats.iter().map(|b| b.certainty)) }

fn place_certainty(found: &Found) -> f64 { middle(found.beats.iter().map(|b| b.place_certainty)) }

fn wrong_place<'a>(found: &'a Found, truth: &'a [(f64, u8)]) -> impl Iterator<Item = &'a Beat> {
    found.beats.iter().filter(move |b| {
        let (place, away) = nearest(truth, b.time);
        away <= 0.04 && place != b.place
    })
}

#[test]
fn a_steady_beat_is_found_on_the_hit_with_its_place_in_the_bar() {
    for (tempo, rate, hats) in [(85.0, RATE, false), (100.0, 44_100, true), (118.0, 48_000, true), (128.0, RATE, true)] {
        let song = Song { rate, hats, ..Song::at(tempo) };
        let (found, truth) = hear(&song);
        let what = format!("{tempo} beats a minute at {rate} Hz");
        assert_all_found(&what, &found, &truth);
        assert!(certainty(&found) > 0.6, "{what}: certainty {}", certainty(&found));
        assert!(place_certainty(&found) > 0.5, "{what}: certainty of the place {}", place_certainty(&found));
        assert_eq!(wrong_place(&found, &truth).count(), 0, "{what}");
        assert!(found.beats.iter().all(|b| b.certainty <= CERTAIN_MOST));
    }
}

#[test]
fn a_song_that_begins_on_its_very_first_sample_keeps_that_beat() {
    let (found, truth) = hear(&Song { start: 0.0, ..Song::default() });
    assert_all_found("a hit at 0", &found, &truth);
}

#[test]
fn a_waltz_has_three_beats_in_a_bar() {
    let (found, truth) = hear(&Song { bar: 3, kicks: vec![0], ..Song::at(110.0) });
    assert_all_found("waltz", &found, &truth);
    assert_eq!(wrong_place(&found, &truth).count(), 0);
    assert!(found.beats.iter().all(|b| b.place <= 3));
}

#[test]
fn an_upbeat_is_not_taken_for_the_first_beat() {
    let (found, truth) = hear(&Song { upbeat: 3, ..Song::at(110.0) });
    assert_all_found("upbeat", &found, &truth);
    assert_eq!(wrong_place(&found, &truth).count(), 0);
}

#[test]
fn a_drummer_who_speeds_up_or_slows_down_is_followed() {
    for tempo in [(95.0, 113.0), (120.0, 106.0)] {
        let (found, truth) = hear(&Song { tempo, ..Song::default() });
        assert_all_found(&format!("{tempo:?}"), &found, &truth);
        assert!(certainty(&found) > 0.5, "{tempo:?}: {}", certainty(&found));
    }
}

#[test]
fn a_drummer_who_is_not_exact_is_followed_to_the_hit_and_a_loose_one_is_doubted() {
    let (found, truth) = hear(&Song { wobble: 0.015, ..Song::at(105.0) });
    assert_all_found("15 ms early or late", &found, &truth);
    let (loose, _) = hear(&Song { wobble: 0.04, ..Song::at(105.0) });
    assert!(certainty(&loose) < certainty(&found) - 0.15, "{} and {}", certainty(&loose), certainty(&found));
}

#[test]
fn a_tempo_that_may_be_the_half_or_the_double_is_doubted() {
    for tempo in [60.0, 70.0, 160.0, 200.0] {
        let (found, _) = hear(&Song::at(tempo));
        let most = found.beats.iter().map(|b| b.certainty).fold(0.0, f64::max);
        assert!(most < 0.6, "{tempo} beats a minute: certainty {most}");
    }
}

#[test]
fn where_nothing_repeats_there_is_no_beat() {
    let seconds = 32.0;
    let mut pieces: Vec<(String, Vec<f32>)> = vec![
        ("nothing".into(), Vec::new()),
        ("one sample".into(), vec![0.5]),
        ("silence".into(), vec![0.0; RATE as usize * 20]),
        ("no numbers".into(), vec![f32::NAN; RATE as usize * 20]),
        ("noise".into(), Tape::new(seconds, RATE, 0.3, 3).finish()),
    ];
    for seed in [4, 9, 19] {
        let mut noise = Noise::new(seed);
        let (mut speech, mut knocks, mut chords) =
            (Tape::new(seconds, RATE, 0.002, seed), Tape::new(seconds, RATE, 0.002, seed), Tape::new(seconds, RATE, 0.001, seed));
        let mut at = 0.3;
        while at < seconds {
            let long = noise.between(0.08, 0.3);
            speech.syllable(at, long, noise.between(100.0, 180.0), noise.between(0.08, 0.2));
            let breath = noise.between(0.0, 1.0) < 0.2;
            at += long + if breath { noise.between(0.3, 1.0) } else { noise.between(0.02, 0.12) };
        }
        at = 0.3;
        while at < seconds {
            knocks.snare(at);
            at += noise.between(0.15, 1.1);
        }
        at = 0.0;
        while at < seconds {
            let long = noise.between(1.5, 4.0);
            chords.chord(at, long, LOOP[noise.between(0.0, 3.99) as usize], 0.1);
            at += long;
        }
        for (what, tape) in [("speech", speech), ("knocks", knocks), ("held chords", chords)] {
            pieces.push((format!("{what} {seed}"), tape.finish()));
        }
    }
    for (what, samples) in pieces {
        let found = look(&samples, RATE, 0.0).unwrap();
        assert!(found.beats.is_empty(), "{what}: {} beats, the first is {:?}", found.beats.len(), found.beats[0]);
        assert!(found.phrases.is_empty(), "{what}");
    }
}

#[test]
fn beats_are_only_claimed_where_the_drums_play() {
    let (found, truth) = hear(&Song { drums: (0.0, 18.0), ..Song::default() });
    let with_drums: Vec<_> = truth.iter().filter(|b| b.0 < 15.0).collect();
    for (at, _) in with_drums {
        assert!(found.beats.iter().any(|b| (b.time - at).abs() <= 0.015), "no beat at {at:.3}");
    }
    // The beat is known to go on for a moment, with less and less certainty.
    for beat in found.beats.iter().filter(|b| b.time > 19.4) {
        assert!(beat.certainty < 0.5 && beat.time < 21.0, "after the drums have ended: {beat:?}");
    }
}

#[test]
fn two_signs_that_disagree_are_not_believed() {
    // The kick is on the second and fourth beat, the chord changes on the first.
    let (found, _) = hear(&Song { kicks: vec![1, 3], ..Song::default() });
    assert!(found.beats.len() > 40);
    let most = found.beats.iter().map(|b| b.place_certainty).fold(0.0, f64::max);
    assert!(most < 0.2, "certainty of the place {most}");
    // A bass drum without a change of chord cannot tell the first beat from the third.
    let (drums, _) = hear(&Song { chords: false, ..Song::default() });
    assert!(drums.beats.len() > 40);
    assert!(place_certainty(&drums) < 0.3, "{}", place_certainty(&drums));
}

#[test]
fn phrases_begin_where_the_song_changes() {
    for (part, tempo, seconds) in [(8, 125.0, 60.0), (4, 110.0, 45.0)] {
        let (found, truth) = hear(&Song { part, seconds, ..Song::at(tempo) });
        let what = format!("parts of {part} bars");
        assert!(found.phrases.len() >= 3, "{what}: {:?}", found.phrases);
        for phrase in &found.phrases {
            assert_eq!(usize::from(phrase.bars), part, "{what}");
            let beat = truth.iter().position(|b| (b.0 - phrase.time).abs() <= 0.015);
            assert_eq!(beat.map(|b| b % (part * 4)), Some(0), "{what}: {phrase:?}");
        }
    }
}

#[test]
fn a_loop_without_a_new_part_has_no_phrase() {
    let (found, _) = hear(&Song { seconds: 45.0, ..Song::at(110.0) });
    assert!(found.beats.len() > 60);
    assert!(found.phrases.is_empty(), "{:?}", found.phrases);
}

#[test]
fn the_notes_of_a_bar_are_those_of_its_chord() {
    let (found, truth) = hear(&Song { drums: (0.0, 0.0), hiss: 0.0, seconds: 20.0, ..Song::default() });
    assert!(found.notes.windows(2).all(|w| w[0].to == w[1].from));
    assert!(found.notes[0].from == 0.0 && (found.notes[found.notes.len() - 1].to - 20.0).abs() < 1e-3);
    // No drums, no beat: pieces of 2 s. One that lies inside a bar has only the notes of its chord.
    assert!(found.beats.is_empty());
    let mut looked_at = 0;
    for notes in &found.notes {
        let bar = truth.iter().filter(|b| b.1 == 1 && b.0 <= notes.from).count();
        let next = truth.iter().find(|b| b.1 == 1 && b.0 > notes.from).map_or(20.0, |b| b.0);
        if bar == 0 || next < notes.to { continue; }
        looked_at += 1;
        let mut order: Vec<usize> = (0..12).collect();
        order.sort_by(|a, b| notes.strength[*b].total_cmp(&notes.strength[*a]));
        let mut strongest: Vec<i32> = order[..3].iter().map(|n| *n as i32).collect();
        let mut chord = LOOP[(bar - 1) % 4].to_vec();
        strongest.sort_unstable();
        chord.sort_unstable();
        assert_eq!(strongest, chord, "from {} to {}", notes.from, notes.to);
        assert_eq!(notes.strength[order[0]], 1.0);
    }
    assert!(looked_at > 0);
}

#[test]
fn the_same_song_gives_the_same_answer_at_any_loudness_and_place() {
    let (samples, _) = Song::default().play();
    let found = look(&samples, RATE, 0.0).unwrap();
    assert_eq!(look(&samples, RATE, 0.0).unwrap(), found);
    let quiet: Vec<f32> = samples.iter().map(|s| s / 64.0).collect();
    let quiet = look(&quiet, RATE, 0.0).unwrap();
    assert_eq!(quiet.beats.len(), found.beats.len());
    assert!(quiet.beats.iter().zip(&found.beats).all(|(a, b)| a.time == b.time && a.place == b.place));
    // Cut out of the middle of a song: the times are those of the file, and the cut is no hit.
    let cut = RATE as usize * 5;
    let later = look(&samples[cut..], RATE, 5.0).unwrap();
    for beat in &later.beats {
        let away = found.beats.iter().map(|b| (b.time - beat.time).abs()).fold(f64::MAX, f64::min);
        assert!(away <= 0.002, "{beat:?} is {away} s from a beat of the whole song");
    }
    assert!(later.beats.len() + 10 >= found.beats.len());
}

#[test]
fn what_cannot_be_read_is_refused() {
    assert_eq!(look(&[0.0], 7_999, 0.0), Err(Error::Rate(7_999)));
    assert_eq!(look(&[0.0], RATE, -1.0), Err(Error::Begin(-1.0)));
    assert!(look(&[0.0], RATE, f64::INFINITY).is_err());
    assert_eq!(Error::Rate(1).to_string(), "a sample rate of 1 Hz is not between 8000 and 768000 Hz");
}
