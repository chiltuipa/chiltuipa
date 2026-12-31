//! What a listener would hear: nothing but the song when it is alone, and an even level through a fade.
mod common;

use common::*;
use chilpa_chiltuipa_mixer::{Deck, Error, Format, Frames, Mixer, BASS_HZ};

const SECOND: usize = RATE as usize;

/// Where song B begins, when the fade begins at `start`: its frame n sounds at start + n.
fn later(start: usize, song: &[f64]) -> Vec<f64> {
    let mut x = vec![0.0; start];
    x.extend_from_slice(song);
    x
}

#[test]
fn a_song_alone_passes_bit_for_bit() {
    let mut song: Vec<f32> = white(1, 40_000).iter().map(|x| *x as f32).collect();
    // Also what no calculation would keep: a signed zero, the smallest number, above full scale, not a number.
    song[..6].copy_from_slice(&[-0.0, f32::from_bits(1), 1.7, f32::from_bits(0x7fa0_1234), f32::INFINITY, -1.0]);
    let bits = |x: &[f32]| x.iter().map(|s| s.to_bits()).collect::<Vec<_>>();
    let out = run(&mut Mixer::new(STEREO).unwrap(), &song, &[], 20_000, &[333, 1, 4096]);
    assert_eq!(bits(&out), bits(&song));

    let song = white(2, 40_000);
    let bits = |x: &[f64]| x.iter().map(|s| s.to_bits()).collect::<Vec<_>>();
    let out = run(&mut Mixer::new(STEREO).unwrap(), &song, &[], 20_000, &[512]);
    assert_eq!(bits(&out), bits(&song));
}

#[test]
fn each_song_is_itself_again_before_and_behind_the_fade() {
    // Loud songs, so that the guard against clipping has worked and must have let go.
    let (a, b) = (white(1, 4 * SECOND), white(2, 6 * SECOND));
    for length in [SECOND, 3 * SECOND + 7] {
        let start = SECOND / 3;
        let out = fade(&a, &b, start, length, 5 * SECOND);
        // The first frame of the fade is still the old song, the first one behind it the new song.
        assert_eq!(out[..=start], a[..=start]);
        assert_eq!(out[start + length..], b[length..5 * SECOND - start]);
    }
}

#[test]
fn the_levels_of_unrelated_songs_add_up_through_a_fade() {
    let (start, frames) = (SECOND, 10 * SECOND);
    for (name, noise) in [("white", white as fn(u64, usize) -> Vec<f64>), ("pink", pink)] {
        for length in [2 * SECOND, 8 * SECOND] {
            // Quiet, so that the guard stays out of it.
            let quiet = |seed| noise(seed, frames).iter().map(|x| x * 0.2).collect::<Vec<_>>();
            let (a, b) = (quiet(3), quiet(4));
            let silence = vec![0.0; frames];
            // Each song's own part, against the song: the powers of unrelated songs add.
            let (from_a, from_b) = (fade(&a, &silence, start, length, frames), fade(&silence, &b, start, length, frames));
            let b = later(start, &b);
            let window = SECOND / 5;
            for at in (0..start + length - window).step_by(window / 4) {
                let part = |out: &[f64], song: &[f64]| if at < start && song[at] == 0.0 { 0.0 } else { power(&out[at..at + window]) / power(&song[at..at + window]) };
                let db = 10.0 * (part(&from_a, &a) + part(&from_b, &b)).log10();
                assert!(db.abs() < 0.5, "{name}, {length} frames, at {at}: {db} dB");
            }
        }
    }
}

#[test]
fn a_tone_near_the_corner_keeps_its_level_while_the_crossover_comes_and_goes() {
    let length = 8 * SECOND;
    let silence = vec![0.0; 9 * SECOND];
    for hz in [40.0, 100.0, BASS_HZ, 400.0] {
        let tone = sine(hz, 0.5, 9 * SECOND);
        let window = SECOND / 10;
        // The old song in the first second, where its crossover comes in, and the new one in the last.
        let (old, new) = (fade(&tone, &silence, 0, length, length), fade(&silence, &tone, 0, length, length));
        for at in (0..SECOND - window).step_by(window / 2) {
            for (name, out, from) in [("old", &old, at), ("new", &new, length - SECOND + at)] {
                let db = 10.0 * (power(&out[from..from + window]) / 0.125).log10();
                assert!(db.abs() < 0.5, "{name} song, {hz} Hz, at {from}: {db} dB");
            }
        }
    }
}

