//! A voice a semitone up or down.
mod common;
use chilpa_chiltuipa_tempo::{shift, Error};
use common::*;

const FORMANTS: [(f64, f64); 3] = [(700.0, 80.0), (1220.0, 90.0), (2600.0, 120.0)];

/// A sung "ah": a pulse for each wave, through the resonances of a throat.
fn sung(pitch: f64, length: f64) -> Vec<f32> {
    let rate = f64::from(RATE);
    let mut phase = 0.0;
    let mut state = [[0.0f64; 2]; 3];
    seconds(length, |t| {
        phase += pitch * (1.0 + 0.004 * (t * 34.0).sin()) / rate;
        let mut s = if phase >= 1.0 { phase -= 1.0; 1.0 } else { 0.0 };
        for (z, (hz, wide)) in state.iter_mut().zip(FORMANTS) {
            let r = (-std::f64::consts::PI * wide / rate).exp();
            let out = s * (1.0 - r) + 2.0 * r * (std::f64::consts::TAU * hz / rate).cos() * z[0] - r * r * z[1];
            *z = [out, z[0]];
            s = out;
        }
        s * 4000.0
    })
}

/// The pitch, by the strongest of many tones near what is expected.
fn pitch(song: &[f32], near: f64) -> f64 {
    // The fifth harmonic is close to the first formant and tells the pitch five times as sharply.
    let strength = |hz: f64| tone(song, hz * 5.0);
    (-60..=60).map(|i| near * (1.0 + f64::from(i) * 0.0015)).max_by(|a, b| strength(*a).total_cmp(&strength(*b))).unwrap()
}

/// How strong each harmonic up to 3200 Hz is, in decibels: what a throat makes of a pitch.
fn colour(song: &[f32], pitch: f64) -> Vec<f64> {
    (1..=(3200.0 / pitch) as usize).map(|n| {
        let power = (-4..=4).map(|d| tone(song, n as f64 * pitch * (1.0 + 0.0025 * f64::from(d))).powi(2)).sum::<f64>();
        10.0 * (power + 1e-12).log10()
    }).collect()
}

/// How far two colours are apart, in decibels, whatever the loudness.
fn apart(a: &[f64], b: &[f64]) -> f64 {
    let steps: Vec<f64> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    let mean = steps.iter().sum::<f64>() / steps.len() as f64;
    (steps.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / steps.len() as f64).sqrt()
}

#[test]
fn a_semitone_moves_the_pitch_and_not_the_colour() {
    for own in [110.0, 146.8, 220.0] {
        let song = sung(own, 1.5);
        let middle = 11_025..55_125;
        for semitones in [-1.0, 1.0] {
            let heard = shift(&song, RATE, 1, semitones).unwrap();
            assert_eq!(heard.len(), song.len());
            let wanted = own * (semitones / 12.0f64).exp2();
            let found = pitch(&heard[middle.clone()], wanted);
            assert!((found / wanted - 1.0).abs() < 0.004, "{own} Hz by {semitones}: {found:.2} Hz and not {wanted:.2}");
            // Against a voice that sings the other note, and against a record that is only turned faster or slower.
            let real = colour(&sung(wanted, 1.5)[middle.clone()], wanted);
            let ratio = wanted / own;
            let turned: Vec<f32> = (0..55_125).map(|i| {
                let at = f64::from(i) * ratio;
                let part = at.fract() as f32;
                song[at as usize] * (1.0 - part) + song[at as usize + 1] * part
            }).collect();
            let kept = apart(&colour(&heard[middle.clone()], wanted), &real);
            let moved = apart(&colour(&turned[middle.clone()], wanted), &real);
            // The higher the voice, the further apart its harmonics, and the less they tell of what is between them.
            let share = if own < 200.0 { 0.6 } else { 1.0 };
            assert!(kept < share * moved, "{own} Hz by {semitones}: {kept:.1} dB from the sung note, turned {moved:.1} dB");
            let level = decibels(loudness(&heard[middle.clone()]), loudness(&song[middle.clone()]));
            assert!(level.abs() < 1.5, "{own} Hz by {semitones}: {level:.1} dB");
        }
    }
}

#[test]
fn what_has_no_pitch_stays_as_it_is() {
    let hits: Vec<f64> = (0..8).map(|i| 0.1 + f64::from(i) * 0.12).collect();
    let hiss: Vec<f32> = drums(1.2, &hits).iter().enumerate().map(|(i, s)| if (i / 5292) % 2 == 1 { *s } else { 0.0 }).collect();
    let noise = { let mut n = 7u32; seconds(1.0, |_| { n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); f64::from(n >> 8) / f64::from(1 << 25) - 0.25 }) };
    for song in [noise, vec![0.0; 30_000], vec![0.1; 10], Vec::new()] {
        let heard = shift(&song, RATE, 1, 1.0).unwrap();
        assert_eq!(heard.len(), song.len());
        assert!(heard.iter().zip(&song).all(|(a, b)| (a - b).abs() < 1e-4));
    }
    assert!(shift(&hiss, RATE, 1, -1.0).unwrap().iter().all(|s| s.is_finite()));
}

#[test]
fn two_channels_stay_together_and_no_semitone_changes_nothing() {
    let song = sung(180.0, 0.8);
    let both: Vec<f32> = song.iter().flat_map(|s| [*s, *s]).collect();
    assert_eq!(shift(&both, RATE, 2, 0.0).unwrap(), both);
    let heard = shift(&both, RATE, 2, 1.0).unwrap();
    assert!(heard.as_chunks::<2>().0.iter().all(|f| f[0] == f[1]));
    let one: Vec<f32> = heard.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    assert_eq!(one, shift(&song, RATE, 1, 1.0).unwrap());
    assert_eq!(shift(&song, RATE, 1, 3.0), Err(Error::Semitones(3.0)));
    assert_eq!(shift(&song, RATE, 3, 1.0), Err(Error::Channels(3)));
    assert_eq!(shift(&song, 100, 1, 1.0), Err(Error::Rate(100)));
}
