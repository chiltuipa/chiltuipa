//! Loudness-invariant yes/no quality gate for a separated voice passage.
//!
//! Round 3 replaces the round 2 single-level threshold (`active_vm_db >= -1.0 dB`) with a shared
//! multi-feature rule across `find_lines` and `place_line`, tuned strictly on openly licensed
//! music (ccMixter voices over open-music instrumentals) and evaluated once on the held-out
//! Spleeter 2-stems and SC-Former 4-stem test sets:
//! - Combined score
//!   `0.6 * active_vm_db + 0.4 * vband_vm_db - 120.0 * |corr(vocal, music)| >= -10.5`
//!   (where `vband_vm_db` is the 180..=3400 Hz energy ratio over the full passage, allowing clean
//!   uncorrelated rap or quiet voices sitting around `-6 dB` full-band against heavy bass),
//! - Stereo vocal width `side_mid_db <= -6.0 dB` when stereo vocal audio is supplied (catches
//!   overly wide, hard-doubled, or badly separated stereo stems),
//! - Sub-bass bleed share below 120 Hz `<= 0.10` of total vocal power,
//! - Normalized time-domain correlation `|corr(vocal, music)| <= 0.15`.
//!
//! Every term is a pure ratio or normalized correlation, so scaling both stems by the same gain
//! leaves the verdict unchanged (as long as the vocal stem stays above the `-75 dBFS` silence
//! floor).

use crate::dsp;
use crate::error::Result;
use crate::mashup::slice_db;
use crate::sound::{PreparedStems, TwoStems};

/// Weight on active full-band voice-to-music ratio (dB) in the combined gate score.
pub const GATE_WEIGHT_ACTIVE_DB: f32 = 0.6;
/// Weight on vocal-band (180..=3400 Hz) voice-to-music ratio (dB) in the combined gate score.
pub const GATE_WEIGHT_VBAND_DB: f32 = 0.4;
/// Penalty per unit of absolute time-domain correlation between voice and music.
pub const GATE_WEIGHT_TIME_CORR: f32 = -120.0;

/// Default minimum combined Round 3 gate score.
pub const DEFAULT_MIN_GATE_SCORE: f32 = -10.5;
/// Default maximum allowed vocal stereo width (side-to-mid power ratio in dB) when stereo is supplied.
pub const DEFAULT_MAX_SIDE_MID_DB: f32 = -6.0;
/// Default maximum fraction of vocal power sitting below 120 Hz (kick/bass bleed).
pub const DEFAULT_MAX_SUB_BLEED_SHARE: f32 = 0.10;
/// Default maximum absolute time-domain correlation between vocal and music stems.
pub const DEFAULT_MAX_TIME_CORR: f32 = 0.15;

/// Below this RMS level (dBFS), a vocal or music slice counts as silent.
pub(crate) const SILENT_SLICE_DB: f32 = -75.0;

const SUB_BLEED_HZ: f64 = 120.0;
const VBAND_LO_HZ: f64 = 180.0;
const VBAND_HI_HZ: f64 = 3400.0;
const BANDS: usize = 64;
const BAND_F_LO: f64 = 150.0;
const ACTIVE_WINDOW_DB: f32 = 25.0;
const MIN_FRAME_DB: f32 = -110.0;
const MAX_RATIO_DB: f32 = 60.0;
const MIN_RATIO_DB: f32 = -60.0;
const MIN_SIDE_MID_DB: f32 = -120.0;
const EPS: f64 = 1e-12;

/// Limits for the separated-voice quality gate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceGateOptions {
    /// Minimum combined score `0.6 * active_db + 0.4 * vband_db - 120 * time_corr_abs`.
    pub min_score: f32,
    /// Maximum vocal stereo width (`10 * log10(E_side / E_mid)`, dB) when stereo is supplied.
    pub max_side_mid_db: f32,
    /// Maximum fraction (`0..=1`) of vocal power below 120 Hz.
    pub max_sub_bleed_share: f32,
    /// Maximum absolute time-domain correlation (`0..=1`) between separated voice and music.
    pub max_time_corr: f32,
}