#[test]
fn the_bass_changes_over_once() {
    let (length, silence, bass) = (8 * SECOND, vec![0.0; 9 * SECOND], sine(50.0, 0.5, 9 * SECOND));
    let (old, new) = (fade(&bass, &silence, 0, length, length), fade(&silence, &bass, 0, length, length));
    let window = SECOND / 10;
    let level = |out: &[f64], at: usize| 10.0 * (power(&out[at..at + window]) / 0.125).log10();
    let middle = length / 2;
    for at in (0..length - window).step_by(window) {
        let (o, n) = (level(&old, at), level(&new, at));
        if at + window <= middle - window {
            assert!(o > -1.0 && n < -40.0, "before the middle, at {at}: {o} and {n} dB");
        } else if at >= middle + window {
            assert!(o < -40.0 && n > -1.0, "behind the middle, at {at}: {o} and {n} dB");
        }
    }
}

#[test]
fn no_sample_jumps() {
    // Loud and low tones: the steepest step they can make is known, and the guard has work.
    let (hz_a, hz_b, frames) = (110.0, 165.0, 5 * SECOND);
    let (a, b) = (sine(hz_a, 1.0, frames), sine(hz_b, 1.0, frames));
    let steepest = std::f64::consts::TAU * (hz_a + hz_b) / f64::from(RATE);
    for (start, length) in [(1234, SECOND), (0, 4 * SECOND)] {
        let mut mixer = Mixer::new(MONO).unwrap();
        mixer.cue(MONO, 0.8).unwrap();
        mixer.crossfade(start, length as u64).unwrap();
        let mut out = run(&mut mixer, &a, &b, start as usize + length / 2, &[777]);
        // Both gains move in the middle of it.
        mixer.set_gain(Deck::A, 0.3).unwrap();
        mixer.set_gain(Deck::B, 1.0).unwrap();
        let from = mixer.needed(0);
        assert_eq!(from, Frames::default());
        let played = out.len();
        out.extend(run(&mut mixer, &a[played..], &b[length / 2..], length / 2 + 4000, &[777]));
        for (n, two) in out.windows(2).enumerate() {
            let step = (two[1] - two[0]).abs();
            assert!(step < steepest * 1.1, "{step} from {n} to the next, at most {steepest}");
        }
    }
}

#[test]
fn two_loud_songs_do_not_clip() {
    // Square waves at full scale: the worst there is.
    let square = |hz: f64| sine(hz, 1.0, 6 * SECOND).iter().map(|x| x.signum() as f32).collect::<Vec<_>>();
    let (a, b) = (square(97.0), square(441.0));
    let mut mixer = Mixer::new(MONO).unwrap();
    mixer.cue(MONO, 1.0).unwrap();
    mixer.crossfade(SECOND as u64, 4 * SECOND as u64).unwrap();
    let out = run(&mut mixer, &a, &b, 6 * SECOND, &[4096]);
    assert!(out.iter().all(|x| x.abs() <= 1.0));
}

#[test]
fn the_guard_takes_little_from_loud_songs() {
    // Noise as dense as a loud record: 9 dB below full scale on average, its tips cut at full scale.
    let length = 8 * SECOND;
    let loud = |seed| {
        let noise = pink(seed, length);
        let level = (0.126 / power(&noise)).sqrt();
        noise.iter().map(|x| (x * level).clamp(-1.0, 1.0)).collect::<Vec<_>>()
    };
    let (a, b) = (loud(1), loud(2));
    let small = |x: &[f64]| x.iter().map(|s| s * 0.01).collect::<Vec<_>>();
    // The same fade so quiet that the guard has nothing to do, made as loud again.
    let free: Vec<f64> = fade(&small(&a), &small(&b), 0, length, length).iter().map(|x| x * 100.0).collect();
    let held = fade(&a, &b, 0, length, length);
    assert!(free.iter().any(|x| x.abs() > 1.3), "without the guard it clips");
    assert!(held.iter().all(|x| x.abs() <= 1.0));
    for (n, (held, free)) in held.chunks(SECOND).zip(free.chunks(SECOND)).enumerate() {
        let db = 10.0 * (power(held) / power(free)).log10();
        assert!(db > -1.0, "second {n}: {db} dB");
    }
}

