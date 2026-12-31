//! Bridge between chiltuipa's DJ format (`SongNotes`, `MixSheet`, `Plan`) and the vendored
//! `mixless-protocol` and `mixless-mixplan` planner crates (MPL-2.0, see `vendor/NOTICE`).
//!
//! What `SongNotes` does not know stays unknown and is listed in [`AnalysisReport::gaps`].
//! What `MixSheet` cannot express from a `MixPlan` is listed in [`PlanReport::untranslated`].
//! This crate opens no file, makes no sound, and touches no network.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing))]

mod error;
mod from_notes;
mod order;
mod to_sheet;

pub use error::{Error, Result};
pub use from_notes::{to_analysis, AnalysisOptions, AnalysisReport, Gap};
pub use mixless_mixplan::{order::best_cycle, Planner, PlannerOptions};
pub use mixless_protocol::{MixPlan, PerformanceOffset, StrategyId, TrackAnalysis};
pub use order::order_songs;
pub use to_sheet::{from_mixplan, PlanReport, SetReport, Untranslated};

use chilpa_chiltuipa_dj_plan::{MixSheet, Song};

/// Plans a single pair `(old, new)` using mixless and translates the result back into a [`PlanReport`].
pub fn plan_pair(
    old: &Song,
    new: &Song,
    opts: &AnalysisOptions,
    planner_opts: &PlannerOptions,
) -> Result<PlanReport> {
    let old_a = to_analysis(old, opts)?.analysis;
    let new_a = to_analysis(new, opts)?.analysis;
    let planner = Planner::with_options(planner_opts.clone());
    let mp = planner.plan_pair(&old_a, &new_a, &[], &[], PerformanceOffset::identity(), PerformanceOffset::identity());
    Ok(from_mixplan(old, new, &old_a, &new_a, &mp))
}

/// Plans every adjacent pair of `songs` in order using mixless, returning a [`SetReport`].
pub fn plan_queue(songs: &[Song], opts: &AnalysisOptions, planner_opts: &PlannerOptions) -> Result<SetReport> {
    let analyses: Vec<TrackAnalysis> = songs.iter().map(|s| Ok(to_analysis(s, opts)?.analysis)).collect::<Result<_>>()?;
    let mut sheet = MixSheet { songs: songs.iter().map(to_sheet::sheet_song).collect(), changes: Vec::new() };
    let mut plans = Vec::with_capacity(songs.len().saturating_sub(1));
    let mut recent = planner_opts.recent_strategies.clone();
    let mut offset = PerformanceOffset::identity();
    let mut entry = 0.0f32;
    let mut earliest = 0.0f32;

    for idx in 0..songs.len().saturating_sub(1) {
        let (Some(old), Some(new), Some(old_a), Some(new_a)) =
            (songs.get(idx), songs.get(idx + 1), analyses.get(idx), analyses.get(idx + 1))
        else {
            break;
        };
        let step_planner = Planner::with_options(PlannerOptions {
            recent_strategies: recent.clone(),
            outgoing_entry_sec: entry,
            earliest_outgoing_sec: earliest,
            ..planner_opts.clone()
        });
        let mp = step_planner.plan_pair(old_a, new_a, &[], &[], offset, PerformanceOffset::identity());
        let report = from_mixplan(old, new, old_a, new_a, &mp);
        if let Some(strategy) = report.strategy {
            recent.push(strategy);
        }
        offset = if mp.failure_reason.is_none() { mp.incoming_offset_end } else { PerformanceOffset::identity() };
        entry = if mp.failure_reason.is_none() { mixless_mixplan::established_entry(&mp, new_a) } else { 0.0 };
        earliest = if mp.failure_reason.is_none() { mp.t_end_b } else { 0.0 };
        sheet.changes.push(report.plan.change.clone());
        plans.push(report);
    }
    Ok(SetReport { sheet, plans })
}
