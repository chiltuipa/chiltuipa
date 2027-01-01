//! From any sample rate to the one of the model.
use std::f64::consts::PI;

/// Zero crossings of the filter on each side, and how finely it is written down between two of them.
const REACH: usize = 24;
const FINE: usize = 512;
/// Where the filter ends, as a share of the highest frequency that both rates hold.
const EDGE: f64 = 0.95;

/// The samples at `to` Hz: a sinc under a Hann window. Outside the samples is silence.
pub(crate) fn resample(samples: &[f64], from: f64, to: f64) -> Vec<f64> {
    if from == to { return samples.to_vec(); }
    let narrow = (to / from).min(1.0) * EDGE;
    let filter: Vec<f64> = (0..=REACH * FINE + 1).map(|i| {
        let x = i as f64 / FINE as f64;
        let sinc = if i == 0 { 1.0 } else { (PI * x).sin() / (PI * x) };
        let window = if x < REACH as f64 { 0.5 + 0.5 * (PI * x / REACH as f64).cos() } else { 0.0 };
        narrow * sinc * window
    }).collect();
    let reach = REACH as f64 / narrow;
    (0..(samples.len() as f64 * to / from).ceil() as usize).map(|i| {
        let at = i as f64 * from / to;
        let (first, last) = ((at - reach).ceil().max(0.0) as usize, ((at + reach).floor() as usize + 1).min(samples.len()));
        (first..last).map(|k| {
            let x = (k as f64 - at).abs() * narrow * FINE as f64;
            let (whole, part) = (x as usize, x.fract());
            samples[k] * (filter[whole] * (1.0 - part) + filter[whole + 1] * part)
        }).sum()
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_stays_what_it_is_and_what_is_too_high_goes() {
        for from in [8_000.0f64, 44_100.0, 48_000.0, 96_000.0] {
            let tone = |hz: f64, rate: f64| (0..rate as usize / 4).map(|i| (2.0 * PI * hz * i as f64 / rate).sin()).collect::<Vec<_>>();
            let (made, want) = (resample(&tone(1_000.0, from), from, 22_050.0), tone(1_000.0, 22_050.0));
            assert!(made.len().abs_diff(want.len()) <= 1, "{from}: {} and {}", made.len(), want.len());
            for i in 500..want.len() - 500 { assert!((made[i] - want[i]).abs() < 1e-3, "{from}, {i}: {} and {}", made[i], want[i]); }
            if from > 30_000.0 { assert!(resample(&tone(13_000.0, from), from, 22_050.0)[500..5_000].iter().all(|s| s.abs() < 1e-3), "{from}"); }
        }
    }
}
