//! What the model looks at: 128 bands of the spectrum, fifty times a second, at 22,050 Hz. Every number here is the one
//! the model was taught with; a test compares the outcome with that of the original.
use crate::fft::Fft;

pub(crate) const BANDS: usize = 128;
pub(crate) const RATE: f64 = 22_050.0;
/// Samples from one spectrum to the next.
const HOP: usize = 441;
const SIZE: usize = 1024;
const LOWEST: f64 = 30.0;
const HIGHEST: f64 = 11_000.0;

/// The bands of each moment, lowest first, one moment after the other.
pub(crate) fn spectrum(samples: &[f64]) -> Vec<f32> {
    if samples.len() <= SIZE / 2 { return Vec::new(); }
    // Before the beginning and behind the end the sound runs backwards.
    let edge = SIZE / 2;
    let mut sound: Vec<f64> = samples[1..=edge].iter().rev().copied().collect();
    sound.extend_from_slice(samples);
    sound.extend(samples[samples.len() - 1 - edge..samples.len() - 1].iter().rev());
    let bands = bands();
    let mut fft = Fft::new(SIZE as f64);
    let mut power = Vec::new();
    let mut out = Vec::with_capacity((samples.len() / HOP + 1) * BANDS);
    for middle in (0..=samples.len()).step_by(HOP) {
        fft.power(&sound, middle + edge, &mut power);
        out.extend(bands.iter().map(|(first, weights)| {
            let sum: f64 = weights.iter().zip(&power[*first..]).map(|(w, p)| w * p.sqrt()).sum();
            (1000.0 * sum / (SIZE as f64).sqrt()).ln_1p() as f32
        }));
    }
    out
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
}
