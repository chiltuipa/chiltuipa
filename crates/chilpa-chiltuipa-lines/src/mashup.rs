//! Mashup matching: how well a lifted vocal line fits over a stretch of the next song, bar by bar.
//!
//! Adapted from ClubCraft (`crates/analysis/src/mashup.rs`, <https://github.com/beneaze/ClubCraft>),
//! copyright (c) 2026 The ClubCraft contributors, licensed under MIT OR Apache-2.0.
//!
//! Changes from ClubCraft:
//! - Accepts two separated parts (`vocal`, `music`) via [`crate::sound::TwoStems`] instead of four Demucs stems:
//!   bass chroma (30–260 Hz) and bass RMS are extracted from `music` below 260 Hz, and melody
//!   chroma (260–4000 Hz) plus vocal-band masking (300–3400 Hz) from `music` above 260 Hz.
//! - Suppresses bass-band weight on percussive kick-drum frames (sudden low-band energy jumps) and
//!   lowers default bass chroma weight from 0.45 to 0.30 so kicks in 2-stem `music` do not swamp
//!   the bass root notes.
//! - Decides for each bar and band whether the music has notes at all, so that silence and drums
//!   do not count as harmony (kick, snare and hats share the bands of bass and melody here).
//! - Follows `#445` section 1 rule 17 and `#518`: key shift is restricted to `-1`, `0`, or `+1`
//!   semitone; tempo change is free up to 5 %, allowed with cost up to 6 %, and rejected above 6 %
//!   when both tempos are known with certainty.
//! - Handles missing or doubtful beats (falls back to 2-second stretches, never crashes).
//! - Removes `to_bytes`/`from_bytes` and structure-model `BarLabels` (no files or extra models).

use crate::dsp;
use crate::grid::BeatTrack;
use crate::sound::PreparedStems;
use crate::vocals::{smoothstep, VocalMap};
use core::ops::Range;

/// Bumped when the features change.
pub const FEATURE_VERSION: u32 = 2;
/// Default bass chroma weight against the rest of the music stem (lowered from ClubCraft's 0.45
/// because kick drums share the 30–260 Hz band in two-stem separation).
pub const TWO_STEM_BASS_WEIGHT: f32 = 0.30;

/// Tempo change without cost (`±5 %`), within the limit below.
pub const TEMPO_FREE: f64 = 0.05;
/// Maximum tempo change limit when carrying a voice over (`±6 %`, `#445` section 1 rule 17).
pub const TEMPO_TOLERANCE: f64 = 0.06;
/// Maximum key shift in semitones (`±1`, `#518`).
pub const KEY_RANGE_MAX: i32 = 1;

const SILENT_DB: f32 = -90.0;
/// Below this level (dBFS) a band counts as silent and has no notes.
const NO_NOTES_DB: f32 = -50.0;
/// The same level as a mean square.
const NO_NOTES_POWER: f32 = 1.0e-5;
/// A spectral bin belongs to a note when its power is this many times what two thirds of the bins
/// around it stay below.
const NOTE_PEAK: f32 = 8.0;
/// A semitone stands out when its power is this many times the median of the 13 around it.
const NOTE_SEMITONE: f32 = 1.5;
/// Share of a frame's power that such bins must hold. In made-up signals melodies and plain chords
/// measure 0.8 to 1.0, very dense chords 0.65 to 0.8, noise and drum hits up to 0.3, and one sampled
/// hi-hat repeated 16 times a second up to 0.5.
const NOTE_POWER_SHARE: f32 = 0.65;
/// Share of a bar's frames that must hold notes.
const NOTE_FRAME_SHARE: f32 = 0.20;
/// Share of a bar in which the bass must hold its level. The tail of a kick can be as narrow as a
/// bass note, but it falls (0 to 0.03 against 0.12 and more for short bass notes). A kick that booms
/// for a second counts as a bass note.
const BASS_HELD_SHARE: f32 = 0.10;
/// Largest level change (dB) within 80 ms that still counts as held.
const BASS_HELD_DB: f32 = 4.5;

