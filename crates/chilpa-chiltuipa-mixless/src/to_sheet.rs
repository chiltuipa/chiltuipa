//! Translates `mixless_protocol::MixPlan` back into `chilpa_chiltuipa_dj_plan` types.
//!
//! Features of `MixPlan` that `MixSheet` cannot represent are listed explicitly in
//! [`PlanReport::untranslated`]. Violations of chiltuipa's #445 rules (tempo stretch over
//! 5 % / 10 %, pitch shift, failure reasons) are reported in [`PlanReport::warnings`].
use core::fmt;
use chilpa_chiltuipa_dj_plan::{Change, Enter, Kind, Leave, MixSheet, Plan, Point, Reason, SheetSong, Song, LOUDNESS, STRETCH_MOST};
use mixless_protocol::{BarMap, MixPlan, PerformanceOffset, Polyline, StrategyId, TrackAnalysis};

/// A feature present in a `MixPlan` that cannot be represented in `MixSheet` / `Change`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Untranslated {
    EqCurves,
    FilterCurves,
    FxSends,
    InsertFx,
    LoopOp,
    ScratchOp,
    DrumBuild,
    StemAutomation,
    PitchShift,
    Stages,
    CarriedOffsets,
    FailureReason,
}

impl fmt::Display for Untranslated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Untranslated::EqCurves => "3-band isolator EQ curves (eq_a/eq_b) have no field in MixSheet",
            Untranslated::FilterCurves => "LP/HP filter curves (filter_a/filter_b) have no field in MixSheet",
            Untranslated::FxSends => "FX send curves and send_fx tail effects have no field in MixSheet",
            Untranslated::InsertFx => "beat-repeat insert effect (insert_a) has no field in MixSheet",
            Untranslated::LoopOp => "deck loop operations (loop_a/loop_b) have no field in MixSheet",
            Untranslated::ScratchOp => "scratch/spinback/tape-stop operations have no field in MixSheet",
            Untranslated::DrumBuild => "single-hit drum build has no field in MixSheet",
            Untranslated::StemAutomation => "stem mix envelopes (4- or 6-stem) have no field in MixSheet",
            Untranslated::PitchShift => "pitch shifting (pitch_a/pitch_b/varispeed) has no field in MixSheet",
            Untranslated::Stages => "MixStage labels have no field in MixSheet",
            Untranslated::CarriedOffsets => "carried outgoing/incoming offsets have no field in MixSheet",
            Untranslated::FailureReason => "mixless failure_reason has no dedicated field in Plan",
        };
        f.write_str(text)
    }
}

/// Translated plan along with untranslated features and rule warnings.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanReport {
    pub plan: Plan,
    pub strategy: Option<StrategyId>,
    pub score: Option<f32>,
    pub used_fallback: bool,
    pub untranslated: Vec<Untranslated>,
    pub warnings: Vec<String>,
}

/// Translated queue plan and mix sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct SetReport {
    pub sheet: MixSheet,
    pub plans: Vec<PlanReport>,
}

fn db_to_lin(db: f32) -> f64 {
    if !db.is_finite() || db <= -90.0 {
        0.0
    } else {
        10.0f64.powf(f64::from(db) / 20.0)
    }
}

fn lane_non_default(lane: &Polyline, default_val: f32, eps: f32) -> bool {
    lane.nodes.iter().any(|&(_, v)| (v - default_val).abs() > eps)
}

fn map_kind(strategy: Option<StrategyId>, bar_map: BarMap, failed: bool) -> Kind {
    if failed {
        return Kind::Fade;
    }
    let Some(strategy) = strategy else { return Kind::Fade };
    if matches!(bar_map, BarMap::TwoToOne { .. })
        && !matches!(
            strategy,
            StrategyId::DryCut
                | StrategyId::DropCut
                | StrategyId::ScratchCut
                | StrategyId::Spinback
                | StrategyId::TapeStop
                | StrategyId::FallbackSwapFilter
        )
    {
        return Kind::HalfOrDouble;
    }
    match strategy {
        StrategyId::DryCut | StrategyId::DropCut | StrategyId::ScratchCut | StrategyId::Spinback | StrategyId::TapeStop => {
            Kind::CleanCut
        }
        StrategyId::EchoOut => Kind::EchoAndDrop,
        StrategyId::BassSwap | StrategyId::StemSwap | StrategyId::VocalRide => Kind::BassHandover,
        StrategyId::PhraseBlend
        | StrategyId::BreakToIntro
        | StrategyId::FilterSweep
        | StrategyId::EnergyHold
        | StrategyId::LoopConstruct
        | StrategyId::LoopOut
        | StrategyId::BuildRoll => Kind::LongBlend,
        StrategyId::FallbackSwapFilter => Kind::Fade,
    }
}

