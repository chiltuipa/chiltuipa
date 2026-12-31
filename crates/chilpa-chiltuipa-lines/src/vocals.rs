//! Where a track really sings, at 16th-note resolution (or 0.125 s steps when no beat grid is
//! available), and which of its vocal phrases are worth lifting.
//!
//! Adapted from ClubCraft (`crates/analysis/src/vocals.rs`, <https://github.com/beneaze/ClubCraft>),
//! copyright (c) 2026 The ClubCraft contributors, licensed under MIT OR Apache-2.0.
//!
//! Changes from ClubCraft:
//! - Accepts two separated parts (`vocal`, `music`) via [`crate::sound::TwoStems`] instead of four Demucs stems,
//!   comparing the vocal spectrum against the combined `music` spectrum for leakage detection.
//! - Rejects high-frequency-only bleed (e.g. leaked hi-hats/cymbals above 3.8 kHz with little
//!   energy in the voice formant band 180–3400 Hz) and guards against near-silent vocal stems.
//! - Supports arbitrary sample rates (via [`crate::sound::TwoStems`]) and drifting/missing beats
//!   (via [`crate::grid::BeatTrack`]).
//! - Removes `to_bytes`/`from_bytes` serialisation (this crate keeps no files or cache of its own).

use crate::dsp;
use crate::grid::{BeatGrid, BeatTrack};
use crate::sound::PreparedStems;

/// Bumped when the map changes.
pub const VERSION: u32 = 1;
/// Grid steps per beat (16th notes).
pub const STEPS_PER_BEAT: i32 = 4;
pub const TIMBRE_BANDS: usize = 16;

const BANDS: usize = 64;
const F_LO: f64 = 150.0;
const FLOOR_DB: f32 = -60.0;
/// If the vocal stem's p95 band level is below this, treat the entire stretch as silence.
pub(crate) const SILENT_STEM_DB: f32 = -80.0;

/// ClubCraft's per-16th-note map of where the vocal stem sings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VocalMap {
    pub version: u32,
    /// Grid the steps refer to.
    pub bpm: f64,
    pub downbeat: f64,
    pub beats_per_bar: u32,
    /// Grid step (16th note; step 0 = the grid anchor) of the first entry.
    pub first_step: i32,
    /// Per step: vocal stem level, dB relative to its loud level (p95), floored at -60.
    pub level: Vec<f32>,
    /// Per step: how surely the vocal stem sings (0..1).
    pub sung: Vec<f32>,
    /// Per step: spectral shape of the singing (mean-free log band energies, unit length; zero
    /// where nothing is sung).
    pub timbre: Vec<[f32; TIMBRE_BANDS]>,
    /// True if a real beat grid was used; false on fixed 2-second fallback stretches.
    pub has_beats: bool,
    /// Overall p95 vocal level (dBFS-like band power) for noise-floor guarding.
    pub loud_db: f32,
}

/// How good a vocal phrase is, each part 0..1 (ClubCraft `PhraseScore`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PhraseScore {
    /// Share of the phrase that is sung.
    pub cover: f32,
    /// A line starts with the phrase (1), the singing starts late (less), or the phrase cuts
    /// into a line (0).
    pub start: f32,
    /// The phrase ends in a break between lines (1) or cuts a line off (0).
    pub end: f32,
    /// Not a loop: 0 when the phrase repeats itself every bar or two.
    pub lyrical: f32,
    /// How closely the phrase comes back elsewhere in the track.
    pub hook: f32,
    pub quality: f32,
}

