//! What the model looks at: 128 bands of the spectrum, fifty times a second, at 22,050 Hz. Every number here is the one
//! the model was taught with; a test compares the outcome with that of the original.
use crate::fft::Fft;

pub(crate) const BANDS: usize = 128;
pub(crate) const RATE: f64 = 22_050.0;
/// Samples from one spectrum to the next.
pub(crate) const HOP: usize = 441;
pub(crate) const SIZE: usize = 1024;
const LOWEST: f64 = 30.0;
const HIGHEST: f64 = 11_000.0;

/// Precomputed Slaney mel filterbank and FFT scratch, reused across chunks.
pub(crate) struct MelFilter {
    bands: Vec<(usize, Vec<f64>)>,
}

impl MelFilter {
    pub(crate) fn new() -> Self {
        Self { bands: bands() }
    }

    /// Computes mel spectrum for moments `[m_start, m_end)` given the full resampled length `total_len`
    /// and a loader `load(start, end) -> Vec<f64>` returning samples clamped to `[0, total_len)`.
    /// Mirrors audio backwards at song boundaries identically to the full `spectrum` helper in tests.
    pub(crate) fn spectrum_chunk(
        &self,
        total_len: usize,
        m_start: usize,
        m_end: usize,
        mut load: impl FnMut(usize, usize) -> Vec<f64>,
    ) -> Vec<f32> {
        if total_len <= SIZE / 2 || m_end <= m_start {
            return Vec::new();
        }
        let edge = SIZE / 2;
        let v_start = m_start as isize * HOP as isize - edge as isize;
        let v_end = (m_end - 1) as isize * HOP as isize + edge as isize + 1;
        // Compute the underlying sample indices needed, accounting for boundary reflection.
        let need_lo = if v_start < 0 {
            0usize
        } else {
            (v_start as usize).min(total_len.saturating_sub(1))
        };
        let mut need_hi = if v_end > total_len as isize {
            total_len
        } else {
            (v_end.max(0) as usize).min(total_len)
        };
        if v_start < 0 {
            let max_mirror = (-v_start) as usize;
            need_hi = need_hi.max((max_mirror + 1).min(total_len));
        }
        let mut real_lo = need_lo;
        if v_end > total_len as isize {
            let last_idx = v_end - 1;
            let min_mirror = 2 * (total_len as isize - 1) - last_idx;
            if min_mirror >= 0 {
                real_lo = real_lo.min(min_mirror as usize);
            }
        }
        let real = load(real_lo, need_hi);
        let at = |idx: isize| -> f64 {
            let mapped = if idx < 0 {
                (-idx) as usize
            } else if idx >= total_len as isize {
                (2 * (total_len as isize - 1) - idx) as usize
            } else {
                idx as usize
            };
            real[mapped - real_lo]
        };
        let buf_len = (v_end - v_start) as usize;
        let sound: Vec<f64> = (0..buf_len).map(|i| at(v_start + i as isize)).collect();
        let mut fft = Fft::new(SIZE as f64);
        let mut power = Vec::new();
        let scale = 1000.0 / (SIZE as f64).sqrt();
        let count = m_end - m_start;
        let mut out = Vec::with_capacity(count * BANDS);
        for m in 0..count {
            let middle = m * HOP + edge;
            fft.power_f64(&sound, middle, &mut power);
            for (first, weights) in &self.bands {
                let sum: f64 = weights.iter().zip(&power[*first..]).map(|(w, p)| w * p.sqrt()).sum();
                out.push((scale * sum).ln_1p() as f32);
            }
        }
        out
    }
}

/// The bands of each moment, lowest first, one moment after the other.
#[cfg(test)]
pub(crate) fn spectrum(samples: &[f64]) -> Vec<f32> {
    if samples.len() <= SIZE / 2 { return Vec::new(); }
    let filter = MelFilter::new();
    let count = samples.len() / HOP + 1;
    filter.spectrum_chunk(samples.len(), 0, count, |lo, hi| samples[lo..hi].to_vec())
}