impl Default for VoiceGateOptions {
    fn default() -> Self {
        Self {
            min_score: DEFAULT_MIN_GATE_SCORE,
            max_side_mid_db: DEFAULT_MAX_SIDE_MID_DB,
            max_sub_bleed_share: DEFAULT_MAX_SUB_BLEED_SHARE,
            max_time_corr: DEFAULT_MAX_TIME_CORR,
        }
    }
}

/// Why a separated voice passage was refused by the quality gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceGateReason {
    /// The vocal slice is empty or below `-75` dBFS.
    SilentVoice,
    /// The separated voice is too wide in stereo (likely doubled or leaked music).
    TooWideStereo,
    /// Too much of the separated voice power sits below 120 Hz (kick or bass bleed).
    SubBassBleed,
    /// The separated voice waveform correlates too closely with the music stem (bleed).
    MusicCorrelated,
    /// Combined level, vocal-band balance, and correlation score is too low to lift cleanly.
    TooWeakOverall,
}

impl VoiceGateReason {
    /// Plain-word description of the refusal.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SilentVoice => "no clear voice found in the lifted line",
            Self::TooWideStereo => "separated voice is too wide in stereo to lift cleanly",
            Self::SubBassBleed => "separated voice holds too much low bass or kick bleed",
            Self::MusicCorrelated => "separated voice matches the backing music too closely",
            Self::TooWeakOverall => "separated voice is too weak or mixed with music to lift cleanly",
        }
    }
}

/// Measurements and verdict from [`check_voice_gate`] or [`check_voice_gate_stereo`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceGateReport {
    /// Vocal slice RMS in dBFS (used only for the silence floor).
    pub voice_db: f32,
    /// Music slice RMS in dBFS (used only to detect silent backing).
    pub music_db: f32,
    /// Full-band voice-to-music energy ratio (dB) across active vocal frames.
    pub active_voice_to_music_db: f32,
    /// Vocal-band (180..=3400 Hz) voice-to-music energy ratio (dB) across the whole passage.
    pub vband_voice_to_music_db: f32,
    /// Combined Round 3 gate score.
    pub score: f32,
    /// Stereo vocal side-to-mid ratio (dB) when stereo audio was supplied, else `None`.
    pub side_mid_db: Option<f32>,
    /// Fraction of vocal STFT power below 120 Hz (`0..=1`).
    pub sub_bleed_share: f32,
    /// Absolute normalized time-domain correlation between voice and music (`0..=1`).
    pub time_corr_abs: f32,
    /// Refusal reason, or `None` when the passage passed all checks.
    pub reason: Option<VoiceGateReason>,
}

impl VoiceGateReport {
    /// Returns `true` when the separated voice passage passed the gate.
    pub fn passed(&self) -> bool {
        self.reason.is_none()
    }
}

/// Checks whether `[from, to)` seconds of `stems` carries a clean, liftable separated voice.
pub fn check_voice_gate(
    stems: &TwoStems<'_>,
    from: f64,
    to: f64,
    options: &VoiceGateOptions,
) -> Result<VoiceGateReport> {
    let prep = stems.prepare()?;
    if !from.is_finite() || !to.is_finite() {
        return Ok(silent_report());
    }
    let local_from = (from - prep.begins_at).clamp(0.0, prep.duration);
    let local_to = (to - prep.begins_at).clamp(local_from, prep.duration);
    Ok(check_prepared_gate(&prep, local_from, local_to, options))
}

/// Checks stereo separated stems, including vocal stereo-width gating (`side_mid_db`).
#[allow(clippy::too_many_arguments)]
pub fn check_voice_gate_stereo(
    vocal_l: &[f32],
    vocal_r: &[f32],
    music_l: &[f32],
    music_r: &[f32],
    rate: u32,
    from: f64,
    to: f64,
    options: &VoiceGateOptions,
) -> Result<VoiceGateReport> {
    let (v_mid, v_side, m_mid) = TwoStems::from_stereo_with_side(vocal_l, vocal_r, music_l, music_r);
    let stems = TwoStems::new(&v_mid, &m_mid, rate).with_vocal_side(&v_side);
    check_voice_gate(&stems, from, to, options)
}