/// Features of one bar (ClubCraft `BarFeatures`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BarFeatures {
    /// L1-normalised, log-compressed chroma (C = 0).
    pub vocal: [f32; 12],
    pub bass: [f32; 12],
    pub other: [f32; 12],
    /// RMS levels (dBFS).
    pub vocal_db: f32,
    pub bass_db: f32,
    pub other_db: f32,
    /// Estimated from full-music energy when no dedicated drum stem exists.
    pub drums_db: f32,
    /// Level of the music stem in the vocal band (300–3400 Hz).
    pub other_vband_db: f32,
    /// True when the bass band holds notes, not only kicks or silence.
    pub bass_notes: bool,
    /// True when the band above the bass holds notes, not only drums or silence.
    pub other_notes: bool,
}

/// Per-bar features of a stretch (ClubCraft `MashupFeatures`, trimmed to 2-stem data).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MashupFeatures {
    pub version: u32,
    pub bpm: f64,
    pub downbeat: f64,
    pub beats_per_bar: u32,
    pub first_bar: i32,
    pub gain_db: f32,
    pub bars: Vec<BarFeatures>,
    pub has_beats: bool,
    pub beat_certainty: f64,
    pub vocal_map: Option<VocalMap>,
}

impl MashupFeatures {
    pub fn bar(&self, bar: i32) -> Option<&BarFeatures> {
        bar.checked_sub(self.first_bar)
            .and_then(|d| usize::try_from(d).ok())
            .and_then(|j| self.bars.get(j))
    }

    pub fn last_bar(&self) -> i32 {
        self.first_bar.saturating_add(self.bars.len() as i32)
    }