/// For each band the first frequency and the weights from there on: triangles, even to the ear.
fn bands() -> Vec<(usize, Vec<f64>)> {
    // Slaney's scale: even up to 1000 Hz, and from there on even steps in pitch.
    let step = 6.4f64.ln() / 27.0;
    let to_ear = |hz: f64| if hz < 1000.0 { hz * 3.0 / 200.0 } else { 15.0 + (hz / 1000.0).ln() / step };
    let to_hz = |ear: f64| if ear < 15.0 { ear * 200.0 / 3.0 } else { 1000.0 * ((ear - 15.0) * step).exp() };
    let (low, high) = (to_ear(LOWEST), to_ear(HIGHEST));
    let edge = |i: usize| to_hz(low + (high - low) * i as f64 / (BANDS + 1) as f64);
    (0..BANDS).map(|band| {
        let (left, middle, right) = (edge(band), edge(band + 1), edge(band + 2));
        let weight = |k: usize| {
            let hz = k as f64 * RATE / SIZE as f64;
            ((hz - left) / (middle - left)).min((right - hz) / (right - middle)).max(0.0)
        };
        let first = (0..=SIZE / 2).find(|k| weight(*k) > 0.0).unwrap_or(0);
        (first, (first..=SIZE / 2).map(weight).take_while(|w| *w > 0.0).collect())
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spectrum_has_the_numbers_of_the_original() {
        // Noise and a tone; the numbers are what the original program (torchaudio) makes of them in every 16th band.
        let mut x = 7u32;
        let wave: Vec<f64> = (0..HOP * 19).map(|n| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(0.2 * (f64::from(x as i32) / 2_147_483_648.0) as f32 + 0.3 * (n as f32 * 0.09).sin())
        }).collect();
        let made = spectrum(&wave);
        assert_eq!(made.len(), 20 * BANDS);
        for (moment, want) in [
            (0, [5.74673, 5.22295, 3.89404, 4.94263, 4.26402, 4.47613, 6.16235, 5.87441]),
            (7, [4.70883, 4.53382, 4.25912, 4.62294, 5.05823, 5.18734, 5.42261, 6.04785]),
            (19, [5.68605, 5.03229, 5.03349, 5.27385, 3.93955, 5.53985, 5.21364, 6.83797]),
        ] {
            for (k, want) in want.iter().enumerate() {
                let got = made[moment * BANDS + k * 16];
                assert!((got - want).abs() < 1e-4, "moment {moment}, band {}: {got}, the original has {want}", k * 16);
            }
        }
        assert!(spectrum(&wave[..SIZE / 2]).is_empty());
    }

    #[test]
    fn spectrum_chunk_in_pieces_matches_whole_including_both_ends() {
        let filter = MelFilter::new();
        for len in [SIZE / 2 + 1, HOP * 45 + 17] {
            let mut x = 19u32;
            let wave: Vec<f64> = (0..len).map(|n| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                0.25 * (f64::from(x as i32) / 2_147_483_648.0) + 0.35 * (n as f64 * 0.07).sin()
            }).collect();
            let whole: Vec<u32> = spectrum(&wave).into_iter().map(f32::to_bits).collect();
            let moments = len / HOP + 1;
            let cuts: Vec<usize> = if moments <= 2 {
                vec![0, 1, moments]
            } else {
                vec![0, 1, 5, moments - 2, moments - 1, moments]
            };
            let mut joined = Vec::with_capacity(whole.len());
            for w in cuts.windows(2) {
                let chunk = filter.spectrum_chunk(len, w[0], w[1], |lo, hi| {
                    assert!(lo <= hi && hi <= len, "len={len} load({lo}, {hi}) out of bounds");
                    wave[lo..hi].to_vec()
                });
                joined.extend(chunk.into_iter().map(f32::to_bits));
            }
            assert_eq!(joined, whole, "len={len}");
        }
    }
}