pub(crate) fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn dot(a: &[f32; TIMBRE_BANDS], b: &[f32; TIMBRE_BANDS]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl VocalMap {
    pub fn grid(&self) -> BeatGrid {
        BeatGrid { bpm: self.bpm, downbeat: self.downbeat, beats_per_bar: self.beats_per_bar }
    }

    pub fn steps_per_bar(&self) -> i32 {
        self.beats_per_bar.max(1) as i32 * STEPS_PER_BEAT
    }

    /// Step where `bar` starts.
    pub fn step_of_bar(&self, bar: i32) -> i32 {
        bar.saturating_mul(self.steps_per_bar())
    }

    fn idx(&self, step: i32) -> Option<usize> {
        step.checked_sub(self.first_step)
            .and_then(|d| usize::try_from(d).ok())
            .filter(|&j| j < self.sung.len())
    }

    pub fn sung_at(&self, step: i32) -> f32 {
        self.idx(step).map(|j| self.sung[j]).unwrap_or(0.0)
    }

    pub fn level_at(&self, step: i32) -> f32 {
        self.idx(step).map(|j| self.level[j]).unwrap_or(FLOOR_DB)
    }

    /// Share of bar `bar` that is sung (0..1).
    pub fn bar_sung(&self, bar: i32) -> f32 {
        let s = self.step_of_bar(bar);
        let spb = self.steps_per_bar().max(1);
        (s..s.saturating_add(spb)).map(|k| self.sung_at(k)).sum::<f32>() / spb as f32
    }

    /// A break between lines at `step`: this 16th and a neighbour are quiet.
    /// A single quiet 16th is a consonant or a staccato note, not a breath.
    pub fn is_break(&self, step: i32) -> bool {
        self.is_quiet(step) && (self.is_quiet(step.saturating_add(1)) || self.is_quiet(step.saturating_sub(1)))
    }

    /// Nothing sung at `step`, or a dip of 9 dB under the loudest singing of the surrounding beat
    /// and a half (reverb fills the gaps between lines, but much quieter).
    pub fn is_quiet(&self, step: i32) -> bool {
        if self.sung_at(step) < 0.25 {
            return true;
        }
        let around = (step.saturating_sub(6)..=step.saturating_add(6))
            .map(|k| self.level_at(k))
            .fold(FLOOR_DB, f32::max);
        self.level_at(step) < around - 9.0
    }

    /// Similarity of the singing in `len` steps from `a` and from `b` (0..1): same rhythm and the
    /// same sound.
    pub fn similarity(&self, a: i32, b: i32, len: i32) -> f32 {
        let (mut s, mut n) = (0_f32, 0_f32);
        for k in 0..len.max(0) {
            let (Some(i), Some(j)) = (self.idx(a.saturating_add(k)), self.idx(b.saturating_add(k))) else {
                n += self.sung_at(a.saturating_add(k));
                continue;
            };
            let (sa, sb) = (self.sung[i], self.sung[j]);
            s += sa.min(sb) * dot(&self.timbre[i], &self.timbre[j]).max(0.0);
            n += sa.max(sb);
        }
        if n > 0.0 { s / n } else { 0.0 }
    }

    /// A sung line starts at `step`: a break before it, and singing on it and on most of the
    /// beat from it (a sidechain pump ducks the 16th after each kick, so not every one).
    pub fn line_starts(&self, step: i32) -> bool {
        self.is_break(step.saturating_sub(1))
            && !self.is_quiet(step)
            && (step..step.saturating_add(STEPS_PER_BEAT)).filter(|&k| !self.is_quiet(k)).count() >= 3
    }

    /// A sung passage starts within two beats of bar `bar`: a line starts there after a pause of
    /// at least a beat.
    pub fn passage_starts(&self, bar: i32) -> bool {
        let s = self.step_of_bar(bar);
        (s.saturating_sub(2 * STEPS_PER_BEAT)..=s.saturating_add(2 * STEPS_PER_BEAT)).any(|k| {
            self.line_starts(k)
                && (k.saturating_sub(STEPS_PER_BEAT)..k).all(|j| self.is_quiet(j))
        })
    }

    /// How cleanly the vocals enter at step `s` (0..1).
    fn entry(&self, s: i32) -> f32 {
        let b = STEPS_PER_BEAT;
        let near = (s.saturating_sub(2 * b)..=s.saturating_add(2 * b))
            .filter(|&k| self.line_starts(k))
            .min_by_key(|&k| (k - s).abs());
        if let Some(k) = near {
            let tail = (s..k).filter(|&j| !self.is_quiet(j)).count() as f32;
            let offset = if k < s {
                if s - k <= b { 1.0 } else { 0.9 }
            } else {
                1.0 - 0.25 * (k - s) as f32 / b as f32
            };
            return (offset * (1.0 - tail / (2 * b) as f32)).max(0.0);
        }
        if (s..s.saturating_add(2)).all(|k| self.is_quiet(k)) {
            let spb = self.steps_per_bar();
            let first = (s..s.saturating_add(2 * spb))
                .find(|&k| !self.is_quiet(k))
                .unwrap_or(s.saturating_add(2 * spb));
            return 0.8 * (1.0 - (first - s) as f32 / (2 * spb).max(1) as f32);
        }
        0.0
    }

    /// How cleanly the vocals stop at step `e` (0..1).
    fn exit(&self, e: i32) -> f32 {
        let b = STEPS_PER_BEAT;
        if (e.saturating_sub(2 * b)..=e.saturating_add(b)).any(|k| self.is_break(k)) {
            1.0
        } else if (e.saturating_add(b)..=e.saturating_add(2 * b)).any(|k| self.is_break(k)) {
            0.5
        } else {
            0.0
        }
    }

    /// Score the phrase of `bars` bars from bar `start` (ClubCraft `VocalMap::phrase`).
    pub fn phrase(&self, start: i32, bars: usize) -> PhraseScore {
        let spb = self.steps_per_bar();
        let s = self.step_of_bar(start);
        let e = self.step_of_bar(start.saturating_add(bars.min(i32::MAX as usize) as i32));
        let len = e.saturating_sub(s);
        let cover = (s..e).map(|k| self.sung_at(k)).sum::<f32>() / len.max(1) as f32;
        let start_score = self.entry(s);
        let end_score = self.exit(e);
        // loops repeat after one or two bars; lyrics don't
        let lyrical = if len > 2 * spb {
            let lp = self
                .similarity(s, s.saturating_add(spb), len - spb)
                .max(self.similarity(s, s.saturating_add(2 * spb), len - 2 * spb));
            1.0 - smoothstep((lp - 0.45) / 0.35)
        } else {
            1.0
        };
        // the hook comes back elsewhere, whole-bar offsets, not overlapping
        let hook = self.hook_between(s, len, spb);
        let quality = smoothstep(cover / 0.5)
            * (0.25 + 0.75 * lyrical)
            * (0.2 + 0.8 * start_score)
            * (0.5 + 0.5 * end_score)
            * (0.45 + 0.55 * hook);
        PhraseScore { cover, start: start_score, end: end_score, lyrical, hook, quality }
    }

    /// How closely the step span `[s, s + len)` comes back elsewhere (non-overlapping, spaced by
    /// multiples of `step_align` from `s`, allowing ±1 step jitter for silence-edge pickups).
    pub(crate) fn hook_between(&self, s: i32, len: i32, step_align: i32) -> f32 {
        if len <= 0 || self.sung.is_empty() {
            return 0.0;
        }
        let align = step_align.max(1);
        let total = self.sung.len() as i32;
        let end_all = self.first_step.saturating_add(total);
        // Shift backward from `s` in steps of `align` to the earliest candidate inside the map.
        let mut base = s;
        while base.saturating_sub(align) >= self.first_step {
            base -= align;
        }
        let mut best = 0_f32;
        let mut c = base;
        while c.saturating_add(len) <= end_all.saturating_add(1) {
            if c.saturating_sub(s).abs() >= len {
                for jitter in -1..=1 {
                    let cj = c.saturating_add(jitter);
                    if cj.saturating_sub(s).abs() >= len {
                        best = best.max(self.similarity(s, cj, len));
                    }
                }
            }
            match c.checked_add(align) {
                Some(next) => c = next,
                None => break,
            }
        }
        smoothstep((best - 0.3) / 0.45)
    }

    /// How lyrical (non-looping) a step span `[s, s + len)` is.
    pub(crate) fn lyrical_span(&self, s: i32, len: i32) -> f32 {
        let spb = self.steps_per_bar();
        if len > 2 * spb {
            let lp = self
                .similarity(s, s.saturating_add(spb), len - spb)
                .max(self.similarity(s, s.saturating_add(2 * spb), len - 2 * spb));
            1.0 - smoothstep((lp - 0.45) / 0.35)
        } else {
            1.0
        }
    }
}

/// Magnitudes in 64 semitone bands from `F_LO` (150 Hz) up, per STFT frame.
pub(crate) fn band_frames(x: &[f32], sr: f64, n_fft: usize, hop: usize) -> Vec<[f32; BANDS]> {
    let bin_hz = sr / n_fft as f64;
    let map: Vec<(usize, usize)> = (1..n_fft / 2)
        .filter_map(|k| {
            let f = k as f64 * bin_hz;
            if f < F_LO {
                return None;
            }
            let band = (12.0 * (f / F_LO).log2()).floor();
            (band >= 0.0 && band < BANDS as f64).then_some((k, band as usize))
        })
        .collect();
    dsp::stft_map(x, n_fft, hop, |_, spec| {
        let mut p = [0_f32; BANDS];
        for &(k, band) in &map {
            p[band] += spec[k].norm_sqr();
        }
        p.map(f32::sqrt)
    })
}

pub(crate) fn band_energy(b: &[f32; BANDS]) -> f32 {
    b.iter().map(|v| v * v).sum()
}

/// Spectral cosine similarity of two frames and how many dB `s` is louder than `v`.
pub(crate) fn compare(v: &[f32; BANDS], s: &[f32; BANDS]) -> Option<(f32, f32)> {
    let (ev, es) = (band_energy(v), band_energy(s));
    if ev <= 1e-12 || es <= 1e-12 || !ev.is_finite() || !es.is_finite() {
        return None;
    }
    let dot: f32 = v.iter().zip(s).map(|(a, b)| a * b).sum();
    let cos = (dot / (ev * es).sqrt()).clamp(0.0, 1.0);
    let below_db = 10.0 * (es / ev).log10();
    Some((cos, below_db))
}

/// How much frame `v` of the vocal stem looks like leakage from frame `s` of the music stem (0..1).
///
/// The same spectrum at least 6 dB down starts to count; 18 dB down with a close match is leakage.
/// This keeps ClubCraft's exact formula (`smoothstep((cos - 0.6)/0.3) * smoothstep((below_db - 6.0)/12.0)`).
pub(crate) fn leakage(v: &[f32; BANDS], s: &[f32; BANDS]) -> f32 {
    compare(v, s)
        .map(|(cos, below_db)| smoothstep((cos - 0.6) / 0.3) * smoothstep((below_db - 6.0) / 12.0))
        .unwrap_or(0.0)
}

/// Fraction of frame energy sitting above the main voice-formant band (bands 54..64, ~3.4–6 kHz).
/// Cymbal/hi-hat bleed concentrates here with almost no body below 3.4 kHz.
pub(crate) fn high_band_bleed(v: &[f32; BANDS]) -> f32 {
    let total = band_energy(v);
    if total <= 1e-12 {
        return 0.0;
    }
    let hi: f32 = v[54..].iter().map(|x| x * x).sum();
    let share = hi / total;
    // Real sibilants ("s", "sh") also sit high briefly, so require extreme dominance (> 82%).
    smoothstep((share - 0.82) / 0.14)
}

/// Per-frame vocal activity (`0..1`) and raw band energy at hop `hop`, separating voice from
/// leaked instruments in the two-stem pair.
pub(crate) struct FrameActivity {
    pub hop: usize,
    pub sr: f64,
    pub loud_db: f32,
    pub levels_db: Vec<f32>,
    pub sung: Vec<f32>,
    pub bands: Vec<[f32; BANDS]>,
}

pub(crate) fn analyze_frames(prep: &PreparedStems, target_ms: f64, hop_div: usize) -> FrameActivity {
    let n_fft = dsp::fft_size_for(prep.rate, target_ms, 2048);
    let hop = (n_fft / hop_div.max(1)).max(1);
    let v = band_frames(&prep.vocal, prep.rate, n_fft, hop);
    let m = band_frames(&prep.music, prep.rate, n_fft, hop);
    let levels_db: Vec<f32> = v.iter().map(|b| 10.0 * band_energy(b).max(1e-12).log10()).collect();
    let loud_db = {
        let mut l: Vec<f32> = levels_db.iter().copied().filter(|&x| x > -110.0 && x.is_finite()).collect();
        l.sort_by(|a, b| a.total_cmp(b));
        if l.is_empty() {
            -120.0
        } else {
            l[((l.len() - 1) as f32 * 0.95) as usize]
        }
    };
    let sung: Vec<f32> = if loud_db < SILENT_STEM_DB {
        vec![0.0; v.len()]
    } else {
        v.iter()
            .enumerate()
            .map(|(i, vb)| {
                let gate = smoothstep((levels_db[i] - (loud_db - 35.0)) / 15.0);
                let leak = m
                    .get(i)
                    .map(|mb| leakage(vb, mb))
                    .unwrap_or(0.0)
                    .max(high_band_bleed(vb));
                gate * (1.0 - leak)
            })
            .collect()
    };
    FrameActivity { hop, sr: prep.rate, loud_db, levels_db, sung, bands: v }
}

/// Computes ClubCraft's [`VocalMap`] from two separated stems and a [`BeatTrack`].
pub(crate) fn compute_from_prepared(prep: &PreparedStems, beats: &BeatTrack) -> VocalMap {
    let frames = analyze_frames(prep, 46.4, 4);
    let first_step = (beats.beat_at(0.0) * STEPS_PER_BEAT as f64).ceil() as i32;
    let last_step = (beats.beat_at(prep.duration) * STEPS_PER_BEAT as f64).floor() as i32;
    let n = last_step.saturating_sub(first_step).clamp(0, 200_000) as usize;
    let mut acc = vec![(0_f32, 0_f32, 0_usize); n];
    let mut tim = vec![([0_f32; TIMBRE_BANDS], 0_f32); n];
    for (i, vb) in frames.bands.iter().enumerate() {
        let t = (i * frames.hop) as f64 / frames.sr;
        let step_f = beats.beat_at(t) * STEPS_PER_BEAT as f64;
        if !step_f.is_finite() {
            continue;
        }
        let step = step_f.floor() as i32 - first_step;
        let Ok(j) = usize::try_from(step) else { continue };
        if j >= n {
            continue;
        }
        let sung = frames.sung[i];
        acc[j].0 += sung;
        acc[j].1 += band_energy(vb);
        acc[j].2 += 1;
        if sung > 0.3 {
            for (k, tslot) in tim[j].0.iter_mut().enumerate() {
                let e: f32 = vb[k * 4..k * 4 + 4].iter().map(|x| x * x).sum();
                *tslot += sung * (e + 1e-10).log10();
            }
            tim[j].1 += sung;
        }
    }
    let count = |c: usize| c.max(1) as f32;
    let level = acc
        .iter()
        .map(|(_, p, c)| (10.0 * (p / count(*c)).max(1e-12).log10() - frames.loud_db).max(FLOOR_DB))
        .collect();
    let sung = acc.iter().map(|(s, _, c)| s / count(*c)).collect();
    let timbre = tim
        .iter()
        .map(|(t, w)| {
            if *w <= 0.0 {
                return [0_f32; TIMBRE_BANDS];
            }
            let mean = t.iter().sum::<f32>() / (TIMBRE_BANDS as f32 * w);
            let mut o = t.map(|x| x / w - mean);
            let norm = o.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 1e-6 {
                for x in &mut o {
                    *x /= norm;
                }
            }
            o
        })
        .collect();
    VocalMap {
        version: VERSION,
        bpm: beats.grid.bpm,
        downbeat: beats.grid.downbeat,
        beats_per_bar: beats.grid.beats_per_bar,
        first_step,
        level,
        sung,
        timbre,
        has_beats: beats.has_beats,
        loud_db: frames.loud_db,
    }
}

/// Computes the [`VocalMap`] from two separated stems and optional beats.
pub fn compute(
    stems: &crate::sound::TwoStems<'_>,
    beats: &[chilpa_chiltuipa_beats::Beat],
) -> crate::error::Result<VocalMap> {
    let prep = stems.prepare()?;
    let bt = BeatTrack::from_beats(beats, prep.begins_at, prep.duration);
    Ok(compute_from_prepared(&prep, &bt))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(bars: i32, sung: impl Fn(i32) -> bool, timbre: impl Fn(i32) -> usize) -> VocalMap {
        let n = bars * 16;
        let mut m = VocalMap {
            version: VERSION,
            bpm: 124.0,
            downbeat: 0.0,
            beats_per_bar: 4,
            has_beats: true,
            loud_db: -10.0,
            ..Default::default()
        };
        for k in 0..n {
            let on = sung(k);
            m.level.push(if on { -3.0 } else { -40.0 });
            m.sung.push(if on { 1.0 } else { 0.0 });
            let mut t = [0_f32; TIMBRE_BANDS];
            if on {
                t[timbre(k) % TIMBRE_BANDS] = 1.0;
            }
            m.timbre.push(t);
        }
        m
    }

    fn varied(k: i32) -> usize {
        let mut x = (k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x ^= x >> 29;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        (x ^ (x >> 32)) as usize
    }

    #[test]
    fn phrases_start_and_end_with_a_line() {
        let m = map(32, |k| k >= 64 && k % 32 < 30, varied);
        let clean = m.phrase(4, 8);
        assert_eq!((clean.start, clean.end), (1.0, 1.0), "{clean:?}");
        let cut = m.phrase(5, 8);
        assert_eq!((cut.start, cut.end), (0.0, 0.0), "{cut:?}");
        assert!(clean.quality > 3.0 * cut.quality, "{clean:?} {cut:?}");
    }

    #[test]
    fn sidechain_pump_does_not_hide_a_line_start() {
        let m = map(32, |k| k >= 64 && k % 32 < 30 && k % 4 != 1, varied);
        assert_eq!(m.phrase(4, 8).start, 1.0, "{:?}", m.phrase(4, 8));
        assert!(m.passage_starts(4) && !m.passage_starts(5));
    }

    #[test]
    fn loops_are_not_lyrical_and_hook_repeats() {
        let sung = |k: i32| k % 32 < 30;
        let chops = map(32, sung, |k| (k % 16) as usize);
        let lyrics = map(32, sung, varied);
        assert!(chops.phrase(8, 8).lyrical < 0.2, "{:?}", chops.phrase(8, 8));
        assert!(lyrics.phrase(8, 8).lyrical > 0.8, "{:?}", lyrics.phrase(8, 8));

        let hooked = map(64, sung, |k| if (640..768).contains(&k) { varied(k - 512) } else { varied(k) });
        assert!(hooked.phrase(8, 8).hook > 0.8, "{:?}", hooked.phrase(8, 8));
        assert!(hooked.phrase(24, 8).hook < 0.2, "{:?}", hooked.phrase(24, 8));
    }

    #[test]
    fn leakage_boundary_just_inside_and_outside() {
        let mut music = [0_f32; BANDS];
        music[10] = 1.0;
        music[20] = 0.8;
        // Scaled down by 12 dB (amplitude ratio 0.251): clearly leaked.
        let leaked = music.map(|x| x * 0.25);
        assert!(leakage(&leaked, &music) > 0.45);
        // Scaled down by only 5 dB (just outside the 6 dB gate): not counted as leakage.
        let louder = music.map(|x| x * 0.56);
        assert_eq!(leakage(&louder, &music), 0.0);
        // Orthogonal spectrum even 20 dB quieter: distinct voice formants, not leakage.
        let mut voice = [0_f32; BANDS];
        voice[15] = 0.1;
        voice[25] = 0.08;
        assert_eq!(leakage(&voice, &music), 0.0);
    }
}
