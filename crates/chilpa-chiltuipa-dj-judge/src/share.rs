//! How much of what is heard belongs to which song.
//!
//! In short stretches the power of the change is explained as so much of the old song and so much of the new one,
//! band by band. What the mixer says it did is not asked.
use crate::heard::{Heard, Rows};
use crate::track::Track;

/// Seconds between two entries.
pub const STEP: f64 = 0.1;
/// The parts of the sound that are told apart: from this to the next frequency, in Hz.
const PARTS: [f64; 5] = [40.0, 150.0, 500.0, 2_500.0, 9_000.0];
/// The bass line and the bass drum, in Hz.
const BASS: (f64, f64) = (35.0, 160.0);
/// A song that is a smaller part of the sound than this is not heard.
const HEARD_LEAST: f64 = 0.05;

/// One song and where it is.
pub struct Song {
    pub heard: Heard,
    pub track: Track,
}

/// What a song adds in one part of the sound.
#[derive(Debug, Clone, Copy, Default)]
pub struct Part {
    /// The factor on the record, as amplitude.
    pub gain: f64,
    /// The power it adds.
    pub power: f64,
}

/// The two songs in one stretch of the change.
#[derive(Debug, Clone, Copy, Default)]
pub struct Shares {
    /// The old and the new song in each of the [`PARTS`].
    parts: [[Part; 4]; 2],
    /// The same for the bass by itself, measured with a finer ear.
    pub bass: [Part; 2],
}

impl Shares {
    /// How much of the sound a song is, from 0 to 1.
    pub fn of(&self, song: usize) -> f64 {
        // What is low is loud in figures and not in the ear.
        let power = |s: usize| self.parts[s].iter().zip([0.3, 1.0, 1.6, 2.4]).map(|(p, w)| p.power * w).sum::<f64>();
        let whole = power(0) + power(1);
        if whole > 0.0 { power(song) / whole } else { 0.0 }
    }

    pub fn heard(&self, song: usize) -> bool { self.of(song) >= HEARD_LEAST }

    /// Where voices are.
    pub fn middle(&self, song: usize) -> Part { self.parts[song][2] }

    /// How much of the bass a song is, from 0 to 1.
    pub fn of_bass(&self, song: usize) -> f64 {
        let whole = self.bass[0].power + self.bass[1].power;
        if whole > 0.0 { self.bass[song].power / whole } else { 0.0 }
    }
}

/// The frames of the change and, frame for frame, what the records have there.
pub struct Laid {
    /// Of the old and the new song: [`Heard::fine`] and [`Heard::deep`].
    songs: [[Rows; 2]; 2],
}

impl Laid {
    pub fn new(change: &Heard, songs: &[Song; 2]) -> Laid {
        Laid { songs: songs.each_ref().map(|s| change.laid(&s.heard.mono, |time| s.track.at(time))) }
    }

    /// The power of a frequency of [`Heard::fine`] on the record of a song.
    pub fn fine(&self, song: usize, frame: usize) -> Option<&[f32]> { self.songs[song][0].row(frame) }
}

/// The shares at each [`STEP`] of the change.
pub fn measure(change: &Heard, laid: &Laid) -> Vec<Shares> {
    let fine = |hz: f64| (hz / 19.531_25).round() as usize;
    let deep = |hz: f64| (hz / 4.882_812_5).round() as usize;
    let raw: Vec<Shares> = (0..(change.seconds / STEP) as usize).map(|i| {
        let time = (i as f64 + 0.5) * STEP;
        let mut shares = Shares::default();
        for part in 0..4 {
            let bins = (fine(PARTS[part]), fine(PARTS[part + 1]));
            let found = split(&change.fine, [&laid.songs[0][0], &laid.songs[1][0]], (time, 0.2), bins);
            for (song, found) in found.into_iter().enumerate() { shares.parts[song][part] = found; }
        }
        shares.bass = split(&change.deep, [&laid.songs[0][1], &laid.songs[1][1]], (time, 0.25), (deep(BASS.0), deep(BASS.1)));
        shares
    }).collect();
    // One stretch can be misjudged where the two songs happen to add up or cancel; its neighbours are asked too.
    (0..raw.len()).map(|i| {
        let near = &raw[i.saturating_sub(1)..(i + 2).min(raw.len())];
        let mut out = raw[i];
        for song in 0..2 {
            for part in 0..4 { out.parts[song][part] = middle(near.iter().map(|s| s.parts[song][part])); }
            out.bass[song] = middle(near.iter().map(|s| s.bass[song]));
        }
        out
    }).collect()
}

fn middle(parts: impl Iterator<Item = Part>) -> Part {
    let mut parts: Vec<Part> = parts.collect();
    parts.sort_by(|a, b| a.gain.total_cmp(&b.gain));
    parts[(parts.len() - 1) / 2]
}

/// The two factors, none below 0, with which the powers of the songs come nearest to the power of the change.
fn split(change: &Rows, songs: [&Rows; 2], (time, half): (f64, f64), bins: (usize, usize)) -> [Part; 2] {
    let reach = (half / change.step()).round() as usize;
    let middle = (time / change.step()).round() as usize;
    let (mut xx, mut xa, mut xb, mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut sum_a, mut sum_b, mut frames) = (0.0, 0.0, 0.0);
    for i in middle.saturating_sub(reach)..=middle + reach {
        let (Some(x), Some(a), Some(b)) = (change.row(i), songs[0].row(i), songs[1].row(i)) else { continue };
        frames += 1.0;
        for ((x, a), b) in x[bins.0..bins.1].iter().zip(&a[bins.0..bins.1]).zip(&b[bins.0..bins.1]) {
            let (x, a, b) = (f64::from(*x), f64::from(*a), f64::from(*b));
            // Loud peaks shall not decide alone: each frequency counts by what is there.
            let w = 1.0 / (x + a + b + 1e-6);
            xx += w * x * x;
            xa += w * x * a;
            xb += w * x * b;
            aa += w * a * a;
            bb += w * b * b;
            ab += w * a * b;
            sum_a += a;
            sum_b += b;
        }
    }
    let alone = |x: f64, s: f64| if s > 0.0 { x / s } else { 0.0 };
    let (only_a, only_b) = (alone(xa, aa), alone(xb, bb));
    // What one song by itself leaves unexplained. Two songs at once always leave a good deal, as their waves add up
    // and cancel; so where one leaves next to nothing, there is no other.
    let (left_a, left_b) = (xx - only_a * xa, xx - only_b * xb);
    let nothing = 0.004 * xx;
    let left = aa * bb - ab * ab;
    let (a, b) = if left_a.min(left_b) < nothing || left <= 1e-4 * aa * bb {
        if left_a < left_b { (only_a, 0.0) } else { (0.0, only_b) }
    } else {
        let (a, b) = ((xa * bb - xb * ab) / left, (xb * aa - xa * ab) / left);
        if a < 0.0 { (0.0, only_b) } else if b < 0.0 { (only_a, 0.0) } else { (a, b) }
    };
    let part = |power: f64, sum: f64| Part { gain: power.sqrt(), power: power * sum / f64::max(frames, 1.0) };
    [part(a, sum_a), part(b, sum_b)]
}
