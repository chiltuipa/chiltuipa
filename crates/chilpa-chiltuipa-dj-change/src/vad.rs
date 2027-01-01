//! Voice-activity step wrapper.
//!
//! Uses `chilpa-chiltuipa-voices::Model` when `frame_mn10_strong_1.pt` is present in `--models DIR`.
//! Otherwise uses a simple vocal-band (300–3400 Hz) energy-ratio heuristic and reports it as a
//! fallback because the PretrainedSED model file is absent.

use chilpa_chiltuipa_dj_plan::Voice;
use chilpa_chiltuipa_voices::{Model as VoiceModel, Sound as VoiceSound};
use core::f64::consts::PI;
use std::fs;
use std::path::Path;

/// Result of detecting vocal spans in one song.
pub struct VoiceDetection {
    pub spans: Vec<Voice>,
    pub used_model: bool,
}

/// Detects voice spans using the real `frame_mn10` model if found, else an honest bandpass VAD.
pub fn detect_voices(mono: &[f32], rate: u32, begins_at: f64, model_path: Option<&Path>) -> Result<VoiceDetection, String> {
    if let Some(path) = model_path.filter(|p| p.is_file()) {
        let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let model = VoiceModel::read(&bytes).map_err(|e| format!("voices model: {e}"))?;
        let curve = model
            .listen(VoiceSound { samples: mono, channels: 1, rate })
            .map_err(|e| format!("voices listen: {e}"))?;
        let spans = curve
            .look()
            .voices
            .into_iter()
            .map(|v| Voice { from: begins_at + v.from, to: begins_at + v.to, certainty: v.certainty })
            .collect();
        return Ok(VoiceDetection { spans, used_model: true });
    }
    Ok(VoiceDetection {
        spans: energy_vad(mono, rate, begins_at),
        used_model: false,
    })
}

/// Simple honest fallback: compares energy in 300–3400 Hz against total energy in 100 ms hops.
/// Certainty is capped at 0.35 so the planner knows this is a rough estimate, not a trained model.
fn energy_vad(mono: &[f32], rate: u32, begins_at: f64) -> Vec<Voice> {
    let hop = ((rate as usize) / 10).max(1);
    let r = f64::from(rate.max(1));
    // First-order HPF (~300 Hz) and LPF (~3400 Hz).
    let hp_rc = 1.0 / (2.0 * PI * 300.0);
    let hp_a = hp_rc / (hp_rc + 1.0 / r);
    let lp_rc = 1.0 / (2.0 * PI * 3400.0);
    let lp_a = (1.0 / r) / (lp_rc + 1.0 / r);

    let (mut hp_x, mut hp_y, mut lp_y) = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut active = Vec::new();
    let mut ratios = Vec::new();
    let mut energies = Vec::new();

    for chunk in mono.chunks(hop) {
        let mut tot = 0.0_f64;
        let mut vband = 0.0_f64;
        for &s in chunk {
            let x = f64::from(if s.is_finite() { s } else { 0.0 });
            hp_y = hp_a * (hp_y + x - hp_x);
            hp_x = x;
            lp_y += lp_a * (hp_y - lp_y);
            tot += x * x;
            vband += lp_y * lp_y;
        }
        let n = chunk.len().max(1) as f64;
        let rms = (tot / n).sqrt();
        energies.push(rms);
        ratios.push(if tot > 1e-12 { vband / tot } else { 0.0 });
    }

    let max_e = energies.iter().copied().fold(0.0_f64, f64::max);
    let floor = (max_e * 0.12).max(1e-4);
    for (e, ratio) in energies.iter().zip(&ratios) {
        active.push(*e >= floor && *ratio >= 0.45);
    }

    // Group active runs >= 0.5 s into voice spans, bridging 0.2 s gaps.
    let mut bridged = active.clone();
    let mut i = 0;
    while i < bridged.len() {
        if !bridged[i] {
            let start = i;
            while i < bridged.len() && !bridged[i] {
                i += 1;
            }
            if i - start <= 2 && start > 0 && i < bridged.len() {
                for slot in &mut bridged[start..i] {
                    *slot = true;
                }
            }
        } else {
            i += 1;
        }
    }

    let mut spans = Vec::new();
    let mut idx = 0;
    while idx < bridged.len() {
        if bridged[idx] {
            let start = idx;
            while idx < bridged.len() && bridged[idx] {
                idx += 1;
            }
            if idx - start >= 5 {
                let from = begins_at + (start * hop) as f64 / r;
                let to = begins_at + ((idx * hop).min(mono.len())) as f64 / r;
                spans.push(Voice { from, to, certainty: 0.35 });
            }
        } else {
            idx += 1;
        }
    }
    spans
}