fn silent_report() -> VoiceGateReport {
    VoiceGateReport {
        voice_db: -120.0,
        music_db: -120.0,
        active_voice_to_music_db: MIN_RATIO_DB,
        vband_voice_to_music_db: MIN_RATIO_DB,
        score: MIN_RATIO_DB,
        side_mid_db: None,
        sub_bleed_share: 0.0,
        time_corr_abs: 0.0,
        reason: Some(VoiceGateReason::SilentVoice),
    }
}

/// Evaluates the voice gate on a prepared stretch over local `[local_from, local_to)` seconds.
pub(crate) fn check_prepared_gate(
    prep: &PreparedStems,
    local_from: f64,
    local_to: f64,
    options: &VoiceGateOptions,
) -> VoiceGateReport {
    if !local_from.is_finite() || !local_to.is_finite() || local_to <= local_from {
        return silent_report();
    }
    let a = ((local_from * prep.rate).floor() as usize).min(prep.vocal.len());
    let b = ((local_to * prep.rate).ceil() as usize).clamp(a, prep.vocal.len());
    let mb = b.min(prep.music.len());
    let ma = a.min(mb);
    let vocal = &prep.vocal[a..b];
    let music = &prep.music[ma..mb];
    if vocal.is_empty() {
        return silent_report();
    }
    let voice_db = slice_db(vocal);
    let music_db = slice_db(music);
    if !voice_db.is_finite() || voice_db < SILENT_SLICE_DB {
        return VoiceGateReport {
            voice_db,
            music_db,
            active_voice_to_music_db: MIN_RATIO_DB,
            vband_voice_to_music_db: MIN_RATIO_DB,
            score: MIN_RATIO_DB,
            side_mid_db: None,
            sub_bleed_share: 0.0,
            time_corr_abs: 0.0,
            reason: Some(VoiceGateReason::SilentVoice),
        };
    }

    let side_mid_db = prep.vocal_side.as_deref().map(|side| {
        let sb = b.min(side.len());
        let sa = a.min(sb);
        side_over_mid_db(vocal, &side[sa..sb])
    });

    let silent_music = !music_db.is_finite() || music_db <= SILENT_SLICE_DB;
    let time_corr_abs = if silent_music {
        0.0
    } else {
        normalized_abs_corr(vocal, music)
    };

    let (active_db, vband_db, sub_bleed_share) =
        spectral_gate_metrics(vocal, music, prep.rate, silent_music);

    let score = if silent_music {
        MAX_RATIO_DB
    } else {
        GATE_WEIGHT_ACTIVE_DB * active_db
            + GATE_WEIGHT_VBAND_DB * vband_db
            + GATE_WEIGHT_TIME_CORR * time_corr_abs
    };

    let min_score = sanitize_or(options.min_score, DEFAULT_MIN_GATE_SCORE);
    let max_side_mid = sanitize_or(options.max_side_mid_db, DEFAULT_MAX_SIDE_MID_DB);
    let max_sub = sanitize_or(options.max_sub_bleed_share, DEFAULT_MAX_SUB_BLEED_SHARE).clamp(0.0, 1.0);
    let max_corr = sanitize_or(options.max_time_corr, DEFAULT_MAX_TIME_CORR).clamp(0.0, 1.0);

    let reason = if let Some(sm) = side_mid_db.filter(|&sm| sm > max_side_mid) {
        let _ = sm;
        Some(VoiceGateReason::TooWideStereo)
    } else if sub_bleed_share > max_sub {
        Some(VoiceGateReason::SubBassBleed)
    } else if !silent_music && time_corr_abs > max_corr {
        Some(VoiceGateReason::MusicCorrelated)
    } else if !silent_music && score < min_score {
        Some(VoiceGateReason::TooWeakOverall)
    } else {
        None
    };

    VoiceGateReport {
        voice_db,
        music_db,
        active_voice_to_music_db: active_db,
        vband_voice_to_music_db: vband_db,
        score,
        side_mid_db,
        sub_bleed_share,
        time_corr_abs,
        reason,
    }
}

