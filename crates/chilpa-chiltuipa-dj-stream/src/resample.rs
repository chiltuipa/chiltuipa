//! Sample-rate conversion with exact rational integer phase and a Kaiser-windowed sinc FIR.
//!
//! When `in_rate == out_rate`, samples pass through untouched (bit-for-bit identical).
//! For different rates (44.1 kHz <-> 48 kHz, 96 kHz <-> 44.1 kHz, etc.), the integer
//! ratio `L / M = out_rate / in_rate` keeps phase drift strictly zero over arbitrarily
//! long streams, and the initial group delay (`HALF_TAPS`) is trimmed so cue timestamps
//! stay aligned with the input.
use core::f64::consts::PI;

/// Number of input samples spanned by one filter application (even, symmetric FIR).
const TAPS: usize = 64;
const HALF_TAPS: usize = TAPS / 2;
/// Kaiser window shape parameter (~90 dB stopband rejection).
const BETA: f64 = 9.0;
/// Maximum precomputed phase table entries; larger ratios compute the sinc phase directly.
const MAX_TABLE_PHASES: usize = 512;

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

/// Modified Bessel function of the first kind, order 0 (`I0(x)`).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    let half_x_sq = 0.25 * x * x;
    for k in 1..40 {
        term *= half_x_sq / (f64::from(k) * f64::from(k));
        sum += term;
        if term < sum * 1e-16 {
            break;
        }
    }
    sum
}

/// Evaluates the normalized Kaiser-windowed sinc kernel for fractional offset `frac` in `[0, 1)`.
fn compute_kernel(frac: f64, cutoff: f64, i0_beta: f64, out: &mut [f64; TAPS]) {
    let mut sum = 0.0_f64;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 - (HALF_TAPS as f64 - 1.0) - frac;
        let win_arg = (i as f64 + 0.5 - frac) / (TAPS as f64) * 2.0 - 1.0;
        let w = if win_arg.abs() < 1.0 {
            bessel_i0(BETA * (1.0 - win_arg * win_arg).sqrt()) / i0_beta
        } else {
            0.0
        };
        let x = 2.0 * cutoff * t;
        let sinc = if x.abs() < 1e-12 {
            1.0
        } else {
            (PI * x).sin() / (PI * x)
        };
        let coeff = 2.0 * cutoff * sinc * w;
        *slot = coeff;
        sum += coeff;
    }
    // Normalize DC gain to exactly 1.0 for every phase to eliminate passband ripple/gain offset.
    if sum > 0.0 {
        let inv = 1.0 / sum;
        for slot in out.iter_mut() {
            *slot *= inv;
        }
    }
}

/// Streaming polyphase windowed-sinc resampler.
pub struct Resampler {
    in_rate: u32,
    out_rate: u32,
    channels: usize,
    /// Exact rational step: each output frame advances input position by `step_num / step_den`.
    step_num: u64,
    step_den: u64,
    /// Current fractional phase numerator in `0..step_den`.
    phase_num: u64,
    cutoff: f64,
    i0_beta: f64,
    /// Precomputed phase kernels when `step_den <= MAX_TABLE_PHASES`.
    table: Option<Vec<[f64; TAPS]>>,
    /// Sliding interleaved history of input frames, holding at least `TAPS` frames once primed.
    history: Vec<f64>,
    /// Index (in frames) of the current kernel start within `history`.
    hist_pos: usize,
    /// Whether initial zero-padding for group delay alignment has been inserted.
    primed: bool,
    /// Total output frames produced (before/after tail flush).
    emitted: u64,
    /// Input frames consumed so far (excluding priming zeros).
    consumed: u64,
}

