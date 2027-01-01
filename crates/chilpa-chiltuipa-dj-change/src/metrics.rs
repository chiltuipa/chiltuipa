//! Per-step wall time, CPU time, peak memory (`VmHWM` reset via `/proc/self/clear_refs`),
//! and resident memory kept after each step.

use serde::{Deserialize, Serialize};
use std::fs;
use std::time::Instant;

/// Metrics captured for a single pipeline step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepCost {
    pub step: String,
    pub wall_ms: f64,
    pub cpu_ms: f64,
    /// Peak RSS during this step (`VmHWM` after resetting `/proc/self/clear_refs` with `5`).
    pub vmhwm_step_kb: u64,
    /// Resident memory kept after the step's temporaries and models were dropped.
    pub vmrss_after_kb: u64,
    /// Whether `/proc/self/clear_refs` accepted `"5"` for this step.
    pub clear_refs_ok: bool,
    /// Extra detail about how the step ran (model path, fallback, chunks, etc.).
    pub note: String,
    /// Whether this step ran inside a `--helper` child process.
    pub helper: bool,
}

/// Top-level JSON report written by `--json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostReport {
    pub arch: String,
    pub os: String,
    pub song_a: String,
    pub song_b: String,
    pub duration_a_s: f64,
    pub duration_b_s: f64,
    pub rate_a: u32,
    pub rate_b: u32,
    pub threads: usize,
    pub helper_mode: bool,
    pub analyze_a: bool,
    pub audio_fmt: String,
    pub sep_seconds: f64,
    pub sep_chunk_seconds: f64,
    pub sep_border_pad: bool,
    pub sep_step_samples: Option<usize>,
    pub sep_fade_samples: Option<usize>,
    pub sep_hann_fade: bool,
    pub beats_window_s: f64,
    pub share_spec: bool,
    pub order: String,
    pub total_wall_ms: f64,
    pub total_cpu_ms: f64,
    pub overall_vmhwm_kb: u64,
    pub max_step_vmhwm_kb: u64,
    pub end_vmrss_kb: u64,
    pub plan_kind: String,
    pub plan_reason: String,
    pub mix_sheet_valid: bool,
    pub gate_verdict: String,
    pub lifted_line: Option<LiftedSummary>,
    pub steps: Vec<StepCost>,
}

/// Summary of the lifted line chosen and placed (if any).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiftedSummary {
    pub from_s: f64,
    pub to_s: f64,
    pub target_start_s: f64,
    pub tempo_ratio: f64,
    pub key_shift: i32,
    pub score: f32,
}

/// Reads a numeric kilobyte field (`VmHWM:` or `VmRSS:`) from `/proc/self/status`.
pub fn read_status_kb(field: &str) -> u64 {
    let Ok(text) = fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(field) {
            if let Some(val) = rest.split_whitespace().next() {
                if let Ok(n) = val.parse::<u64>() {
                    return n;
                }
            }
        }
    }
    0
}

/// Reads total process CPU time (utime + stime) in milliseconds from `/proc/self/stat`.
pub fn read_cpu_ms() -> f64 {
    let Ok(stat) = fs::read_to_string("/proc/self/stat") else {
        return 0.0;
    };
    let Some(close) = stat.rfind(')') else {
        return 0.0;
    };
    let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    // After ')': field 0 is state (3), field 11 is utime (14), field 12 is stime (15).
    let utime: u64 = fields.get(11).and_then(|s| s.parse().ok()).unwrap_or(0);
    let stime: u64 = fields.get(12).and_then(|s| s.parse().ok()).unwrap_or(0);
    // Standard Linux USER_HZ is 100.
    let hz = 100.0;
    ((utime + stime) as f64) * 1000.0 / hz
}

/// Resets Linux per-process peak RSS (`VmHWM`) by writing `5` to `/proc/self/clear_refs`.
pub fn reset_vmhwm() -> bool {
    fs::write("/proc/self/clear_refs", b"5\n").is_ok()
}

/// Timer handle tracking one step's wall, CPU, and peak RSS.
pub struct StepTimer {
    step: String,
    start_wall: Instant,
    start_cpu_ms: f64,
    clear_refs_ok: bool,
    helper: bool,
}

impl StepTimer {
    pub fn start(step: impl Into<String>) -> Self {
        let clear_refs_ok = reset_vmhwm();
        Self {
            step: step.into(),
            start_wall: Instant::now(),
            start_cpu_ms: read_cpu_ms(),
            clear_refs_ok,
            helper: false,
        }
    }

    pub fn finish(self, note: impl Into<String>) -> StepCost {
        let wall_ms = self.start_wall.elapsed().as_secs_f64() * 1000.0;
        let cpu_ms = (read_cpu_ms() - self.start_cpu_ms).max(0.0);
        let vmhwm_step_kb = read_status_kb("VmHWM:");
        let vmrss_after_kb = read_status_kb("VmRSS:");
        StepCost {
            step: self.step,
            wall_ms,
            cpu_ms,
            vmhwm_step_kb,
            vmrss_after_kb,
            clear_refs_ok: self.clear_refs_ok,
            note: note.into(),
            helper: self.helper,
        }
    }
}
