//! One sound, taken apart in the ways the checks need.
use crate::fft::Fft;
use crate::take::{Take, BLOCK, RATE};

/// The bands in which rises of loudness are followed.
pub const BANDS: usize = 16;
/// Seconds between two rows of [`Heard::rises`].
pub const RISE_STEP: f64 = 0.005;

/// The samples of a frame, those from one frame to the next, and how many frequencies are kept.
const FINE: (usize, usize, usize) = (1024, 200, 512);
const DEEP: (usize, usize, usize) = (4096, 1000, 512);

/// Rows of numbers, one row for each step in time.
pub struct Rows {
    step: f64,
    width: usize,
    all: Vec<f32>,
}

impl Rows {
    /// The power of the first `width` frequencies of frames of `len` samples, every `hop` samples.
    pub fn power(samples: &[f32], len: usize, hop: usize, width: usize) -> Rows {
        let mut fft = Fft::new(len);
        let mut all = Vec::with_capacity((samples.len() / hop + 1) * width);
        for i in 0..=samples.len() / hop { fft.power(samples, i * hop, width, &mut all); }
        Rows { step: hop as f64 / RATE, width, all }
    }

    /// The rows of `samples` at the given seconds, one for each `step`.
    pub fn power_at(samples: &[f32], len: usize, step: f64, width: usize, places: impl Iterator<Item = f64>) -> Rows {
        let mut fft = Fft::new(len);
        let mut all = Vec::new();
        for place in places {
            // Before its beginning a song is silent.
            if place < 0.0 { all.resize(all.len() + width, 0.0) } else { fft.power(samples, (place * RATE).round() as usize, width, &mut all) }
        }
        Rows { step, width, all }
    }

    /// The sums of each `n` rows.
    pub fn sums(&self, n: usize) -> Rows {
        let all = self.all.chunks_exact(self.width * n).flat_map(|rows| {
            (0..self.width).map(move |i| rows.iter().skip(i).step_by(self.width).sum::<f32>())
        }).collect();
        Rows { step: self.step * n as f64, width: self.width, all }
    }

    /// Everything from row `i` on.
    pub fn from(&self, i: usize) -> &[f32] { self.all.get(i * self.width..).unwrap_or(&[]) }

    pub fn step(&self) -> f64 { self.step }
    pub fn len(&self) -> usize { self.all.len() / self.width }

    pub fn row(&self, i: usize) -> Option<&[f32]> { self.all.get(i.checked_mul(self.width)?..(i + 1) * self.width) }

    /// The row nearest to a time; none before the beginning and behind the end.
    pub fn at(&self, time: f64) -> Option<&[f32]> {
        let i = (time / self.step).round();
        if i >= 0.0 { self.row(i as usize) } else { None }
    }
}

/// A song or a change at the rate of the judge. Times are seconds from its first sample.
pub struct Heard {
    pub seconds: f64,
    pub rises: Rises,
    /// Every 10 ms ([`FINE`]), 51 ms long, 19.5 Hz from one frequency to the next.
    pub fine: Rows,
    /// Every 50 ms ([`DEEP`]), 205 ms long, 4.9 Hz from one frequency to the next, up to 2.5 kHz.
    pub deep: Rows,
    /// The power of each 10 ms at the full rate, in decibels.
    pub levels: Vec<f64>,
    /// The power of each row of [`Heard::fine`] as the ear has it.
    loud: Vec<f64>,
    pub mono: Vec<f32>,
}

impl Heard {
    pub fn new(take: &Take) -> Heard {
        let mono = take.mono();
        let rises = Rises::new(&mono);
        let fine = Rows::power(&mono, FINE.0, FINE.1, FINE.2);
        let deep = Rows::power(&mono, DEEP.0, DEEP.1, DEEP.2);
        let weights: Vec<f64> = (0..FINE.2).map(weight).collect();
        let loud = (0..fine.len()).filter_map(|i| fine.row(i)).map(|row| row.iter().zip(&weights).map(|(p, w)| f64::from(*p) * w).sum()).collect();
        Heard { seconds: mono.len() as f64 / RATE, rises, fine, deep, levels: take.levels(), loud, mono }
    }

