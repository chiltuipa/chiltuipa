//! Where something is struck. A hit must be heard once and whole, so nothing is cut near one.

/// The length of one step, in seconds.
const STEP: f64 = 0.0025;
/// The steps whose loudness is compared with the steps before them.
const AFTER: usize = 2;
const BEFORE: usize = 8;
/// How many times more energy a hit has than what was there before it: in the highs, and in the bass.
const RISE: f32 = 4.0;
/// What is this much quieter than the loudest of the last seconds is no hit.
const QUIET: f32 = 0.003;
/// How fast the loudest is forgotten, for each step: half in 3.5 s.
const FORGET: f32 = 0.9995;
/// Two hits closer than this, in steps, are one.
const ONE: usize = 12;

/// Finds hits in samples that arrive in any blocks.
#[derive(Debug)]
pub struct Hits {
    channels: usize,
    step: usize,
    /// How strongly the filter for the bass follows.
    follow: f32,
    bass: f32,
    last: f32,
    /// The step that is being filled: frames so far, energy of the jumps between samples and of the bass.
    filled: usize,
    now: [f32; 2],
    /// The energies of the last steps, the newest at the end.
    past: [[f32; 2]; AFTER + BEFORE],
    loudest: [f32; 2],
    steps: usize,
    found: Vec<usize>,
}

impl Hits {
    pub fn new(rate: f64, channels: usize) -> Hits {
        let step = (rate * STEP) as usize;
        let follow = (150.0 * 6.3 / rate).min(1.0) as f32;
        Hits { channels, step, follow, bass: 0.0, last: 0.0, filled: 0, now: [0.0; 2], past: [[0.0; 2]; AFTER + BEFORE], loudest: [0.0; 2], steps: 0, found: Vec::new() }
    }

    /// How far behind a hit the samples have to reach until it is known.
    pub fn delay(&self) -> usize { (AFTER + 1) * self.step }

    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(self.channels) {
            let mono: f32 = frame.iter().sum();
            self.bass += self.follow * (mono - self.bass);
            self.now[0] += (mono - self.last) * (mono - self.last);
            self.now[1] += self.bass * self.bass;
            self.last = mono;
            self.filled += 1;
            if self.filled == self.step { self.close(); }
        }
    }

    fn close(&mut self) {
        self.past.rotate_left(1);
        self.past[AFTER + BEFORE - 1] = self.now;
        self.now = [0.0; 2];
        self.filled = 0;
        self.steps += 1;
        let mut hit = false;
        for band in 0..2 {
            let mean = |steps: &[[f32; 2]]| steps.iter().map(|s| s[band]).sum::<f32>() / steps.len() as f32;
            let (before, after) = (mean(&self.past[..BEFORE]), mean(&self.past[BEFORE..]));
            self.loudest[band] = (self.loudest[band] * FORGET).max(after);
            hit |= after > RISE * before && after > QUIET * self.loudest[band] && after > 1e-9;
        }
        let at = self.steps.saturating_sub(AFTER);
        if hit && self.found.last().is_none_or(|l| at * self.step >= l + ONE * self.step) { self.found.push(at * self.step); }
    }

    /// Whether a hit begins between two frames of the song.
    pub fn between(&self, from: i64, to: i64) -> bool {
        let first = self.found.partition_point(|h| (*h as i64) < from);
        self.found.get(first).is_some_and(|h| (*h as i64) < to)
    }

    /// Forgets the hits before a frame.
    pub fn forget(&mut self, before: usize) {
        let gone = self.found.partition_point(|h| *h < before);
        // One is kept, so that the next is not taken for a new one when it is the same.
        self.found.drain(..gone.saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bass note that is held, with clicks at 0.5 s and 0.8 s.
    fn song() -> Vec<f32> {
        (0..44_100).map(|i| {
            let t = i as f32 / 44_100.0;
            let click = |at: f32| if t >= at { 0.5 * (-(t - at) * 80.0).exp() * if i % 2 == 0 { 1.0 } else { -1.0 } } else { 0.0 };
            0.3 * (t * std::f32::consts::TAU * 55.0).sin() + click(0.5) + click(0.8)
        }).collect()
    }

    #[test]
    fn hits_are_found_over_a_held_bass_in_any_blocks() {
        let mut whole = Hits::new(44_100.0, 1);
        whole.push(&song());
        // The song begins at once, which is a hit too.
        assert_eq!(whole.found.len(), 3, "{:?}", whole.found);
        for (hit, at) in whole.found.iter().skip(1).zip([0.5, 0.8]) { assert!((*hit as f64 / 44_100.0 - at).abs() < 0.006, "{:?}", whole.found); }
        let mut parts = Hits::new(44_100.0, 1);
        for block in song().chunks(77) { parts.push(block); }
        assert_eq!(parts.found, whole.found);
        assert!(whole.between(21_700, 22_400) && !whole.between(23_000, 35_000));
        whole.forget(30_000);
        assert!(whole.between(35_000, 35_500));
    }
}