    /// Computes per-bar chroma and level features from two separated stems and a [`BeatTrack`].
    pub(crate) fn compute(prep: &PreparedStems, beats: &BeatTrack, gain_db: f32) -> Self {
        let first_bar = beats.bar_at(0.0).ceil() as i32;
        let last_bar = beats.bar_at(prep.duration).floor() as i32;
        let n_bars = last_bar.saturating_sub(first_bar).clamp(0, 10_000) as usize;
        // Include a single whole-stretch bar when the clip is shorter than one bar.
        let (first_bar, n_bars) = if n_bars == 0 && prep.duration > 0.0 {
            (0, 1)
        } else {
            (first_bar, n_bars)
        };
        let n_fft = dsp::fft_size_for(prep.rate, 371.5, 16_384);
        let hop = (n_fft / 4).max(1);
        let bar_of_time = |t: f64| -> Option<usize> {
            let b = beats.bar_at(t).floor() as i32 - first_bar;
            if b >= 0 && (b as usize) < n_bars {
                Some(b as usize)
            } else if n_bars == 1 && first_bar == 0 {
                Some(0)
            } else {
                None
            }
        };

        let vocal_cf = chroma_frames(&prep.vocal, prep.rate, n_fft, hop, 100.0, 2000.0, None);
        let bass_cf = chroma_frames(&prep.music, prep.rate, n_fft, hop, 30.0, 260.0, None);
        let other_cf = chroma_frames(
            &prep.music,
            prep.rate,
            n_fft,
            hop,
            260.0,
            4000.0,
            Some((300.0, 3400.0)),
        );

        let vocal = aggregate_chroma(&vocal_cf, n_bars, hop, prep.rate, bar_of_time, None);
        // Down-weight bass frames whose energy jumps sharply (transient kick hits).
        let bass_energy: Vec<f32> = bass_cf.iter().map(|(c, _)| c.iter().map(|x| x * x).sum()).collect();
        let bass_weights = kick_suppress_weights(&bass_energy);
        let bass = aggregate_chroma(&bass_cf, n_bars, hop, prep.rate, bar_of_time, Some(&bass_weights));
        let other = aggregate_chroma(&other_cf, n_bars, hop, prep.rate, bar_of_time, None);

        let mut vband_acc = vec![(0.0_f64, 0.0_f64); n_bars];
        for (i, &(_, (eb, et))) in other_cf.iter().enumerate() {
            if let Some(b) = bar_of_time((i * hop) as f64 / prep.rate) {
                vband_acc[b].0 += f64::from(eb);
                vband_acc[b].1 += f64::from(et);
            }
        }
        let vband_share: Vec<f64> = vband_acc
            .iter()
            .map(|(eb, et)| if *et > 0.0 { eb / et } else { 0.0 })
            .collect();

        let bass_sig = dsp::lr4(&prep.music, 260.0, prep.rate, false);
        let other_sig = dsp::lr4(&prep.music, 260.0, prep.rate, true);
        let bar_span = |j: usize| -> (f64, f64) {
            if n_bars == 1 && first_bar == 0 && prep.duration < beats.grid.bar_len() {
                (0.0, prep.duration)
            } else {
                (
                    beats.time_of_bar((first_bar + j as i32) as f64).max(0.0),
                    beats.time_of_bar((first_bar + j as i32 + 1) as f64).min(prep.duration),
                )
            }
        };
        let bar_rms = |sig: &[f32]| -> Vec<f32> {
            (0..n_bars)
                .map(|j| {
                    let (t0, t1) = bar_span(j);
                    let a = ((t0 * prep.rate) as usize).min(sig.len());
                    let b = ((t1 * prep.rate) as usize).min(sig.len());
                    if b <= a {
                        return SILENT_DB;
                    }
                    let s: f64 = sig[a..b].iter().map(|&x| f64::from(x) * f64::from(x)).sum();
                    db(s / (b - a) as f64)
                })
                .collect()
        };

        let vdb = bar_rms(&prep.vocal);
        let bdb = bar_rms(&bass_sig);
        let odb = bar_rms(&other_sig);
        let mdb = bar_rms(&prep.music);

        // Frames per bar: all, with bass notes, with higher notes.
        let mut note_acc = vec![(0_u32, 0_u32, 0_u32); n_bars];
        for (i, (low, high)) in note_frames(&prep.music, prep.rate, n_fft, hop).into_iter().enumerate() {
            if let Some(b) = bar_of_time((i * hop) as f64 / prep.rate) {
                note_acc[b].0 += 1;
                note_acc[b].1 += u32::from(low);
                note_acc[b].2 += u32::from(high);
            }
        }
        let enough = |hits: u32, all: u32| all > 0 && hits as f32 >= NOTE_FRAME_SHARE * all as f32;
        let level_step = ((0.02 * prep.rate).round() as usize).max(1);
        let bass_levels: Vec<f32> = bass_sig.chunks_exact(level_step).map(slice_db).collect();
        let bass_held = |j: usize| -> bool {
            let (t0, t1) = bar_span(j);
            let at = |t: f64| ((t * prep.rate) as usize / level_step).min(bass_levels.len());
            let (a, b) = (at(t0), at(t1));
            b > a && held_share(&bass_levels[a..b]) >= BASS_HELD_SHARE
        };

        let bars = (0..n_bars)
            .map(|j| BarFeatures {
                vocal: vocal[j],
                bass: bass[j],
                other: other[j],
                vocal_db: vdb[j],
                bass_db: bdb[j],
                other_db: odb[j],
                drums_db: mdb[j],
                other_vband_db: if vband_share[j] > 0.0 {
                    mdb[j] + db(vband_share[j])
                } else {
                    SILENT_DB
                },
                bass_notes: enough(note_acc[j].1, note_acc[j].0) && bass_held(j),
                other_notes: enough(note_acc[j].2, note_acc[j].0),
            })
            .collect();

        MashupFeatures {
            version: FEATURE_VERSION,
            bpm: beats.grid.bpm,
            downbeat: beats.grid.downbeat,
            beats_per_bar: beats.grid.beats_per_bar,
            first_bar,
            gain_db,
            bars,
            has_beats: beats.has_beats,
            beat_certainty: beats.certainty,
            vocal_map: None,
        }
    }
}