fn map_reason(kind: Kind, strategy: Option<StrategyId>, bars: u16, old_bpm: f64, new_bpm: f64, failed: bool) -> Reason {
    if failed {
        return Reason::NothingFits;
    }
    match kind {
        Kind::HalfOrDouble => Reason::TwiceTheTempo { bars: usize::from(bars) },
        Kind::LongBlend | Kind::BassHandover => Reason::TogetherFor { bars: usize::from(bars) },
        Kind::CleanCut => Reason::StraightOver { line: false },
        Kind::EchoAndDrop => Reason::FarTempos { old: old_bpm, new: new_bpm },
        Kind::Fade if strategy == Some(StrategyId::FallbackSwapFilter) => Reason::NothingFits,
        Kind::Fade => Reason::NotSure,
        Kind::LastHit => Reason::LastHit,
        Kind::Joined => Reason::SameAlbum,
    }
}

/// Converts a `mixless_protocol::MixPlan` into a [`PlanReport`] containing our `Plan` and `Change`.
pub fn from_mixplan(
    old: &Song,
    new: &Song,
    analysis_old: &TrackAnalysis,
    analysis_new: &TrackAnalysis,
    mp: &MixPlan,
) -> PlanReport {
    let mut untranslated = Vec::new();
    let mut warnings = Vec::new();

    if lane_non_default(&mp.lanes.eq_a.low, 0.0, 0.05)
        || lane_non_default(&mp.lanes.eq_a.mid, 0.0, 0.05)
        || lane_non_default(&mp.lanes.eq_a.high, 0.0, 0.05)
        || lane_non_default(&mp.lanes.eq_b.low, 0.0, 0.05)
        || lane_non_default(&mp.lanes.eq_b.mid, 0.0, 0.05)
        || lane_non_default(&mp.lanes.eq_b.high, 0.0, 0.05)
    {
        untranslated.push(Untranslated::EqCurves);
    }
    if lane_non_default(&mp.lanes.filter_a.lp_hz, 20_000.0, 100.0)
        || lane_non_default(&mp.lanes.filter_a.hp_hz, 20.0, 5.0)
        || lane_non_default(&mp.lanes.filter_b.lp_hz, 20_000.0, 100.0)
        || lane_non_default(&mp.lanes.filter_b.hp_hz, 20.0, 5.0)
    {
        untranslated.push(Untranslated::FilterCurves);
    }
    if mp.send_fx.is_some()
        || lane_non_default(&mp.lanes.fx_send_a, 0.0, 0.01)
        || lane_non_default(&mp.lanes.fx_send_b, 0.0, 0.01)
    {
        untranslated.push(Untranslated::FxSends);
    }
    if mp.insert_a.is_some() {
        untranslated.push(Untranslated::InsertFx);
    }
    if mp.lanes.loop_a.is_some() || mp.lanes.loop_b.is_some() {
        untranslated.push(Untranslated::LoopOp);
    }
    if mp.lanes.scratch_a.is_some() || mp.lanes.scratch_b.is_some() {
        untranslated.push(Untranslated::ScratchOp);
    }
    if mp.drum_build.is_some() {
        untranslated.push(Untranslated::DrumBuild);
    }
    if mp.stem_mix.is_some() || mp.six_stem_mix.is_some() || mp.requires_stems {
        untranslated.push(Untranslated::StemAutomation);
    }
    if mp.incoming_varispeed
        || lane_non_default(&mp.lanes.pitch_a, 0.0, 0.01)
        || lane_non_default(&mp.lanes.pitch_b, 0.0, 0.01)
    {
        untranslated.push(Untranslated::PitchShift);
        warnings.push("mixless plan changes pitch (against rule 6 of #445)".to_string());
    }
    if !mp.stages.is_empty() {
        untranslated.push(Untranslated::Stages);
    }
    let id = PerformanceOffset::identity();
    if (mp.outgoing_offset.rate - id.rate).abs() > 1e-4
        || mp.outgoing_offset.pitch_semitones.abs() > 1e-4
        || (mp.incoming_offset_end.rate - id.rate).abs() > 1e-4
        || mp.incoming_offset_end.pitch_semitones.abs() > 1e-4
    {
        untranslated.push(Untranslated::CarriedOffsets);
    }

    let failed = mp.failure_reason.is_some() || mp.summary.is_none();
    if let Some(reason) = &mp.failure_reason {
        untranslated.push(Untranslated::FailureReason);
        warnings.push(format!("mixless failed to plan: {reason}"));
    }

    let strategy = mp.summary.as_ref().map(|s| s.strategy);
    let score = mp.summary.as_ref().map(|s| s.score);
    let used_fallback = mp.summary.as_ref().is_some_and(|s| s.used_fallback);
    let bars = mp.summary.as_ref().map_or(0, |s| s.length_bars);
    let kind = map_kind(strategy, mp.bar_map, failed);
    let why = map_reason(
        kind,
        strategy,
        bars,
        f64::from(analysis_old.tempo.global_bpm),
        f64::from(analysis_new.tempo.global_bpm),
        failed,
    );

    let begin = f64::from(mp.t_in_a).clamp(0.0, old.length);
    let end = f64::from(mp.t_out_a).clamp(begin, old.length);
    let gone = (end - begin).max(0.0);
    let from = f64::from(mp.t_in_b).clamp(0.0, new.length);
    let raw_after = if mp.clock.nodes.is_empty() { 0.0 } else { f64::from(mp.clock.sample(mp.incoming_start_bar)) };
    let after = if raw_after > gone {
        warnings.push(format!("mixless incoming_start_bar time {raw_after:.2}s exceeds overlap {gone:.2}s; clamped"));
        gone
    } else {
        raw_after.max(0.0)
    };
    let bass = mp.handoff_bar.map(|b| f64::from(mp.clock.sample(b)).clamp(after, gone));

    let (leave_gain, enter_gain, speed) = sample_curves(mp, gone, &mut warnings);
    let mut reason_text = match strategy {
        Some(s) => format!("mixless {s:?} ({bars} bars): {why}"),
        None => match &mp.failure_reason {
            Some(msg) => format!("mixless failed: {msg}"),
            None => why.to_string(),
        },
    };
    if failed {
        reason_text.push_str(" Another song in between would fit better.");
    }

    let free = f64::from(mp.t_end_b).clamp(from, new.length);
    let change = Change {
        kind,
        reason: reason_text,
        leave: Leave { begin, end, gain: leave_gain },
        enter: Enter { after, from, gain: enter_gain, speed },
        bass,
        repeats: Vec::new(),
    };
    PlanReport {
        plan: Plan { old: old.id, new: new.id, change, why, between: failed, free },
        strategy,
        score,
        used_fallback,
        untranslated,
        warnings,
    }
}

