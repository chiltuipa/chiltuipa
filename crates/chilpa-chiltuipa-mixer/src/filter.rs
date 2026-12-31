//! The crossover: a 4th-order Linkwitz-Riley pair, two Butterworth filters of 2nd order in a row on each side.
//!
//! Its two bands add up to a flat level at every frequency, but not to the song itself: the phase turns once
//! around the corner. So a song cannot go from "as it is" to "in two bands" at once, and a blend of both would
//! cancel at the corner. Instead the corner slides: at a corner far below hearing everything is in the upper band
//! and the sum is the song but for a trace, and from there it moves to its place while the level stays flat. The
//! filters are the trapezoidal state-variable kind, which stay stable and quiet while their corner moves.
use crate::CHANNELS_MOST;

/// The damping of a 2nd-order Butterworth filter.
const DAMPING: f64 = core::f64::consts::SQRT_2;
/// A state below this is nothing, and is made nothing: numbers near the end of the range are slow to calculate.
const NOTHING: f64 = 1e-30;

/// The corner of a filter as the numbers its calculation needs.
#[derive(Debug, Clone, Copy)]
struct Corner { a1: f64, a2: f64, a3: f64 }

impl Corner {
    /// `g` is tan(pi * corner / rate).
    fn new(g: f64) -> Corner {
        let a1 = 1.0 / (1.0 + g * (g + DAMPING));
        Corner { a1, a2: g * a1, a3: g * g * a1 }
    }
}

/// One 2nd-order filter with its low and its high side.
#[derive(Debug, Clone, Copy, Default)]
struct Stage { s1: f64, s2: f64 }

impl Stage {
    #[inline]
    fn split(&mut self, x: f64, c: &Corner) -> (f64, f64) {
        let v3 = x - self.s2;
        let band = c.a1 * self.s1 + c.a2 * v3;
        let low = self.s2 + c.a2 * self.s1 + c.a3 * v3;
        self.s1 = 2.0 * band - self.s1;
        self.s2 = 2.0 * low - self.s2;
        (low, x - DAMPING * band - low)
    }

    fn settle(&mut self) {
        if self.s1.abs() < NOTHING { self.s1 = 0.0; }
        if self.s2.abs() < NOTHING { self.s2 = 0.0; }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Channel { first: Stage, low: Stage, high: Stage }

/// The crossover of one deck, for all its channels.
#[derive(Debug, Clone)]
pub(crate) struct Crossover {
    g: f64,
    corner: Corner,
    channels: [Channel; CHANNELS_MOST],
}

/// tan(pi * hz / rate): the corner frequency as the filters take it.
pub(crate) fn warped(hz: f64, rate: f64) -> f64 { (core::f64::consts::PI * hz / rate).tan() }

impl Crossover {
    pub fn new(g: f64) -> Crossover {
        Crossover { g, corner: Corner::new(g), channels: [Channel::default(); CHANNELS_MOST] }
    }

    pub fn set(&mut self, g: f64) {
        self.g = g;
        self.corner = Corner::new(g);
    }

    /// Moves the corner by a factor.
    pub fn slide(&mut self, by: f64) { self.set(self.g * by); }

    /// Splits one frame. `out` gets the sum of the bands, each at its gain.
    #[inline]
    pub fn frame(&mut self, x: &[f64; CHANNELS_MOST], channels: usize, low: f64, high: f64, out: &mut [f64; CHANNELS_MOST]) {
        for ((state, x), o) in self.channels.iter_mut().zip(x).zip(out).take(channels) {
            let (l, h) = state.first.split(*x, &self.corner);
            let l = state.low.split(l, &self.corner).0;
            let h = state.high.split(h, &self.corner).1;
            *o = low * l + high * h;
        }
    }

    /// Clears what has died away.
    pub fn settle(&mut self) {
        for c in &mut self.channels {
            c.first.settle();
            c.low.settle();
            c.high.settle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The level of a sine behind the crossover, in dB, after it has settled.
    fn level(hz: f64, rate: f64, low: f64, high: f64) -> f64 {
        let mut crossover = Crossover::new(warped(190.0, rate));
        let (mut re, mut im) = (0.0, 0.0);
        // Whole periods, so that the sums are exact: half a second to settle, then 200 periods.
        let from = (rate / 2.0) as usize;
        let count = (200.0 * rate / hz) as usize;
        for n in 0..from + count {
            let phase = core::f64::consts::TAU * hz * n as f64 / rate;
            let mut out = [0.0; CHANNELS_MOST];
            crossover.frame(&[phase.sin(); CHANNELS_MOST], 1, low, high, &mut out);
            if n >= from {
                re += out[0] * phase.sin();
                im += out[0] * phase.cos();
            }
        }
        20.0 * (2.0 * re.hypot(im) / count as f64).log10()
    }

    #[test]
    fn the_two_bands_add_up_flat() {
        for rate in [44_100.0, 48_000.0, 192_000.0] {
            for hz in [20.0, 60.0, 120.0, 170.0, 190.0, 210.0, 300.0, 1_000.0, 10_000.0] {
                let db = level(hz, rate, 1.0, 1.0);
                assert!(db.abs() < 0.1, "{hz} Hz at {rate}: {db} dB");
            }
        }
    }

    #[test]
    fn each_band_is_a_linkwitz_riley_of_4th_order() {
        // Half the amplitude at the corner on both sides, and 24 dB for each octave away from it.
        for (low, high, octave) in [(1.0, 0.0, 2.0), (0.0, 1.0, 0.5)] {
            let corner = level(190.0, 48_000.0, low, high);
            assert!((corner + 6.02).abs() < 0.05, "{corner} dB at the corner");
            let slope = level(190.0 * octave * octave, 48_000.0, low, high) - level(190.0 * octave * octave * octave, 48_000.0, low, high);
            assert!((slope - 24.0).abs() < 0.3, "{slope} dB in an octave");
        }
    }
}