/// Suppresses frames where bass energy spikes abruptly above the local median (kick transients),
/// keeping sustained tonal bass notes at full weight.
fn kick_suppress_weights(energy: &[f32]) -> Vec<f32> {
    let n = energy.len();
    if n < 3 {
        return vec![1.0; n];
    }
    let mut out = Vec::with_capacity(n);
    let mut win = Vec::with_capacity(5);
    for i in 0..n {
        let a = i.saturating_sub(2);
        let b = (i + 3).min(n);
        win.clear();
        win.extend_from_slice(&energy[a..b]);
        let med = dsp::median_inplace(&mut win).max(1e-12);
        let ratio = energy[i] / med;
        // Gradual attenuation when a frame is > 2.2x louder than surrounding frames.
        let w = 1.0 - smoothstep((ratio - 2.2) / 3.0) * 0.75;
        out.push(w);
    }
    out
}

/// Bins of one semitone, and the wider range of bins it is compared with.
type NoteBand = (Range<usize>, Range<usize>);

fn note_bands(sr: f64, n_fft: usize, fmin: f64, fmax: f64) -> Vec<NoteBand> {
    let bin_hz = sr / n_fft as f64;
    let last = n_fft / 2;
    let bins = |lo: f64, hi: f64| -> Range<usize> {
        let a = ((lo / bin_hz).ceil().max(1.0) as usize).min(last);
        let b = ((hi / bin_hz).ceil().max(1.0) as usize).min(last);
        a..b.max(a)
    };
    let semitone = 2.0_f64.powf(1.0 / 12.0);
    let mut out = Vec::new();
    let mut lo = fmin;
    while lo < fmax {
        let mid = lo * semitone.sqrt();
        // Two semitones to each side, and wide enough at the bottom that a kick is no narrow peak.
        let reach = (mid * (semitone * semitone - 1.0)).max(30.0);
        let inner = bins(lo, (lo * semitone).min(fmax));
        if !inner.is_empty() {
            out.push((inner, bins(mid - reach, mid + reach)));
        }
        lo *= semitone;
    }
    out
}

/// True when most of the power in `bands` stands in narrow peaks, as notes do and drums do not.
///
/// A sampled drum repeated exactly is a comb of narrow peaks too, but one that fills all semitones
/// alike. `uneven` counts only semitones that stand out from the ones around them (for the band
/// above the bass; the bass has too few bins for it).
fn frame_has_notes(spec: &[dsp::Complex], bands: &[NoteBand], uneven: bool, buf: &mut Vec<f32>) -> bool {
    // Power in peaks and all power, per semitone.
    let mut sums: Vec<(f32, f32)> = Vec::with_capacity(bands.len());
    for (inner, around) in bands {
        let (Some(inner), Some(around)) = (spec.get(inner.clone()), spec.get(around.clone())) else {
            continue;
        };
        buf.clear();
        buf.extend(around.iter().map(|v| v.norm_sqr()));
        if buf.is_empty() {
            continue;
        }
        let at = buf.len() * 2 / 3;
        let limit = NOTE_PEAK * *buf.select_nth_unstable_by(at, |a, b| a.total_cmp(b)).1;
        let mut sum = (0.0_f32, 0.0_f32);
        for p in inner.iter().map(|v| v.norm_sqr()) {
            sum.1 += p;
            if p > limit {
                sum.0 += p;
            }
        }
        sums.push(sum);
    }
    let total: f32 = sums.iter().map(|s| s.1).sum();
    let mut peaks = 0.0_f32;
    for (i, &(peak, all)) in sums.iter().enumerate() {
        if uneven {
            buf.clear();
            buf.extend(sums[i.saturating_sub(6)..(i + 7).min(sums.len())].iter().map(|s| s.1));
            if all <= NOTE_SEMITONE * dsp::median_inplace(buf) {
                continue;
            }
        }
        peaks += peak;
    }
    // The Hann window spreads a sine so that its bins add up to 3/4 of its mean square.
    peaks / 0.75 > NO_NOTES_POWER && peaks >= NOTE_POWER_SHARE * total
}

