//! Loudness-invariant yes/no quality gate for a separated voice passage.
//!
//! Replaces the fixed `-8 dB` voice-to-music floor with one shared rule across `find_lines` and
//! `place_line`, tuned strictly on openly licensed music (ccMixter voices over open-music
//! instrumentals) and verified on held-out test sets for both Spleeter 2-stems and SC-Former
//! 4-stem separation:
//! - Active full-band voice-to-music ratio `>= -1.0 dB` (on frames within 25 dB of the passage's
//!   p95 vocal level across 150 Hz–6 kHz),
//! - Sub-bass bleed share below 120 Hz `<= 0.10` of total vocal power,
//! - Normalized time-domain correlation `|corr(vocal, music)| <= 0.15`.
//!
//! All three checks are pure ratios or normalized correlations, so scaling both stems by the same
//! gain leaves the verdict unchanged (as long as the vocal stem stays above the `-75 dBFS` silence
//! floor).

use crate::dsp;
use crate::error::Result;
use crate::mashup::slice_db;
use crate::sound::{PreparedStems, TwoStems};

/// Default minimum active full-band voice-to-music energy ratio, in dB.
pub const DEFAULT_MIN_ACTIVE_VOICE_TO_MUSIC_DB: f32 = -1.0;
/// Default maximum fraction of vocal power sitting below 120 Hz (kick/bass bleed).
pub const DEFAULT_MAX_SUB_BLEED_SHARE: f32 = 0.10;
/// Default maximum absolute time-domain correlation between vocal and music stems.
pub const DEFAULT_MAX_TIME_CORR: f32 = 0.15;

/// Below this RMS level (dBFS), a vocal or music slice counts as silent.
pub(crate) const SILENT_SLICE_DB: f32 = -75.0;

const SUB_BLEED_HZ: f64 = 120.0;
const BANDS: usize = 64;
const BAND_F_LO: f64 = 150.0;
const ACTIVE_WINDOW_DB: f32 = 25.0;
const MIN_FRAME_DB: f32 = -110.0;
const MAX_RATIO_DB: f32 = 60.0;
const MIN_RATIO_DB: f32 = -60.0;
const EPS: f64 = 1e-12;

/// Limits for the separated-voice quality gate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceGateOptions {
    /// Minimum voice-to-music energy ratio (dB) measured across active vocal frames.
    pub min_active_voice_to_music_db: f32,
    /// Maximum fraction (`0..=1`) of vocal power below 120 Hz.
    pub max_sub_bleed_share: f32,
    /// Maximum absolute time-domain correlation (`0..=1`) between separated voice and music.
    pub max_time_corr: f32,
}

impl Default for VoiceGateOptions {
    fn default() -> Self {
        Self {
            min_active_voice_to_music_db: DEFAULT_MIN_ACTIVE_VOICE_TO_MUSIC_DB,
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
    /// Active voice energy is too low against the source music stem.
    TooQuietAgainstMusic,
    /// Too much of the separated voice power sits below 120 Hz (kick or bass bleed).
    SubBassBleed,
    /// The separated voice waveform correlates too closely with the music stem (bleed).
    MusicCorrelated,
}

impl VoiceGateReason {
    /// Plain-word description of the refusal.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SilentVoice => "no clear voice found in the lifted line",
            Self::TooQuietAgainstMusic => "voice is too weak against the source music to lift cleanly",
            Self::SubBassBleed => "separated voice holds too much low bass or kick bleed",
            Self::MusicCorrelated => "separated voice matches the backing music too closely",
        }
    }
}

/// Measurements and verdict from [`check_voice_gate`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceGateReport {
    /// Vocal slice RMS in dBFS (used only for the silence floor).
    pub voice_db: f32,
    /// Music slice RMS in dBFS (used only to detect silent backing).
    pub music_db: f32,
    /// Full-band voice-to-music energy ratio (dB) across active vocal frames.
    pub active_voice_to_music_db: f32,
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

fn silent_report() -> VoiceGateReport {
    VoiceGateReport {
        voice_db: -120.0,
        music_db: -120.0,
        active_voice_to_music_db: MIN_RATIO_DB,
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
            sub_bleed_share: 0.0,
            time_corr_abs: 0.0,
            reason: Some(VoiceGateReason::SilentVoice),
        };
    }

    let silent_music = !music_db.is_finite() || music_db <= SILENT_SLICE_DB;
    let time_corr_abs = if silent_music {
        0.0
    } else {
        normalized_abs_corr(vocal, music)
    };

    let (active_voice_to_music_db, sub_bleed_share) =
        spectral_gate_metrics(vocal, music, prep.rate, silent_music);

    let min_ratio = sanitize_or(options.min_active_voice_to_music_db, DEFAULT_MIN_ACTIVE_VOICE_TO_MUSIC_DB);
    let max_sub = sanitize_or(options.max_sub_bleed_share, DEFAULT_MAX_SUB_BLEED_SHARE).clamp(0.0, 1.0);
    let max_corr = sanitize_or(options.max_time_corr, DEFAULT_MAX_TIME_CORR).clamp(0.0, 1.0);

    let reason = if !silent_music && active_voice_to_music_db < min_ratio {
        Some(VoiceGateReason::TooQuietAgainstMusic)
    } else if sub_bleed_share > max_sub {
        Some(VoiceGateReason::SubBassBleed)
    } else if !silent_music && time_corr_abs > max_corr {
        Some(VoiceGateReason::MusicCorrelated)
    } else {
        None
    };

    VoiceGateReport {
        voice_db,
        music_db,
        active_voice_to_music_db,
        sub_bleed_share,
        time_corr_abs,
        reason,
    }
}

