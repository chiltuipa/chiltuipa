//! From any sample rate to the one of the model.
use std::f64::consts::PI;

/// Zero crossings of the filter on each side, and how finely it is written down between two of them.
const REACH: usize = 24;
const FINE: usize = 512;
/// Where the filter ends, as a share of the highest frequency that both rates hold.
const EDGE: f64 = 0.95;

/// Total output length when resampling `in_len` samples from `from` Hz to `to` Hz.
pub(crate) fn output_len(in_len: usize, from: f64, to: f64) -> usize {
    if from == to { in_len } else { (in_len as f64 * to / from).ceil() as usize }
}

/// Resamples output range `[out_start, out_end)` from `samples` (`f32`) at `from` Hz to `to` Hz.
/// Outside the samples is silence. Uses a precomputed polyphase FIR table for common rational
/// ratios (44.1 kHz, 48 kHz, 96 kHz, etc.) so inner loops vectorize cleanly, and parallelizes
/// across up to `threads` OS threads with bit-for-bit deterministic output.
pub(crate) fn resample_range(
    samples: &[f32],
    from: f64,
    to: f64,
    out_start: usize,
    out_end: usize,
    threads: usize,
) -> Vec<f64> {
    let out_end = out_end.max(out_start);
    let len = out_end - out_start;
    if len == 0 {
        return Vec::new();
    }
    if from == to {
        return (out_start..out_end)
            .map(|i| samples.get(i).map_or(0.0, |&s| f64::from(s)))
            .collect();
    }
    let narrow = (to / from).min(1.0) * EDGE;
    let reach = REACH as f64 / narrow;
    // Try an exact polyphase table when `from` and `to` are integers with a small reduced output ratio.
    let poly = if from.fract() == 0.0 && to.fract() == 0.0 && from > 0.0 && to > 0.0 {
        let (fi, ti) = (from as u64, to as u64);
        let g = gcd(fi, ti);
        let (p_in, p_out) = (fi / g, ti / g);
        if p_out <= 512 {
            Some(Polyphase::new(p_in as usize, p_out as usize, narrow, reach))
        } else {
            None
        }
    } else {
        None
    };

    let nthreads = threads.clamp(1, 16);
    if let Some(poly) = poly {
        let mut out = vec![0.0f64; len];
        if nthreads <= 1 || len < 16_384 {
            poly.run(samples, out_start, &mut out);
        } else {
            let chunk = len.div_ceil(nthreads);
            std::thread::scope(|scope| {
                for (t, dst) in out.chunks_mut(chunk).enumerate() {
                    let s = out_start + t * chunk;
                    let poly = &poly;
                    crate::spawn(scope, move || poly.run(samples, s, dst));
                }
            });
        }
        return out;
    }

    let filter: Vec<f64> = (0..=REACH * FINE + 1).map(|i| {
        let x = i as f64 / FINE as f64;
        let sinc = if i == 0 { 1.0 } else { (PI * x).sin() / (PI * x) };
        let window = if x < REACH as f64 { 0.5 + 0.5 * (PI * x / REACH as f64).cos() } else { 0.0 };
        narrow * sinc * window
    }).collect();
    let eval_chunk = |s: usize, dst: &mut [f64]| {
        for (j, slot) in dst.iter_mut().enumerate() {
            let at = (s + j) as f64 * from / to;
            let (first, last) = ((at - reach).ceil().max(0.0) as usize, ((at + reach).floor() as usize + 1).min(samples.len()));
            let mut acc = 0.0f64;
            for (k, &samp) in samples[first..last].iter().enumerate() {
                let x = ((first + k) as f64 - at).abs() * narrow * FINE as f64;
                let (whole, part) = (x as usize, x.fract());
                acc += f64::from(samp) * (filter[whole] * (1.0 - part) + filter[whole + 1] * part);
            }
            *slot = acc;
        }
    };
    let mut out = vec![0.0f64; len];
    if nthreads <= 1 || len < 16_384 {
        eval_chunk(out_start, &mut out);
    } else {
        let chunk = len.div_ceil(nthreads);
        std::thread::scope(|scope| {
            for (t, dst) in out.chunks_mut(chunk).enumerate() {
                let s = out_start + t * chunk;
                crate::spawn(scope, move || eval_chunk(s, dst));
            }
        });
    }
    out
}

/// The samples at `to` Hz: a sinc under a Hann window. Outside the samples is silence.
#[cfg(test)]
pub(crate) fn resample(samples: &[f64], from: f64, to: f64) -> Vec<f64> {
    let f32s: Vec<f32> = samples.iter().map(|&x| x as f32).collect();
    resample_range(&f32s, from, to, 0, output_len(samples.len(), from, to), 1)
}

struct Polyphase {
    p_in: usize,
    p_out: usize,
    /// Offset subtracted from `q = (i * p_in) / p_out` for tap 0.
    half: isize,
    taps: usize,
    /// Flat `[p_out][taps]` filter weights stored in `f32` for fast SIMD dot products.
    weights: Vec<f32>,
}