/// For each STFT frame: notes in the bass band, and notes above it.
fn note_frames(x: &[f32], sr: f64, n_fft: usize, hop: usize) -> Vec<(bool, bool)> {
    let low = note_bands(sr, n_fft, 30.0, 260.0);
    let high = note_bands(sr, n_fft, 260.0, 4000.0);
    let mut buf = Vec::new();
    dsp::stft_map(x, n_fft, hop, |_, spec| {
        (frame_has_notes(spec, &low, false, &mut buf), frame_has_notes(spec, &high, true, &mut buf))
    })
}

/// Share of 20 ms steps after which the level stays the same for 80 ms; steps more than 30 dB below
/// the loudest one do not count as held.
fn held_share(levels: &[f32]) -> f32 {
    let top = levels.iter().copied().fold(SILENT_DB, f32::max);
    let floor = (top - 30.0).max(NO_NOTES_DB);
    let held = levels
        .windows(5)
        .filter(|w| w[0] > floor && w[1..].iter().all(|l| (l - w[0]).abs() <= BASS_HELD_DB))
        .count();
    held as f32 / levels.len().saturating_sub(4).max(1) as f32
}

/// Chroma per STFT frame within `fmin..fmax` (A440 tuning), plus optional band power share.
fn chroma_frames(
    x: &[f32],
    sr: f64,
    n_fft: usize,
    hop: usize,
    fmin: f64,
    fmax: f64,
    band: Option<(f64, f64)>,
) -> Vec<([f32; 12], (f32, f32))> {
    let bin_hz = sr / n_fft as f64;
    let mut map: Vec<(usize, usize, f32)> = Vec::new();
    for k in 1..n_fft / 2 {
        let f = k as f64 * bin_hz;
        if f < fmin || f > fmax {
            continue;
        }
        let p = 69.0 + 12.0 * (f / 440.0).log2();
        let r = p.round();
        let w = (core::f64::consts::PI * (p - r)).cos().powi(2);
        if w < 0.05 {
            continue;
        }
        map.push((k, (r as i64).rem_euclid(12) as usize, w as f32));
    }
    let band_bins = band.map(|(lo, hi)| ((lo / bin_hz) as usize, (hi / bin_hz) as usize));
    dsp::stft_map(x, n_fft, hop, |_, spec| {
        let mut c = [0_f32; 12];
        for &(k, pc, w) in &map {
            if let Some(s) = spec.get(k) {
                c[pc] += s.norm() * w;
            }
        }
        let e = band_bins
            .map(|(a, b)| {
                let hi = b.min(spec.len());
                let lo = a.min(hi);
                let bp: f32 = spec[lo..hi].iter().map(|v| v.norm_sqr()).sum();
                let tp: f32 = spec.iter().map(|v| v.norm_sqr()).sum();
                (bp, tp)
            })
            .unwrap_or((0.0, 0.0));
        (c, e)
    })
}

fn aggregate_chroma(
    frames: &[([f32; 12], (f32, f32))],
    n_bars: usize,
    hop: usize,
    sr: f64,
    bar_of_time: impl Fn(f64) -> Option<usize>,
    weights: Option<&[f32]>,
) -> Vec<[f32; 12]> {
    let mut acc = vec![[0_f32; 12]; n_bars];
    for (i, (c, _)) in frames.iter().enumerate() {
        if let Some(b) = bar_of_time((i * hop) as f64 / sr) {
            let w = weights.and_then(|ws| ws.get(i).copied()).unwrap_or(1.0);
            for k in 0..12 {
                acc[b][k] += c[k] * w;
            }
        }
    }
    acc.iter().map(normalize_chroma).collect()
}

