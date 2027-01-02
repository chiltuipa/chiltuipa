//! The speed of a song without its pitch, and a voice a semitone higher or lower with its own colour.
//!
//! DJ mode plays two songs together only when their beats fall together. [`Speeds`] says how fast a song is played at
//! each moment, also beat by beat after a drummer who moves; [`meet()`] finds the calmest speeds that keep the beats of two
//! songs together; [`Stretch`] plays it like that; [`shift`] moves the pitch of a short voice.
//!
//! The same samples and the same speeds give the same samples, whatever the size of the blocks they come in. A song at
//! its own speed comes out bit by bit as it went in.
#![forbid(unsafe_code)]

mod error;
mod hits;
mod meet;
mod speeds;
mod splice;
mod stretch;
mod voice;

pub use error::{Error, Result};
pub use meet::{meet, Meeting, BEND_MOST, MEET_MOST};
pub use speeds::{Point, Speeds};
pub use stretch::Stretch;
pub use voice::shift;

use core::ops::RangeInclusive;

/// The sample rates this crate takes, in Hz.
pub const RATES: RangeInclusive<u32> = 8_000..=768_000;
/// The most channels [`Stretch`] takes. [`shift`] is for a voice, in one or two.
pub const CHANNELS_MOST: usize = 8;
/// The slowest and the fastest a song can be played, the same as in a mix sheet. What a listener should be given is
/// much less: see the README for the measured limit.
pub const SPEED_LEAST: f64 = 0.5;
pub const SPEED_MOST: f64 = 2.0;
/// The most a voice is moved up or down.
pub const SEMITONES_MOST: f64 = 2.0;

/// What another speed costs on 64-bit ARM. On GitHub's Macs this runs with every change, and the page of the run shows
/// the time. Elsewhere by hand: `cargo test -p chilpa-chiltuipa-tempo --lib cost -- --ignored --nocapture`.
#[cfg(test)]
mod cost {
    use super::*;
    use std::hint::black_box;
    use std::io::Write;
    use std::time::Instant;

    const RATE: u32 = 44_100;
    const SECONDS: usize = 20;

    /// Other tests run beside this one: the quickest of five is nearest to what it takes alone.
    fn quickest(mut work: impl FnMut()) -> f64 {
        let took = (0..5).map(|_| {
            let begin = Instant::now();
            work();
            begin.elapsed().as_secs_f64()
        });
        took.fold(f64::MAX, f64::min)
    }

    #[test]
    #[cfg_attr(not(target_arch = "aarch64"), ignore = "the figures for x86-64 come from the example `render`")]
    fn another_speed_is_faster_than_the_music() {
        // Three notes, and a drum four times a second.
        let sample = |i: usize| {
            let (t, beat) = (i as f32 / 44_100.0, (i % 11_025) as f32 / 44_100.0);
            0.2 * (t * 345.6).sin() + 0.1 * (t * 1382.3).sin() + 0.1 * (t * 2071.0).sin() + 0.4 * (beat * 380.0).sin() * (-beat * 25.0).exp()
        };
        let one: Vec<f32> = (0..SECONDS * RATE as usize).map(sample).collect();
        let two: Vec<f32> = one.iter().flat_map(|s| [*s, *s]).collect();
        let mut said = format!("a second of music ({}, {}):", std::env::consts::ARCH, std::env::consts::OS);
        let mut slowest = 0.0f64;
        let mut block = vec![0.0f32; 2048];
        for speed in [0.95, 1.05] {
            let took = quickest(|| {
                let mut stretch = Stretch::new(RATE, 2, Speeds::steady(speed).unwrap()).unwrap();
                for piece in two.chunks(block.len()) {
                    stretch.push(black_box(piece));
                    while stretch.pull(&mut block) > 0 { black_box(&block); }
                }
            }) / SECONDS as f64;
            slowest = slowest.max(took);
            said += &format!(" two channels at speed {speed} {:.3} ms;", took * 1e3);
        }
        let took = quickest(|| { black_box(shift(black_box(&one[..5 * RATE as usize]), RATE, 1, 1.0).unwrap()); }) / 5.0;
        slowest = slowest.max(took);
        said += &format!(" a voice a semitone higher {:.3} ms", took * 1e3);
        // Not `println!`, which a test that passes keeps to itself.
        let note = if std::env::var_os("GITHUB_ACTIONS").is_some() { "::notice title=a song at another speed::" } else { "" };
        writeln!(std::io::stdout(), "\n{note}{said}").unwrap();
        assert!(slowest < 1.0, "{said}");
    }
}