fn sanitize_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn side_over_mid_db(mid: &[f32], side: &[f32]) -> f32 {
    let n = mid.len().min(side.len());
    if n == 0 {
        return MIN_SIDE_MID_DB;
    }
    let mut em = 0.0_f64;
    let mut es = 0.0_f64;
    for i in 0..n {
        let m = if mid[i].is_finite() { f64::from(mid[i]) } else { 0.0 };
        let s = if side[i].is_finite() { f64::from(side[i]) } else { 0.0 };
        em += m * m;
        es += s * s;
    }
    if em <= EPS {
        return if es > EPS { MAX_RATIO_DB } else { MIN_SIDE_MID_DB };
    }
    if es <= EPS {
        return MIN_SIDE_MID_DB;
    }
    (10.0 * (es / em).log10() as f32).clamp(MIN_SIDE_MID_DB, MAX_RATIO_DB)
}

fn normalized_abs_corr(vocal: &[f32], music: &[f32]) -> f32 {
    let n = vocal.len().min(music.len());
    let mut dot = 0.0_f64;
    let mut ev = 0.0_f64;
    let mut em = 0.0_f64;
    for i in 0..n {
        let v = if vocal[i].is_finite() { f64::from(vocal[i]) } else { 0.0 };
        let m = if music[i].is_finite() { f64::from(music[i]) } else { 0.0 };
        dot += v * m;
        ev += v * v;
        em += m * m;
    }
    let denom = (ev * em).sqrt();
    if denom <= EPS || !denom.is_finite() {
        0.0
    } else {
        (dot.abs() / denom).clamp(0.0, 1.0) as f32
    }
}