impl Polyphase {
    fn new(p_in: usize, p_out: usize, narrow: f64, reach: f64) -> Self {
        let half = reach.ceil() as isize;
        let taps = (2 * half + 1) as usize;
        let mut weights = vec![0.0f32; p_out * taps];
        for r in 0..p_out {
            let frac = r as f64 / p_out as f64;
            let row = &mut weights[r * taps..(r + 1) * taps];
            for (t, w) in row.iter_mut().enumerate() {
                let dist = (t as isize - half) as f64 - frac;
                let x = dist.abs() * narrow;
                let sinc = if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) };
                let window = if x < REACH as f64 { 0.5 + 0.5 * (PI * x / REACH as f64).cos() } else { 0.0 };
                *w = (narrow * sinc * window) as f32;
            }
        }
        Self { p_in, p_out, half, taps, weights }
    }

    fn run(&self, samples: &[f32], out_start: usize, out: &mut [f64]) {
        let slen = samples.len();
        let (p_in, p_out, half, taps) = (self.p_in, self.p_out, self.half, self.taps);
        let num = out_start as u128 * p_in as u128;
        let mut q = (num / p_out as u128) as usize;
        let mut r = (num % p_out as u128) as usize;
        for slot in out.iter_mut() {
            let w = &self.weights[r * taps..(r + 1) * taps];
            let base = q as isize - half;
            let sum = if base >= 0 && (base as usize) + taps <= slen {
                let s = &samples[base as usize..base as usize + taps];
                dot_f32(s, w)
            } else {
                let mut acc = 0.0f32;
                for (t, &wt) in w.iter().enumerate() {
                    let idx = base + t as isize;
                    if idx >= 0 && (idx as usize) < slen {
                        acc += samples[idx as usize] * wt;
                    }
                }
                acc
            };
            *slot = f64::from(sum);
            r += p_in;
            if r >= p_out {
                let adv = r / p_out;
                q += adv;
                r -= adv * p_out;
            }
        }
    }
}

/// 8-lane dot product so LLVM emits SIMD (SSE/AVX/NEON) cleanly.
#[inline]
fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let (ac, ar) = a.as_chunks::<8>();
    let (bc, br) = b.as_chunks::<8>();
    for (x, y) in ac.iter().zip(bc) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    let mut sum = (acc[0] + acc[1]) + (acc[2] + acc[3]) + (acc[4] + acc[5]) + (acc[6] + acc[7]);
    for (&x, &y) in ar.iter().zip(br) {
        sum += x * y;
    }
    sum
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_stays_what_it_is_and_what_is_too_high_goes() {
        // 44_101 Hz exercises the fallback sinc filter (reduced ratio denominator > 512).
        for from in [8_000.0f64, 44_100.0, 44_101.0, 48_000.0, 96_000.0] {
            let tone = |hz: f64, rate: f64| (0..rate as usize / 4).map(|i| (2.0 * PI * hz * i as f64 / rate).sin()).collect::<Vec<_>>();
            let (made, want) = (resample(&tone(1_000.0, from), from, 22_050.0), tone(1_000.0, 22_050.0));
            assert!(made.len().abs_diff(want.len()) <= 1, "{from}: {} and {}", made.len(), want.len());
            for i in 500..want.len() - 500 { assert!((made[i] - want[i]).abs() < 1e-3, "{from}, {i}: {} and {}", made[i], want[i]); }
            if from > 30_000.0 { assert!(resample(&tone(13_000.0, from), from, 22_050.0)[500..5_000].iter().all(|s| s.abs() < 1e-3), "{from}"); }
        }
    }

    #[test]
    fn resample_range_in_pieces_and_threads_matches_whole() {
        let to = 22_050.0;
        // Table rate (48_000 -> 22_050, ratio 320/147) and fallback rate (44_101 -> 22_050, gcd 1).
        for from in [48_000.0f64, 44_101.0] {
            let mut x = 11u32;
            let samples: Vec<f32> = (0..from as usize).map(|n| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                0.2 * (x as i32 as f32 / 2_147_483_648.0) + 0.3 * (2.0 * PI * 440.0 * n as f64 / from).sin() as f32
            }).collect();
            let total = output_len(samples.len(), from, to);
            assert!(total > 16_384, "need > 16_384 output samples to exercise parallel resampling");
            let whole_1 = resample_range(&samples, from, to, 0, total, 1);
            let whole_4 = resample_range(&samples, from, to, 0, total, 4);
            let whole_bits: Vec<u64> = whole_1.iter().copied().map(f64::to_bits).collect();
            assert_eq!(whole_4.iter().copied().map(f64::to_bits).collect::<Vec<_>>(), whole_bits, "from={from} 1 vs 4 threads");
            assert!(resample_range(&samples, from, to, 50, 50, 1).is_empty());
            assert!(resample_range(&samples, from, to, 60, 50, 4).is_empty());
            let cuts = [0usize, 1, 777, 17_385, total];
            for threads in [1, 4] {
                let mut joined = Vec::with_capacity(total);
                for w in cuts.windows(2) {
                    joined.extend(resample_range(&samples, from, to, w[0], w[1], threads));
                }
                assert_eq!(joined.iter().copied().map(f64::to_bits).collect::<Vec<_>>(), whole_bits, "from={from} pieces threads={threads}");
            }
        }
    }
}