    /// [`Heard::fine`] and [`Heard::deep`] of the record `mono` for each frame of this change, at the place of the
    /// record that is heard there.
    pub fn laid(&self, mono: &[f32], place: impl Fn(f64) -> f64) -> [Rows; 2] {
        [(&self.fine, FINE), (&self.deep, DEEP)].map(|(rows, (len, _, width))| {
            Rows::power_at(mono, len, rows.step, width, (0..rows.len()).map(|i| place(i as f64 * rows.step)))
        })
    }

    /// The mean power from one time to another, in decibels.
    pub fn level(&self, from: f64, to: f64) -> Option<f64> {
        let at = |t: f64| ((t.max(0.0) / BLOCK).round() as usize).min(self.levels.len());
        let blocks = self.levels.get(at(from)..at(to))?;
        if blocks.is_empty() { return None; }
        Some(crate::take::decibels(blocks.iter().map(|l| 10f64.powf(l / 10.0)).sum::<f64>() / blocks.len() as f64))
    }

    /// The loudness from one time to another, in decibels: what is low counts less, what is high counts more, as
    /// the ear has it.
    pub fn loudness(&self, from: f64, to: f64) -> Option<f64> {
        if from < -0.05 || to > self.seconds + 0.05 { return None; }
        let rows = (from.max(0.0) / self.fine.step).round() as usize..((to / self.fine.step).round() as usize).min(self.fine.len());
        let count = rows.len();
        if count == 0 { return None; }
        let sum: f64 = self.loud[rows].iter().sum();
        // The power of a full-scale sine in such a frame, so that the figures are near those of a meter.
        Some(crate::take::decibels(sum / count as f64 / 98_304.0))
    }
}

/// Roughly the curve of a loudness meter for the frequency `k` of [`Heard::fine`].
fn weight(k: usize) -> f64 {
    match k {
        0..=1 => 0.0,
        2..=4 => 0.6,
        5..=50 => 1.0,
        51..=101 => 1.6,
        _ => 2.4,
    }
}

/// The samples of a frame of [`Rises`], and the lowest and highest frequency that is looked at.
const LEN: usize = 512;
const LOW: f64 = 50.0;
const HIGH: f64 = 9_000.0;

/// How the rises of a sound are measured: the bands, and below which power nothing is told apart in them.
pub struct Rises {
    /// How much louder each band is than 10 ms before, every [`RISE_STEP`].
    pub rows: Rows,
    edges: Vec<usize>,
    /// Far below the usual level of a band, so that hiss does not count.
    floor: Vec<f32>,
}

impl Rises {
    /// Quick enough for a whole song.
    pub fn new(mono: &[f32]) -> Rises {
        let hop = (RISE_STEP * RATE) as usize;
        let mut edges = vec![1usize];
        for b in 1..=BANDS {
            let hz = LOW * (HIGH / LOW).powf(b as f64 / BANDS as f64);
            let edge = (hz / (RATE / LEN as f64)).round() as usize;
            edges.push(edge.max(edges[b - 1] + 1));
        }
        let frames = Rows::power(mono, LEN, hop, LEN / 2);
        let power = bands(&frames, &edges);
        let rows = (power.len() / BANDS).max(1) as f32;
        let floor: Vec<f32> = (0..BANDS).map(|b| power.iter().skip(b).step_by(BANDS).sum::<f32>() / rows * 1e-3 + 1e-6).collect();
        Rises { rows: rises(&power, &floor), edges, floor }
    }

    /// The same for frames at any places of the sound `mono`, one after the other.
    pub fn at(&self, mono: &[f32], places: impl Iterator<Item = f64>) -> Rows {
        rises(&bands(&Rows::power_at(mono, LEN, RISE_STEP, LEN / 2, places), &self.edges), &self.floor)
    }
}

/// The power in each band.
fn bands(frames: &Rows, edges: &[usize]) -> Vec<f32> {
    (0..frames.len()).filter_map(|i| frames.row(i)).flat_map(|row| edges.windows(2).map(|e| row[e[0]..e[1]].iter().sum::<f32>())).collect()
}

fn rises(power: &[f32], floor: &[f32]) -> Rows {
    let decibels: Vec<f32> = power.as_chunks::<BANDS>().0.iter().flat_map(|row| row.iter().zip(floor).map(|(p, f)| 10.0 * (p + f).log10())).collect();
    let all = (0..decibels.len()).map(|i| if i < 2 * BANDS { 0.0 } else { decibels[i] - decibels[i - 2 * BANDS] }).collect();
    Rows { step: RISE_STEP, width: BANDS, all }
}
