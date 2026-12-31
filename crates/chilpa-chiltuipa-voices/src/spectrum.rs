//! What the model looks at: 128 bands of the spectrum, a hundred times a second. Every number here is the one the
//! model was taught with; `tests/network.rs` compares the outcome with the original program.
use core::f32::consts::PI;

pub(crate) const BANDS: usize = 128;
/// Samples from one spectrum to the next.
pub(crate) const HOP: usize = 160;
const SIZE: usize = 512;
const WINDOW: usize = 400;
/// The highest frequency looked at.
const TOP: f64 = 7_000.0;

pub(crate) struct Spectrum {
    window: Vec<f32>,
    /// The turns of the transform, cosine and sine.
    turns: Vec<(f32, f32)>,
    /// For each band the first bin and the weights from there on.
    bands: Vec<(usize, Vec<f32>)>,
}

impl Spectrum {
    pub fn new() -> Spectrum {
        let window = (0..WINDOW).map(|n| 0.5 - 0.5 * (2.0 * PI * n as f32 / (WINDOW - 1) as f32).cos()).collect();
        let turns = (0..SIZE / 2).map(|n| { let (s, c) = (-2.0 * PI * n as f32 / SIZE as f32).sin_cos(); (c, s) }).collect();
        let mel = |hertz: f64| 1127.0 * (1.0 + hertz / 700.0).ln();
        let step = mel(TOP) / (BANDS + 1) as f64;
        let bin = crate::sound::RATE as f64 / SIZE as f64;
        let bands = (0..BANDS)
            .map(|band| {
                let left = band as f64 * step;
                let weight = |k: usize| { let up = (mel(k as f64 * bin) - left) / step; up.min(2.0 - up).max(0.0) as f32 };
                let first = (0..SIZE / 2).find(|k| weight(*k) > 0.0).unwrap_or(0);
                (first, (first..SIZE / 2).map(weight).take_while(|w| *w > 0.0).collect())
            })
            .collect();
        Spectrum { window, turns, bands }
    }

    /// The bands of a piece, lowest first, each with one value for every [`HOP`] samples.
    pub fn bands(&self, piece: &[f32]) -> Vec<f32> {
        let sharp: Vec<f32> = piece.windows(2).map(|s| s[1] - 0.97 * s[0]).collect();
        let frames = piece.len() / HOP;
        let mut out = vec![0.0; BANDS * frames];
        // Two spectra with one transform: one as the real part, one as the imaginary part.
        for pair in (0..frames).step_by(2) {
            let mut wave = [(0.0f32, 0.0f32); SIZE];
            for (n, w) in self.window.iter().enumerate() {
                let at = (pair * HOP + n) as isize - (WINDOW / 2) as isize;
                wave[(SIZE - WINDOW) / 2 + n] = (w * mirrored(&sharp, at), w * mirrored(&sharp, at + HOP as isize));
            }
            self.transform(&mut wave);
            let (mut one, mut two) = ([0.0f32; SIZE / 2], [0.0f32; SIZE / 2]);
            for k in 0..SIZE / 2 {
                let ((a, b), (c, d)) = (wave[k], wave[(SIZE - k) % SIZE]);
                one[k] = ((a + c).powi(2) + (b - d).powi(2)) / 4.0;
                two[k] = ((b + d).powi(2) + (c - a).powi(2)) / 4.0;
            }
            for (frame, power) in [(pair, one), (pair + 1, two)] {
                if frame == frames { break; }
                for (band, (first, weights)) in self.bands.iter().enumerate() {
                    let sum: f32 = weights.iter().zip(&power[*first..]).map(|(w, p)| w * p).sum();
                    out[band * frames + frame] = (sum.max(1e-7).ln() + 4.5) / 5.0;
                }
            }
        }
        out
    }

    fn transform(&self, wave: &mut [(f32, f32); SIZE]) {
        for n in 0..SIZE {
            let m = n.reverse_bits() >> (usize::BITS - SIZE.trailing_zeros());
            if n < m { wave.swap(n, m); }
        }
        let mut half = 1;
        while half < SIZE {
            for block in wave.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                for (k, (l, h)) in low.iter_mut().zip(high).enumerate() {
                    let (c, s) = self.turns[k * (SIZE / 2 / half)];
                    let turned = (h.0 * c - h.1 * s, h.0 * s + h.1 * c);
                    *h = (l.0 - turned.0, l.1 - turned.1);
                    *l = (l.0 + turned.0, l.1 + turned.1);
                }
            }
            half *= 2;
        }
    }
}

/// Before the beginning and behind the end the sound runs backwards.
fn mirrored(sound: &[f32], at: isize) -> f32 {
    let last = sound.len() as isize - 1;
    let at = if at < 0 { -at } else if at > last { 2 * last - at } else { at };
    usize::try_from(at).ok().and_then(|at| sound.get(at)).copied().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_strongest_in_its_band_in_every_frame() {
        let tone: Vec<f32> = (0..8_000).map(|n| (2.0 * PI * 1_000.0 * n as f32 / 16_000.0).sin()).collect();
        let bands = Spectrum::new().bands(&tone);
        assert_eq!(bands.len(), BANDS * 50);
        let step = (1127.0f64 * (1.0f64 + 10.0).ln()) / 129.0;
        let want = ((1127.0 * (1.0f64 + 1_000.0 / 700.0).ln()) / step).round() as usize - 1;
        for frame in 0..50 {
            let best = (0..BANDS).max_by(|a, b| bands[a * 50 + frame].total_cmp(&bands[b * 50 + frame])).unwrap();
            assert!(best.abs_diff(want) <= 1, "frame {frame}: band {best}, not {want}");
        }
    }

    #[test]
    fn two_spectra_in_one_transform_do_not_mix() {
        // Silence, then a click: only the frames that see the click may differ from silence.
        let mut click = vec![0.0; 3_200];
        click[1_610] = 1.0;
        let bands = Spectrum::new().bands(&click);
        let quiet = (1e-7f32.ln() + 4.5) / 5.0;
        for frame in 0..20 {
            let sees = (9..=11).contains(&frame);
            let loudest = (0..BANDS).map(|b| bands[b * 20 + frame]).fold(f32::MIN, f32::max);
            assert_eq!(loudest > quiet + 0.1, sees, "frame {frame}: {loudest}");
        }
    }
}