fn sample_curves(mp: &MixPlan, gone: f64, warnings: &mut Vec<String>) -> (Vec<Point>, Vec<Point>, Vec<Point>) {
    let mut leave_gain = Vec::new();
    let mut enter_gain = Vec::new();
    let mut speed = Vec::new();
    let mut max_stretch = 0.0f64;

    for &(bar, sec_f32) in &mp.clock.nodes {
        let sec = f64::from(sec_f32);
        if !sec.is_finite() || sec < 0.0 {
            continue;
        }
        let xf = f64::from(mp.lanes.xfader.sample(bar)).clamp(-1.0, 1.0);
        let p = (xf + 1.0) * 0.5;
        let ga = (1.0 - p).sqrt() * db_to_lin(mp.lanes.gain_a.sample(bar));
        let gb = p.sqrt() * db_to_lin(mp.lanes.gain_b.sample(bar));
        if sec <= gone + 1e-6 && leave_gain.last().is_none_or(|prev: &Point| sec > prev.at) {
            leave_gain.push(Point { at: sec.min(gone), value: ga.clamp(0.0, 1.0) });
        }
        if enter_gain.last().is_none_or(|prev: &Point| sec > prev.at) {
            enter_gain.push(Point { at: sec, value: gb.clamp(0.0, 1.0) });
        }
        let rate = f64::from(mp.lanes.rate_b.sample(bar));
        if rate.is_finite() && rate > 0.0 && speed.last().is_none_or(|prev: &Point| sec > prev.at) {
            max_stretch = max_stretch.max((rate - 1.0).abs());
            speed.push(Point { at: sec, value: rate });
        }
    }

    if max_stretch > STRETCH_MOST {
        warnings.push(format!("mixless stretches incoming tempo by {:.2}% (above 5% rule 6 limit)", max_stretch * 100.0));
    }
    if speed.iter().all(|p| (p.value - 1.0).abs() < 1e-5) {
        speed.clear();
    }
    (leave_gain, enter_gain, speed)
}

/// Song gain from whole-song loudness, matching `chilpa-chiltuipa-dj-plan`.
pub(crate) fn song_gain(song: &Song) -> f64 {
    let loudness = song.notes.loudness.filter(|l| (-70.0..=10.0).contains(l)).unwrap_or(-9.0);
    10.0f64.powf((LOUDNESS - loudness) / 20.0).min(1.0)
}

/// Helper to build a `SheetSong` from a `Song`.
pub(crate) fn sheet_song(song: &Song) -> SheetSong {
    SheetSong { file: song.file.clone(), duration: Some(song.length), gain: song_gain(song) }
}