fn spectral_gate_metrics(vocal: &[f32], music: &[f32], rate: f64, silent_music: bool) -> (f32, f32, f32) {
    let n_fft = dsp::fft_size_for(rate, 46.4, 2048);
    let hop = (n_fft / 4).max(1);
    let bin_hz = rate / n_fft as f64;
    let band_map: Vec<(usize, usize)> = (1..n_fft / 2)
        .filter_map(|k| {
            let f = k as f64 * bin_hz;
            if f < BAND_F_LO {
                return None;
            }
            let b = (12.0 * (f / BAND_F_LO).log2()).floor();
            (b >= 0.0 && b < BANDS as f64).then_some((k, b as usize))
        })
        .collect();

    let v_frames: Vec<(f64, f64, f64, f32)> = dsp::stft_map(vocal, n_fft, hop, |_, spec| {
        let mut tot = 0.0_f64;
        let mut sub = 0.0_f64;
        let mut vb = 0.0_f64;
        for (k, c) in spec.iter().enumerate() {
            let f = k as f64 * bin_hz;
            let p = f64::from(c.norm_sqr());
            tot += p;
            if f < SUB_BLEED_HZ {
                sub += p;
            }
            if (VBAND_LO_HZ..=VBAND_HI_HZ).contains(&f) {
                vb += p;
            }
        }
        let mut band_e = 0.0_f64;
        for &(k, _) in &band_map {
            if let Some(c) = spec.get(k) {
                band_e += f64::from(c.norm_sqr());
            }
        }
        let lev_db = 10.0 * band_e.max(EPS).log10() as f32;
        (tot, sub, vb, lev_db)
    });

    if v_frames.is_empty() {
        let fallback = if silent_music { MAX_RATIO_DB } else { MIN_RATIO_DB };
        return (fallback, fallback, 0.0);
    }

    let mut total_v = 0.0_f64;
    let mut total_sub = 0.0_f64;
    let mut total_v_vb = 0.0_f64;
    for &(tot, sub, vb, _) in &v_frames {
        total_v += tot;
        total_sub += sub;
        total_v_vb += vb;
    }
    let sub_bleed_share = if total_v > EPS {
        (total_sub / total_v).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    if silent_music {
        return (MAX_RATIO_DB, MAX_RATIO_DB, sub_bleed_share);
    }

    let m_frames: Vec<(f64, f64)> = dsp::stft_map(music, n_fft, hop, |_, spec| {
        let mut tot = 0.0_f64;
        let mut vb = 0.0_f64;
        for (k, c) in spec.iter().enumerate() {
            let f = k as f64 * bin_hz;
            let p = f64::from(c.norm_sqr());
            tot += p;
            if (VBAND_LO_HZ..=VBAND_HI_HZ).contains(&f) {
                vb += p;
            }
        }
        (tot, vb)
    });
    let nf = v_frames.len().min(m_frames.len());
    if nf == 0 {
        return (MIN_RATIO_DB, MIN_RATIO_DB, sub_bleed_share);
    }

    let total_m_vb: f64 = m_frames[..nf].iter().map(|&(_, vb)| vb).sum();
    let total_v_vb_nf: f64 = v_frames[..nf].iter().map(|&(_, _, vb, _)| vb).sum();
    let vband_db = ratio_db_clamped(total_v_vb_nf, total_m_vb);
    let _ = total_v_vb;

    let mut valid_levels: Vec<f32> = v_frames[..nf]
        .iter()
        .map(|&(_, _, _, db)| db)
        .filter(|&db| db > MIN_FRAME_DB && db.is_finite())
        .collect();
    valid_levels.sort_by(|a, b| a.total_cmp(b));
    let loud_db = if valid_levels.is_empty() {
        -120.0
    } else {
        valid_levels[((valid_levels.len() - 1) as f32 * 0.95) as usize]
    };
    let act_thr = loud_db - ACTIVE_WINDOW_DB;

    let mut ev_act = 0.0_f64;
    let mut em_act = 0.0_f64;
    let mut any_act = false;
    for i in 0..nf {
        if v_frames[i].3 >= act_thr {
            ev_act += v_frames[i].0;
            em_act += m_frames[i].0;
            any_act = true;
        }
    }
    if !any_act {
        for i in 0..nf {
            ev_act += v_frames[i].0;
            em_act += m_frames[i].0;
        }
    }

    (ratio_db_clamped(ev_act, em_act), vband_db, sub_bleed_share)
}

fn ratio_db_clamped(num: f64, den: f64) -> f32 {
    if num <= EPS {
        MIN_RATIO_DB
    } else if den <= EPS {
        MAX_RATIO_DB
    } else {
        (10.0 * (num / den).log10() as f32).clamp(MIN_RATIO_DB, MAX_RATIO_DB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::TAU;

    fn sine(n: usize, sr: u32, hz: f64, amp: f32) -> Vec<f32> {
        (0..n).map(|i| amp * (TAU * hz * i as f64 / f64::from(sr)).sin() as f32).collect()
    }

    #[test]
    fn clean_quiet_voice_passes_and_is_loudness_invariant() {
        let sr = 16_000;
        let n = sr as usize * 2;
        // Voice about -6 dB below full-band music (which also holds bass below 180 Hz).
        let vocal = sine(n, sr, 440.0, 0.22);
        let mut music = sine(n, sr, 330.0, 0.22);
        let bass = sine(n, sr, 80.0, 0.35);
        for (dst, &b) in music.iter_mut().zip(&bass) {
            *dst += b;
        }
        let opts = VoiceGateOptions::default();

        let base = check_voice_gate(&TwoStems::new(&vocal, &music, sr), 0.0, 2.0, &opts).unwrap();
        assert!(base.passed(), "{base:?}");
        assert!(base.active_voice_to_music_db < -3.0, "expected quiet full-band ratio: {base:?}");

        let quiet_v: Vec<f32> = vocal.iter().map(|&x| x * 0.1).collect();
        let quiet_m: Vec<f32> = music.iter().map(|&x| x * 0.1).collect();
        let scaled = check_voice_gate(&TwoStems::new(&quiet_v, &quiet_m, sr), 0.0, 2.0, &opts).unwrap();
        assert!(scaled.passed(), "{scaled:?}");
        assert!((base.score - scaled.score).abs() < 0.02);
        assert!((base.active_voice_to_music_db - scaled.active_voice_to_music_db).abs() < 0.01);
        assert!((base.vband_voice_to_music_db - scaled.vband_voice_to_music_db).abs() < 0.01);
        assert!((base.sub_bleed_share - scaled.sub_bleed_share).abs() < 0.001);
        assert!((base.time_corr_abs - scaled.time_corr_abs).abs() < 0.001);
    }

    #[test]
    fn refuses_weak_wide_sub_bleed_correlated_and_silent_voices() {
        let sr = 16_000;
        let n = sr as usize * 2;
        let opts = VoiceGateOptions::default();

        // Very weak voice (~ -13 dB below music) -> TooWeakOverall.
        let v_weak = sine(n, sr, 440.0, 0.08);
        let m_loud = sine(n, sr, 330.0, 0.36);
        let r_weak = check_voice_gate(&TwoStems::new(&v_weak, &m_loud, sr), 0.0, 2.0, &opts).unwrap();
        assert_eq!(r_weak.reason, Some(VoiceGateReason::TooWeakOverall), "{r_weak:?}");

        // Wide stereo voice (side about -1.6 dB against mid) -> TooWideStereo.
        let v_mid = sine(n, sr, 440.0, 0.30);
        let v_side: Vec<f32> = sine(n, sr, 554.0, 0.25);
        let vl: Vec<f32> = v_mid.iter().zip(&v_side).map(|(&m, &s)| m + s).collect();
        let vr: Vec<f32> = v_mid.iter().zip(&v_side).map(|(&m, &s)| m - s).collect();
        let m_ok = sine(n, sr, 330.0, 0.20);
        let r_wide = check_voice_gate_stereo(&vl, &vr, &m_ok, &m_ok, sr, 0.0, 2.0, &opts).unwrap();
        assert_eq!(r_wide.reason, Some(VoiceGateReason::TooWideStereo), "{r_wide:?}");
        assert!(r_wide.side_mid_db.unwrap() > -2.0 && r_wide.side_mid_db.unwrap() < -1.0, "{r_wide:?}");

        // Narrow stereo voice (side about -10 dB against mid) -> passes.
        let v_narrow_s: Vec<f32> = sine(n, sr, 554.0, 0.095);
        let nl: Vec<f32> = v_mid.iter().zip(&v_narrow_s).map(|(&m, &s)| m + s).collect();
        let nr: Vec<f32> = v_mid.iter().zip(&v_narrow_s).map(|(&m, &s)| m - s).collect();
        let r_narrow = check_voice_gate_stereo(&nl, &nr, &m_ok, &m_ok, sr, 0.0, 2.0, &opts).unwrap();
        assert!(r_narrow.passed(), "{r_narrow:?}");

        // Sub-bass bleed (> 10 % below 120 Hz) -> SubBassBleed.
        let mut v_sub = sine(n, sr, 440.0, 0.30);
        let low = sine(n, sr, 70.0, 0.20);
        for (slot, &l) in v_sub.iter_mut().zip(&low) {
            *slot += l;
        }
        let r_sub = check_voice_gate(&TwoStems::new(&v_sub, &m_ok, sr), 0.0, 2.0, &opts).unwrap();
        assert_eq!(r_sub.reason, Some(VoiceGateReason::SubBassBleed), "{r_sub:?}");

        // Same-phase copy of music -> MusicCorrelated.
        let m_copy = sine(n, sr, 440.0, 0.25);
        let v_copy: Vec<f32> = m_copy.iter().map(|&x| x * 0.95).collect();
        let r_corr = check_voice_gate(&TwoStems::new(&v_copy, &m_copy, sr), 0.0, 2.0, &opts).unwrap();
        assert_eq!(r_corr.reason, Some(VoiceGateReason::MusicCorrelated), "{r_corr:?}");

        // Silent vocal -> SilentVoice.
        let v_zero = vec![0.0_f32; n];
        let r_sil = check_voice_gate(&TwoStems::new(&v_zero, &m_ok, sr), 0.0, 2.0, &opts).unwrap();
        assert_eq!(r_sil.reason, Some(VoiceGateReason::SilentVoice), "{r_sil:?}");
    }
}