impl Resampler {
    /// Creates a resampler converting interleaved `channels` from `in_rate` to `out_rate`.
    pub fn new(in_rate: u32, out_rate: u32, channels: usize) -> Self {
        let g = gcd(u64::from(in_rate), u64::from(out_rate));
        let step_num = u64::from(in_rate) / g;
        let step_den = u64::from(out_rate) / g;
        let ratio = f64::from(out_rate) / f64::from(in_rate);
        // Slightly below Nyquist of the lower rate to leave a clean transition band.
        let cutoff = if ratio < 1.0 { 0.455 * ratio } else { 0.455 };
        let i0_beta = bessel_i0(BETA);
        let table = if in_rate != out_rate && (step_den as usize) <= MAX_TABLE_PHASES {
            let mut tbl = Vec::with_capacity(step_den as usize);
            for p in 0..step_den {
                let mut k = [0.0_f64; TAPS];
                compute_kernel(p as f64 / step_den as f64, cutoff, i0_beta, &mut k);
                tbl.push(k);
            }
            Some(tbl)
        } else {
            None
        };
        Self {
            in_rate,
            out_rate,
            channels,
            step_num,
            step_den,
            phase_num: 0,
            cutoff,
            i0_beta,
            table,
            history: Vec::new(),
            hist_pos: 0,
            primed: false,
            emitted: 0,
            consumed: 0,
        }
    }

    /// True when no conversion is needed and samples pass through bit-for-bit.
    pub fn is_bypass(&self) -> bool { self.in_rate == self.out_rate }

    /// Feeds interleaved input frames and appends resampled interleaved frames to `out`.
    pub fn process(&mut self, input: &[f64], out: &mut Vec<f64>) {
        if self.is_bypass() {
            out.extend_from_slice(input);
            self.consumed += (input.len() / self.channels) as u64;
            self.emitted += (input.len() / self.channels) as u64;
            return;
        }
        let ch = self.channels;
        if !self.primed {
            // Insert HALF_TAPS - 1 leading zeros so output frame 0 aligns with input frame 0.
            self.history.resize((HALF_TAPS - 1) * ch, 0.0);
            self.primed = true;
        }
        let in_frames = input.len() / ch;
        self.consumed += in_frames as u64;
        self.history.extend_from_slice(&input[..in_frames * ch]);
        self.drain(out);
    }

    /// Flushes the tail corresponding to the remaining input frames and trims to exact output length.
    pub fn flush(&mut self, out: &mut Vec<f64>) {
        if self.is_bypass() {
            return;
        }
        if !self.primed {
            return;
        }
        let ch = self.channels;
        let expected = ((self.consumed as u128 * u128::from(self.out_rate))
            + u128::from(self.in_rate) / 2)
            / u128::from(self.in_rate);
        let max_keep = expected.saturating_sub(u128::from(self.emitted)) as usize;
        let pad_frames = HALF_TAPS + 2;
        self.history.resize(self.history.len() + pad_frames * ch, 0.0);
        let before = out.len();
        self.drain(out);
        let produced_now = (out.len() - before) / ch;
        if produced_now > max_keep {
            // Trim excess tail frames added only by padding.
            out.truncate(before + max_keep * ch);
            self.emitted -= (produced_now - max_keep) as u64;
        }
    }

    /// Resets filter history for a new song (keeping precomputed tables).
    pub fn reset(&mut self) {
        self.phase_num = 0;
        self.history.clear();
        self.hist_pos = 0;
        self.primed = false;
        self.emitted = 0;
        self.consumed = 0;
    }

    fn drain(&mut self, out: &mut Vec<f64>) {
        let ch = self.channels;
        let mut scratch = [0.0_f64; TAPS];
        let total_frames = self.history.len() / ch;
        let est = ((total_frames.saturating_sub(self.hist_pos)) as u128 * u128::from(self.out_rate))
            / u128::from(self.in_rate).max(1);
        out.reserve(est as usize * ch);

        while self.hist_pos + TAPS <= total_frames {
            let kernel = if let Some(tbl) = &self.table {
                &tbl[self.phase_num as usize]
            } else {
                compute_kernel(self.phase_num as f64 / self.step_den as f64, self.cutoff, self.i0_beta, &mut scratch);
                &scratch
            };
            let base = self.hist_pos * ch;
            for c in 0..ch {
                let mut acc = 0.0_f64;
                for (t, &coeff) in kernel.iter().enumerate() {
                    acc += self.history[base + t * ch + c] * coeff;
                }
                out.push(acc);
            }
            self.emitted += 1;
            let next_phase = self.phase_num + self.step_num;
            self.hist_pos += (next_phase / self.step_den) as usize;
            self.phase_num = next_phase % self.step_den;
        }
        // Compact consumed history to keep memory strictly bounded.
        if self.hist_pos > 256 {
            let drop = self.hist_pos * ch;
            self.history.drain(0..drop);
            self.hist_pos = 0;
        }
    }
}
