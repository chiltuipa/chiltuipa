//! A song at another speed.
mod common;
use chilpa_chiltuipa_tempo::{meet, Error, Point, Speeds, Stretch};
use common::*;

fn steady(speed: f64) -> Speeds { Speeds::steady(speed).unwrap() }

#[test]
fn at_its_own_speed_every_sample_stays() {
    let song = add(&chord(3.0), &drums(3.0, &[0.2, 0.7, 1.2, 1.9]));
    assert_eq!(play(&song, steady(1.0)), song);
    assert_eq!(play(&song, Speeds::new(&[]).unwrap()), song);
}

#[test]
fn the_size_of_the_blocks_changes_nothing() {
    let one = add(&chord(4.0), &drums(4.0, &[0.2, 0.7, 1.2, 1.9, 2.4, 3.1]));
    let two: Vec<f32> = one.iter().zip(chord(4.0)).flat_map(|(a, b)| [*a, b]).collect();
    let speeds = Speeds::new(&[Point { at: 0.5, value: 1.0 }, Point { at: 2.0, value: 1.07 }]).unwrap();
    let whole = play_in(&two, 2, speeds.clone(), two.len(), 1 << 20);
    for (give, take) in [(1000, 1), (77, 4096), (30_000, 333)] {
        assert!(play_in(&two, 2, speeds.clone(), give, take) == whole, "blocks of {give} and {take}");
    }
}

#[test]
fn six_channels_stay_together() {
    let one = add(&chord(4.0), &drums(4.0, &[0.2, 0.7, 1.2, 1.9, 2.4, 3.1]));
    // The same in each channel, half as loud in every second one.
    let six: Vec<f32> = one.iter().flat_map(|s| [*s, s / 2.0, *s, s / 2.0, *s, s / 2.0]).collect();
    let heard = play_in(&six, 6, steady(1.05), 4096, 1024);
    assert!(heard.as_chunks::<6>().0.iter().all(|f| f[1] == f[0] / 2.0 && f[2] == f[0] && f[5] == f[1]));
    let struck = hits(&heard.iter().copied().step_by(6).collect::<Vec<f32>>());
    assert_eq!(struck.len(), 6, "{struck:?}");
    assert_eq!(Stretch::new(RATE, 9, steady(1.0)).err(), Some(Error::Channels(9)));
}

#[test]
fn a_chord_keeps_its_notes_and_its_level() {
    let song = chord(8.0);
    for speed in [0.94, 0.97, 1.03, 1.06] {
        let heard = play(&song, steady(speed));
        let length = heard.len() as f64 / song.len() as f64 * speed;
        assert!((length - 1.0).abs() < 0.005, "{speed}: {length}");
        let (a, b) = (&song[44_100..5 * 44_100], &heard[44_100..5 * 44_100]);
        assert!(decibels(loudness(b), loudness(a)).abs() < 0.5, "{speed}: {} dB", decibels(loudness(b), loudness(a)));
        for hz in [55.0, 220.0, 277.18, 329.63] {
            let part = decibels(tone(b, hz), tone(a, hz));
            println!("{hz} Hz at {speed}: {part:.2} dB");
            assert!(part.abs() < 2.5, "{hz} Hz at {speed}: {part:.2} dB");
            // Not where the notes would be if the record were only turned faster.
            assert!(decibels(tone(b, hz * speed), tone(a, hz)) < -20.0, "{hz} Hz at {speed}");
        }
    }
}

/// Every hit is heard once, and at most so many milliseconds beside its place.
fn check_hits(song: &[f32], struck: &[f64], speeds: &Speeds, most: f64, name: &str) {
    let heard = hits(&play(song, speeds.clone()));
    assert_eq!(heard.len(), struck.len(), "{name}: {heard:?}");
    for (h, s) in heard.iter().zip(struck) {
        let beside = (h - speeds.heard_at(*s)) * 1000.0;
        assert!(beside.abs() <= most, "{name}: the hit at {s:.3} s is {beside:.1} ms beside its place");
    }
}