pub(crate) fn normalize_chroma(c: &[f32; 12]) -> [f32; 12] {
    let mx = c.iter().copied().fold(0.0_f32, f32::max);
    let mut o = [0_f32; 12];
    if mx <= 1e-9 || !mx.is_finite() {
        return o;
    }
    for i in 0..12 {
        o[i] = (1.0 + 10.0 * c[i] / mx).ln();
    }
    let top = o.iter().copied().fold(0.0_f32, f32::max);
    for v in &mut o {
        *v = (*v - 0.4 * top).max(0.0);
    }
    let s: f32 = o.iter().sum();
    if s > 0.0 {
        for v in &mut o {
            *v /= s;
        }
    }
    o
}

/// Computes the raw (un-compressed) and normalised chroma vector of a single mono vocal slice.
pub(crate) fn slice_chroma_raw_and_norm(x: &[f32], sr: f64, fmin: f64, fmax: f64) -> ([f32; 12], [f32; 12]) {
    let n_fft = dsp::fft_size_for(sr, 371.5, 16_384);
    let hop = (n_fft / 4).max(1);
    let cf = chroma_frames(x, sr, n_fft, hop, fmin, fmax, None);
    let mut acc = [0_f32; 12];
    for (c, _) in &cf {
        for k in 0..12 {
            acc[k] += c[k];
        }
    }
    let norm = normalize_chroma(&acc);
    (acc, norm)
}

/// Returns the median per-frame (~93 ms) power-chroma Shannon entropy (normalised to `0..1`)
/// across voiced frames of a mono vocal slice.
///
/// Measuring per short frame rather than summing chroma over the entire line avoids falsely
/// marking multi-note sung melodies (whose combined notes and harmonics fill all 12 pitch
/// classes) as unpitched rap. Power (`norm_sqr`) further suppresses weak broadband bleed.
pub(crate) fn frame_chroma_flatness_median(x: &[f32], sr: f64, fmin: f64, fmax: f64) -> f32 {
    let n_fft = dsp::fft_size_for(sr, 93.0, 4_096);
    let hop = (n_fft / 4).max(1);
    let bin_hz = sr / n_fft as f64;
    let mut map: Vec<(usize, usize, f32)> = Vec::new();
    for k in 1..n_fft / 2 {
        let f = k as f64 * bin_hz;
        if f < fmin || f > fmax {
            continue;
        }
        let p = 69.0 + 12.0 * (f / 440.0).log2();
        let r = p.round();
        let w = (core::f64::consts::PI * (p - r)).cos().powi(2);
        if w < 0.05 {
            continue;
        }
        map.push((k, (r as i64).rem_euclid(12) as usize, w as f32));
    }
    let frames = dsp::stft_map(x, n_fft, hop, |_, spec| {
        let mut p = [0_f32; 12];
        for &(k, pc, w) in &map {
            if let Some(s) = spec.get(k) {
                p[pc] += s.norm_sqr() * w;
            }
        }
        p
    });
    let totals: Vec<f32> = frames.iter().map(|p| p.iter().sum()).collect();
    let peak = totals.iter().copied().fold(0.0_f32, f32::max);
    if peak <= 1e-12 || !peak.is_finite() {
        return 1.0;
    }
    let floor = peak * 1e-4; // -40 dB below peak frame power
    let ln12 = 12.0_f32.ln();
    let mut ents: Vec<f32> = frames
        .iter()
        .zip(&totals)
        .filter(|&(_, &tot)| tot >= floor && tot.is_finite())
        .map(|(p, &tot)| {
            let entropy: f32 = p
                .iter()
                .filter(|&&v| v > 1e-12)
                .map(|&v| {
                    let q = v / tot;
                    -q * q.ln()
                })
                .sum();
            (entropy / ln12).clamp(0.0, 1.0)
        })
        .collect();
    if ents.is_empty() {
        return 1.0;
    }
    dsp::median_inplace(&mut ents)
}

/// Computes the RMS level in dBFS of a mono slice.
pub(crate) fn slice_db(x: &[f32]) -> f32 {
    if x.is_empty() {
        return SILENT_DB;
    }
    let s: f64 = x.iter().map(|&v| f64::from(v) * f64::from(v)).sum();
    db(s / x.len() as f64)
}

pub(crate) fn db(power: f64) -> f32 {
    if power <= 1e-12 || !power.is_finite() {
        SILENT_DB
    } else {
        (10.0 * power.log10()) as f32
    }
}