#[test]
fn a_gain_gets_there_without_a_step_and_stays() {
    let ones = vec![1.0; SECOND];
    let mut mixer = Mixer::new(MONO).unwrap();
    mixer.set_gain(Deck::A, 0.25).unwrap();
    let out = run(&mut mixer, &ones, &[], SECOND, &[100]);
    assert!(out.windows(2).all(|w| w[0] >= w[1] && w[0] - w[1] < 0.001));
    assert!(out[SECOND / 10..].iter().all(|x| *x == 0.25));
    // Back at 1 it is the song itself again.
    mixer.set_gain(Deck::A, 1.0).unwrap();
    let song = white(5, SECOND);
    let out = run(&mut mixer, &song, &[], SECOND, &[100]);
    assert_eq!(out[SECOND / 10..], song[SECOND / 10..]);
}

#[test]
fn a_song_that_ends_goes_on_as_silence() {
    let (a, b) = (vec![0.5; 1000], white(6, 3 * SECOND));
    let out = fade(&a, &b, 2000, SECOND, 2 * SECOND);
    assert!(out[1000..2000].iter().all(|x| *x == 0.0));
    assert_eq!(out[2000 + SECOND..], b[SECOND..2 * SECOND - 2000]);
}

#[test]
fn songs_follow_each_other_on_the_free_deck() {
    let songs = [white(7, 4 * SECOND), white(8, 4 * SECOND), white(9, 4 * SECOND)];
    let mut mixer = Mixer::new(STEREO).unwrap();
    assert_eq!(mixer.cue(STEREO, 1.0), Ok(Deck::B));
    mixer.crossfade(0, SECOND as u64).unwrap();
    run(&mut mixer, &songs[0], &songs[1], SECOND, &[512]);
    assert_eq!(mixer.live(), Deck::B);
    assert_eq!(mixer.cue(STEREO, 1.0), Ok(Deck::A));
    mixer.crossfade(0, SECOND as u64 / 2 * 2).unwrap();
    let out = run(&mut mixer, &songs[2], &songs[1][2 * SECOND..], SECOND + 10, &[512]);
    assert_eq!(mixer.live(), Deck::A);
    assert_eq!(out[2 * SECOND..], songs[2][2 * SECOND..2 * SECOND + 20]);
}

#[test]
fn what_cannot_be_mixed_is_refused_and_said() {
    let mut mixer = Mixer::new(STEREO).unwrap();
    let error = mixer.cue(Format { rate: 44_100, channels: 2 }, 1.0).unwrap_err();
    assert_eq!(error, Error::RatesDiffer { playing: 48_000, next: 44_100 });
    assert_eq!(error.to_string(), "the next song has 44100 Hz and the one that plays 48000 Hz: songs of different rates cannot be mixed yet");
    assert_eq!(mixer.cue(MONO, 1.0), Err(Error::ChannelsDiffer { playing: 2, next: 1 }));
    assert_eq!(mixer.crossfade(0, 480_000), Err(Error::NothingCued));
    assert!(matches!(mixer.cue(STEREO, f64::NAN), Err(Error::Gain(_))));
    assert_eq!(mixer.set_gain(Deck::A, -0.1), Err(Error::Gain(-0.1)));
    mixer.cue(STEREO, 1.0).unwrap();
    assert_eq!(mixer.crossfade(0, 47_999), Err(Error::TooShort { frames: 47_999, least: 48_000 }));
    mixer.crossfade(10, 48_000).unwrap();
    assert_eq!(mixer.crossfade(10, 48_000), Err(Error::Fading));
    // Before it begins it can be taken back, and not after.
    assert!(mixer.cancel() && !mixer.cancel());
    mixer.crossfade(0, 48_000).unwrap();
    assert!(!mixer.cancel());
    assert_eq!(mixer.cue(STEREO, 1.0), Err(Error::Fading));
    assert_eq!(Mixer::new(Format { rate: 0, channels: 2 }).unwrap_err(), Error::Rate(0));
    assert_eq!(Mixer::new(Format { rate: 48_000, channels: 9 }).unwrap_err(), Error::Channels(9));
}