fn sanitize_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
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

fn spectral_gate_metrics(vocal: &[f32], music: &[f32], rate: f64, silent_music: bool) -> (f32, f32) {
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

    let v_frames: Vec<(f64, f64, f32)> = dsp::stft_map(vocal, n_fft, hop, |_, spec| {
        let mut tot = 0.0_f64;
        let mut sub = 0.0_f64;
        for (k, c) in spec.iter().enumerate() {
            let p = f64::from(c.norm_sqr());
            tot += p;
            if (k as f64) * bin_hz < SUB_BLEED_HZ {
                sub += p;
            }
        }
        let mut band_e = 0.0_f64;
        for &(k, _) in &band_map {
            if let Some(c) = spec.get(k) {
                band_e += f64::from(c.norm_sqr());
            }
        }
        let lev_db = 10.0 * band_e.max(EPS).log10() as f32;
        (tot, sub, lev_db)
    });

    if v_frames.is_empty() {
        return (if silent_music { MAX_RATIO_DB } else { MIN_RATIO_DB }, 0.0);
    }

    let mut total_v = 0.0_f64;
    let mut total_sub = 0.0_f64;
    for &(tot, sub, _) in &v_frames {
        total_v += tot;
        total_sub += sub;
    }
    let sub_bleed_share = if total_v > EPS {
        (total_sub / total_v).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    if silent_music {
        return (MAX_RATIO_DB, sub_bleed_share);
    }

    let m_totals: Vec<f64> = dsp::stft_map(music, n_fft, hop, |_, spec| {
        spec.iter().map(|c| f64::from(c.norm_sqr())).sum::<f64>()
    });
    let nf = v_frames.len().min(m_totals.len());
    if nf == 0 {
        return (MIN_RATIO_DB, sub_bleed_share);
    }

    let mut valid_levels: Vec<f32> = v_frames[..nf]
        .iter()
        .map(|&(_, _, db)| db)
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
        if v_frames[i].2 >= act_thr {
            ev_act += v_frames[i].0;
            em_act += m_totals[i];
            any_act = true;
        }
    }
    if !any_act {
        for i in 0..nf {
            ev_act += v_frames[i].0;
            em_act += m_totals[i];
        }
    }

    let ratio_db = if ev_act <= EPS {
        MIN_RATIO_DB
    } else if em_act <= EPS {
        MAX_RATIO_DB
    } else {
        (10.0 * (ev_act / em_act).log10() as f32).clamp(MIN_RATIO_DB, MAX_RATIO_DB)
    };
    (ratio_db, sub_bleed_share)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::TAU;

    fn sine(n: usize, sr: u32, hz: f64, amp: f32) -> Vec<f32> {
        (0..n).map(|i| amp * (TAU * hz * i as f64 / f64::from(sr)).sin() as f32).collect()
    }

    #[test]
    fn clean_voice_passes_and_is_loudness_invariant() {
        let sr = 16_000;
        let n = sr as usize * 2;
        let vocal = sine(n, sr, 440.0, 0.30);
        let music = sine(n, sr, 330.0, 0.25);
        let opts = VoiceGateOptions::default();

        let base = check_voice_gate(&TwoStems::new(&vocal, &music, sr), 0.0, 2.0, &opts).unwrap();
        assert!(base.passed(), "{base:?}");

        let quiet_v: Vec<f32> = vocal.iter().map(|&x| x * 0.1).collect();
        let quiet_m: Vec<f32> = music.iter().map(|&x| x * 0.1).collect();
        let scaled = check_voice_gate(&TwoStems::new(&quiet_v, &quiet_m, sr), 0.0, 2.0, &opts).unwrap();
        assert!(scaled.passed(), "{scaled:?}");
        assert!((base.active_voice_to_music_db - scaled.active_voice_to_music_db).abs() < 0.01);
        assert!((base.sub_bleed_share - scaled.sub_bleed_share).abs() < 0.001);
        assert!((base.time_corr_abs - scaled.time_corr_abs).abs() < 0.001);
    }

    #[test]
    fn refuses_quiet_sub_bleed_and_correlated_copies() {
        let sr = 16_000;
        let n = sr as usize * 2;
        let opts = VoiceGateOptions::default();

        // Quiet voice (~ -4 dB below music) -> TooQuietAgainstMusic.
        let v_quiet = sine(n, sr, 440.0, 0.15);
        let m_loud = sine(n, sr, 330.0, 0.24);
        let r_quiet = check_voice_gate(&TwoStems::new(&v_quiet, &m_loud, sr), 0.0, 2.0, &opts).unwrap();
        assert_eq!(r_quiet.reason, Some(VoiceGateReason::TooQuietAgainstMusic), "{r_quiet:?}");

        // Sub-bass bleed (> 10 % below 120 Hz) -> SubBassBleed.
        let mut v_sub = sine(n, sr, 440.0, 0.30);
        let low = sine(n, sr, 70.0, 0.20);
        for (slot, &l) in v_sub.iter_mut().zip(&low) {
            *slot += l;
        }
        let m_ok = sine(n, sr, 330.0, 0.20);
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