/// Consonance of a vocal note `d` semitones above an instrumental note (`d` = 0..11),
/// taken verbatim from ClubCraft (`CONSONANCE`).
pub const CONSONANCE: [f32; 12] = [1.0, -1.0, 0.15, 0.5, 0.6, 0.25, -0.6, 0.8, 0.0, 0.45, 0.25, 0.0];

/// Rotate a chroma vector up by `k` semitones.
pub(crate) fn rotate(c: &[f32; 12], k: i32) -> [f32; 12] {
    let mut o = [0_f32; 12];
    for (p, &v) in c.iter().enumerate() {
        o[(p as i32 + k).rem_euclid(12) as usize] = v;
    }
    o
}

/// `g[q] = sum_p v[p] * C[p - q]`: dot `g` with an instrumental chroma gives consonance.
pub(crate) fn consonance_kernel(v: &[f32; 12]) -> [f32; 12] {
    let mut g = [0_f32; 12];
    for (q, gq) in g.iter_mut().enumerate() {
        for (p, &vp) in v.iter().enumerate() {
            *gq += vp * CONSONANCE[(p + 12 - q) % 12];
        }
    }
    g
}

pub(crate) fn dot12(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Weights of the bass and the melody band; a band without notes weighs nothing.
fn band_weights(f: &BarFeatures, bass_w: f32) -> (f32, f32) {
    let bass = f.bass_notes && f.bass_db > NO_NOTES_DB && f.bass.iter().sum::<f32>() > 0.0;
    let other = f.other_notes && f.other_db > NO_NOTES_DB && f.other.iter().sum::<f32>() > 0.0;
    (if bass { bass_w } else { 0.0 }, if other { 1.0 - bass_w } else { 0.0 })
}

/// Harmonic content of an instrumental bar: bass (roots) and upper music, each normalised.
/// `None` when the bar has no notes (silence or drums only).
pub(crate) fn instrumental_chroma(f: &BarFeatures, bass_w: f32) -> Option<[f32; 12]> {
    let sb: f32 = f.bass.iter().sum();
    let so: f32 = f.other.iter().sum();
    let (wb, wo) = band_weights(f, bass_w);
    if wb + wo <= 0.0 {
        return None;
    }
    let mut u = [0_f32; 12];
    for i in 0..12 {
        u[i] = (wb * f.bass[i] / sb.max(1e-9) + wo * f.other[i] / so.max(1e-9)) / (wb + wo);
    }
    Some(u)
}

/// Raw consonance of a vocal chroma (already key-shifted) over one instrumental bar with an
/// interval table; `bass_w` weights the bass against the melody band (ClubCraft `bar_consonance`).
pub fn bar_consonance(v: &[f32; 12], inst: &BarFeatures, table: &[f32; 12], bass_w: f32) -> Option<f32> {
    let sb: f32 = inst.bass.iter().sum();
    let so: f32 = inst.other.iter().sum();
    let (wb, wo) = band_weights(inst, bass_w);
    if wb + wo <= 0.0 || v.iter().sum::<f32>() <= 0.0 {
        return None;
    }
    let mut c = 0.0;
    for q in 0..12 {
        let u = (wb * inst.bass[q] / sb.max(1e-9) + wo * inst.other[q] / so.max(1e-9)) / (wb + wo);
        for p in 0..12 {
            c += v[p] * u * table[(p + 12 - q) % 12];
        }
    }
    Some(c)
}

/// Raw consonance mapped to a `0..1` harmony score (ClubCraft `harmony01`).
pub(crate) fn harmony01(c: f32) -> f32 {
    (5.4 * c - 0.718).clamp(0.0, 1.0)
}

/// Tempo ratio and folding factor (`1.0`, `2.0`, or `0.5`, such that `inst_bpm` matches
/// `vocal_bpm * factor`) for half / double time; `None` outside `tol`.
pub fn tempo_ratio_and_fold(vocal_bpm: f64, inst_bpm: f64, tol: f64) -> Option<(f64, f64)> {
    if !vocal_bpm.is_finite() || !inst_bpm.is_finite() || vocal_bpm <= 0.0 || inst_bpm <= 0.0 || !tol.is_finite() || tol < 0.0 {
        return None;
    }
    let (r, m) = [1.0, 2.0, 0.5]
        .iter()
        .copied()
        .map(|m| (inst_bpm / (vocal_bpm * m), m))
        .min_by(|a, b| a.0.ln().abs().total_cmp(&b.0.ln().abs()))?;
    ((r - 1.0).abs() <= tol + 1e-9).then_some((r, m))
}

/// Tempo ratio folded to half / double time; `None` outside `tol` (ClubCraft `tempo_ratio`).
pub fn tempo_ratio(vocal_bpm: f64, inst_bpm: f64, tol: f64) -> Option<f64> {
    tempo_ratio_and_fold(vocal_bpm, inst_bpm, tol).map(|(r, _)| r)
}

/// Tempo cost within the limit of `#445` section 1 rule 17: free up to `tempo_free` (5 %), gentle
/// cost up to `tempo_tolerance` (6 %).
pub(crate) fn tempo_cost(ratio: f64, tempo_free: f64, tempo_tolerance: f64) -> f32 {
    let diff = (ratio - 1.0).abs();
    if diff <= tempo_free + 1e-9 {
        return 0.0;
    }
    let span = (tempo_tolerance - tempo_free).max(0.01);
    let x = ((diff - tempo_free) / span).clamp(0.0, 1.0) as f32;
    x * x * 0.08
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(bass: &[usize], other: &[usize]) -> BarFeatures {
        let c = |notes: &[usize]| {
            let mut out = [0_f32; 12];
            for &n in notes {
                out[n] = 1.0 / notes.len() as f32;
            }
            out
        };
        BarFeatures {
            vocal: [0_f32; 12],
            bass: c(bass),
            other: c(other),
            vocal_db: SILENT_DB,
            bass_db: -20.0,
            other_db: -24.0,
            drums_db: -18.0,
            other_vband_db: -40.0,
            bass_notes: true,
            other_notes: true,
        }
    }

    #[test]
    fn consonant_beats_dissonant_and_plus_one_fixes_clash() {
        let v = normalize_chroma(&{
            let mut c = [0_f32; 12];
            for n in [9, 0, 4] {
                c[n] = 1.0;
            }
            c
        });
        let good = bar(&[9], &[9, 0, 4]);
        let bad = bar(&[10], &[10, 2, 5]);
        let g = harmony01(dot12(&consonance_kernel(&v), &instrumental_chroma(&good, TWO_STEM_BASS_WEIGHT).unwrap()));
        let b = harmony01(dot12(&consonance_kernel(&v), &instrumental_chroma(&bad, TWO_STEM_BASS_WEIGHT).unwrap()));
        let s = harmony01(dot12(&consonance_kernel(&rotate(&v, 1)), &instrumental_chroma(&bad, TWO_STEM_BASS_WEIGHT).unwrap()));
        assert!(g > 0.8 && b < 0.45, "g={g} b={b}");
        assert!(s > b + 0.3, "s={s} b={b}");
    }

    #[test]
    fn tempo_folding_and_free_band() {
        assert!((tempo_ratio(120.0, 126.0, TEMPO_TOLERANCE).unwrap() - 1.05).abs() < 1e-9);
        assert_eq!(tempo_cost(1.05, TEMPO_FREE, TEMPO_TOLERANCE), 0.0);
        assert!(tempo_cost(1.059, TEMPO_FREE, TEMPO_TOLERANCE) > 0.0);
        assert!(tempo_ratio(120.0, 127.1, TEMPO_TOLERANCE).is_some());
        assert!(tempo_ratio(120.0, 127.3, TEMPO_TOLERANCE).is_none());
        assert!(tempo_ratio(64.0, 126.0, TEMPO_TOLERANCE).is_some());
    }
}