#[test]
fn every_hit_is_heard_once_and_at_its_place() {
    let struck: Vec<f64> = (0..48).map(|i| 0.3 + f64::from(i) * 0.25).collect();
    let alone = drums(12.6, &struck);
    let full = add(&alone, &chord(12.6));
    for speed in [0.9, 0.94, 0.97, 1.03, 1.06, 1.1] {
        // At 10 % a song runs 25 ms away between two of these hits.
        let most = if (speed - 1.0f64).abs() < 0.07 { 10.0 } else { 15.0 };
        check_hits(&alone, &struck, &steady(speed), most, &format!("drums at {speed}"));
        check_hits(&full, &struck, &steady(speed), most, &format!("drums and a chord at {speed}"));
    }
}

#[test]
fn two_drummers_who_move_stay_within_15_ms() {
    // One at about 100 beats a minute and one at about 96, each in and out of time by up to 15 ms and 2 %.
    let drummer = |beat: f64, sway: f64, by: f64| -> Vec<f64> {
        let mut at = 0.3;
        (0..33).map(|i| { let now = at; at += beat * (1.0 + 0.02 * (f64::from(i) * sway).sin()); now + by * (f64::from(i) * 2.4).sin() }).collect()
    };
    let (old, new) = (drummer(0.6, 0.5, 0.008), drummer(0.625, 0.31, 0.015));
    let speeds = Speeds::beats(&old, &new).unwrap();
    // The song goes in from its first beat on.
    let song = add(&drums(21.0, &new), &chord(21.0));
    let begin = (new[0] * f64::from(RATE)) as usize - 441;
    let heard = hits(&play(&song[begin..], speeds));
    assert_eq!(heard.len(), old.len());
    for (h, o) in heard.iter().zip(&old) {
        let beside = (h - 0.01 - (o - old[0])) * 1000.0;
        assert!(beside.abs() < 15.0, "{beside:.1} ms beside the beat at {o:.2} s");
    }
}

#[test]
fn a_song_meets_another_although_beats_are_missing_and_wrong() {
    let beats = |length: f64, loose: f64| -> Vec<f64> { (0..33).map(|i| 0.5 + f64::from(i) * length + loose * (f64::from(i) * 2.4).sin()).collect() };
    let (old, new) = (beats(0.6, 0.0), beats(0.62, 0.004));
    let song = add(&drums(20.8, &new), &chord(20.8));
    // What a beat finder says about the two: a gap in the one, and in the other a beat that is 50 ms late.
    let (mut heard, mut found) = (old.clone(), new.clone());
    heard.drain(10..12);
    found[20] += 0.05;
    let meeting = meet(&heard, &found).unwrap();
    assert_eq!(meeting.wrong, 1);
    let early = 0.01;
    let played = hits(&play(&song[((meeting.from - early) * f64::from(RATE)) as usize..], meeting.speeds));
    assert_eq!(played.len(), old.len());
    for (p, o) in played.iter().zip(&old) {
        let beside = (p - early - (o - old[0])) * 1000.0;
        assert!(beside.abs() < 15.0, "{beside:.1} ms beside the beat at {o:.2} s");
    }
}

#[test]
fn a_damaged_sample_is_silence_and_nothing_else_changes() {
    let mut song = add(&drums(4.0, &[0.2, 0.7, 1.2, 1.9, 2.4, 3.1]), &chord(4.0));
    song[40_000] = 0.0;
    let whole = play(&song, steady(1.06));
    for odd in [f32::NAN, 1e19, f32::MIN] {
        song[40_000] = odd;
        assert!(play(&song, steady(1.06)) == whole, "{odd}");
    }
}

#[test]
fn climbing_to_the_next_tempo_and_back_to_its_own() {
    let struck: Vec<f64> = (0..40).map(|i| 0.3 + f64::from(i) * 0.5).collect();
    let song = add(&drums(20.4, &struck), &chord(20.4));
    // Four beats up, four beats there, four beats back.
    let speeds = steady(1.0).and_then(2.0, 2.0, 1.06).unwrap().and_then(2.0, 2.0, 1.0).unwrap();
    check_hits(&song, &struck, &speeds, 10.0, "up and back");
    // At its own speed again the song is played as recorded.
    let heard = play(&song, speeds);
    let (tail, end) = (&heard[heard.len() - 5 * 44_100..], &song[song.len() - 5 * 44_100..]);
    assert!(tail == end, "the last seconds are not those of the record");
}
