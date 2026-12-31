//! Wrapper around `mixless_mixplan::order::best_cycle` for ordering a list of songs.
use chilpa_chiltuipa_dj_plan::Song;
use mixless_mixplan::{order::best_cycle, PlannerOptions};
use mixless_protocol::TrackAnalysis;

use crate::error::Result;
use crate::from_notes::{to_analysis, AnalysisOptions};

/// Orders `songs` using mixless's cycle planner (`best_cycle`), returning indices into `songs`.
pub fn order_songs(songs: &[Song], opts: &AnalysisOptions, planner_opts: &PlannerOptions) -> Result<Vec<usize>> {
    let analyses: Vec<TrackAnalysis> = songs.iter().map(|s| Ok(to_analysis(s, opts)?.analysis)).collect::<Result<_>>()?;
    let refs: Vec<&TrackAnalysis> = analyses.iter().collect();
    Ok(best_cycle(&refs, planner_opts))
}
