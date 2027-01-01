// SPDX-License-Identifier: MPL-2.0
// Origin: mixless (https://github.com/backrunner/mixless, commit 5896796a49b47b9653c969c724ac32d120c64621), crates/mixless-mixplan/src/send_fx.rs
// Changes: Replaced mixless_protocol, crate::grid, crate::musical, crate::continuity, crate::score, crate::drops, and PlanContext with crate::protocol, crate::support, and caller-supplied key_match / CutTailFacts; replaced planner-coupled tests with standalone unit tests matching the same contracts; made public.

//! Tail effects on the echo send. A tail only ever carries the outgoing
//! track's last moment under the incoming one; it never replaces the dry
//! signal. An echo repeats on the outgoing beat, so it is used only when both
//! decks share a tempo; across a tempo gap only a rhythm-free reverb is used.
use crate::protocol::{FxKind, MixPlan, MixStage, Polyline, SendFx, TrackAnalysis};
use crate::support::{feature, percussion_only, voice_active, Grid};

/// Feedback level below which a repeat is inaudible under the incoming track.
const SILENT: f32 = 0.001;

/// Caller-supplied facts about a boundary cut, keeping drop detection and key
/// compatibility outside this building block.
#[derive(Debug, Clone, Copy, Default)]
pub struct CutTailFacts {
    pub harmonic: bool,
    pub incoming_is_drop: bool,
    pub dissonance: Option<f32>,
}

pub fn echo(kind: FxKind, beats: f32, feedback: f32, bpm: f32) -> SendFx {
    let period = beats * 60. / bpm.max(40.);
    let repeats = SILENT.ln() / feedback.ln();
    SendFx {
        kind,
        beats,
        feedback,
        decay_seconds: 1.6,
        tail_seconds: (period * repeats).clamp(1., 8.),
    }
}

pub fn reverb(decay_seconds: f32) -> SendFx {
    SendFx {
        kind: FxKind::Space,
        beats: 1.,
        feedback: 0.35,
        decay_seconds,
        tail_seconds: decay_seconds * 1.5,
    }
}

/// Sounding tempos within 8% at the same metre. The echo keeps the master
/// beat, which passes to the incoming deck at the handoff, so a half/double
/// pairing would change the repeat interval in the middle of the tail.
fn locked(outgoing: &TrackAnalysis, incoming: &TrackAnalysis, plan: &MixPlan, rate_b: f32) -> bool {
    let (ga, gb) = (Grid(outgoing), Grid(incoming));
    let a = ga.bpm(ga.beat(plan.t_out_a)) * plan.outgoing_offset.rate;
    let b = gb.bpm(gb.beat(plan.t_in_b)) * rate_b;
    (a / b.max(1e-4) - 1.).abs() <= 0.08
}

fn outgoing_bpm(outgoing: &TrackAnalysis, plan: &MixPlan) -> f32 {
    let ga = Grid(outgoing);
    ga.bpm(ga.beat(plan.t_out_a)) * plan.outgoing_offset.rate
}

/// Whether the outgoing voice sounds while its send rises to the peak, the
/// moment the echo captures; a plan that only sends the incoming deck reads
/// the outgoing last moment.
fn sung_into_send(outgoing: &TrackAnalysis, plan: &MixPlan) -> bool {
    let nodes = &plan.lanes.fx_send_a.nodes;
    let Some(peak) = nodes
        .iter()
        .enumerate()
        .max_by(|x, y| x.1 .1.total_cmp(&y.1 .1))
        .filter(|(_, p)| p.1 > 0.)
        .map(|(i, _)| i)
    else {
        return voice_active(outgoing, plan.t_out_a - 0.25) > 0.35;
    };
    let rise = nodes[..peak]
        .iter()
        .rposition(|p| p.1 <= 0.)
        .map_or(0., |i| nodes[i].0);
    let end = nodes[peak].0;
    (0..=8).any(|i| {
        let bar = rise + (end - rise) * i as f32 / 8.;
        voice_active(outgoing, plan.outgoing_source.sample(bar)) > 0.35
    })
}

/// Choose the effect for a plan that already sends the outgoing deck.
/// A sung tail stays intelligible through a low-cut echo; an instrumental
/// tail sits darker under the incoming highs.
/// `key_match` is `(compatibility, semitone_shift, reliable)`.
pub fn arrange(
    outgoing: &TrackAnalysis,
    incoming: &TrackAnalysis,
    plan: &mut MixPlan,
    rate_b: f32,
    key_match: (f32, f32, bool),
) {
    // An effect tail is still a tonal overlap, including after the dry A
    // fader has closed. Do not let an already selected effect bypass harmony.
    let tail = plan.send_fx.map_or(4., |fx| fx.tail_seconds);
    let ra = ((plan.t_out_a - 2.).max(plan.t_in_a), plan.t_out_a);
    let rb = (
        plan.t_in_b,
        (plan.t_end_b + tail * plan.incoming_offset_end.rate).min(incoming.duration_sec),
    );
    let (key, shift, reliable) = key_match;
    if !(reliable && key >= 0.85 && shift == 0.)
        && !percussion_only(outgoing, ra.0, ra.1)
        && !percussion_only(incoming, rb.0, rb.1)
    {
        plan.send_fx = None;
        plan.lanes.fx_send_a = Polyline::constant(0.);
        plan.lanes.fx_send_b = Polyline::constant(0.);
        return;
    }
    if plan.send_fx.is_some()
        || !plan
            .lanes
            .fx_send_a
            .nodes
            .iter()
            .chain(&plan.lanes.fx_send_b.nodes)
            .any(|(_, v)| *v > 0.)
    {
        return;
    }
    let sung = sung_into_send(outgoing, plan);
    plan.send_fx = Some(if locked(outgoing, incoming, plan, rate_b) {
        echo(
            if sung {
                FxKind::LowCutEcho
            } else {
                FxKind::DubEcho
            },
            0.75,
            0.45,
            outgoing_bpm(outgoing, plan),
        )
    } else {
        reverb(2.5)
    });
}

/// A boundary cut can let the outgoing track's last beat ring out under the
/// incoming one instead of stopping dead. Returns false, leaving the cut dry,
/// when a tail would blunt an incoming drop or clash with incoming material.
pub fn cut_tail(
    outgoing: &TrackAnalysis,
    incoming: &TrackAnalysis,
    plan: &mut MixPlan,
    rate_b: f32,
    facts: CutTailFacts,
) -> bool {
    let gb = Grid(incoming);
    if facts.incoming_is_drop {
        return false;
    }
    let entry_bar = gb
        .sec(gb.beat(plan.t_in_b) + gb.meter())
        .min(incoming.duration_sec);
    let incoming_voice = (0..8)
        .map(|i| {
            voice_active(
                incoming,
                plan.t_in_b + (entry_bar - plan.t_in_b) * (i as f32 + 0.5) / 8.,
            )
        })
        .fold(0., f32::max);
    let outgoing_voice = voice_active(outgoing, plan.t_out_a - 0.25);
    let fx = if facts.harmonic
        && outgoing_voice > 0.35
        && incoming_voice < 0.35
        && locked(outgoing, incoming, plan, rate_b)
    {
        // Throw the last sung word: repeats land on the shared beat.
        echo(FxKind::LowCutEcho, 1., 0.4, outgoing_bpm(outgoing, plan))
    } else if incoming_voice < 0.35
        && (facts.harmonic
            || percussion_only(incoming, plan.t_in_b, entry_bar)
            || percussion_only(
                outgoing,
                (plan.t_out_a - 1.5).max(plan.t_in_a),
                plan.t_out_a,
            )
            || facts.dissonance.is_some_and(|d| d <= 0.165))
        && feature(outgoing, plan.t_out_a - 0.01).is_some_and(|f| f.rms > 0.001)
    {
        reverb(if facts.harmonic { 2.5 } else { 1.8 })
    } else {
        return false;
    };
    // The cut sits at `start`, the incoming launch. Send only its last beat.
    let n = plan.incoming_start_bar;
    let beat = 1. / Grid(outgoing).meter();
    if n < beat {
        return false;
    }
    let peak = if fx.kind == FxKind::Space { 0.35 } else { 0.3 };
    plan.lanes.fx_send_a = Polyline {
        nodes: vec![(0., 0.), (n - beat, 0.), (n - beat * 0.25, peak), (n, 0.)],
    };
    plan.send_fx = Some(fx);
    plan.stages = vec![
        MixStage {
            start_bar: 0.,
            end_bar: n,
            label: "Outgoing plays to the phrase end".into(),
        },
        MixStage {
            start_bar: n,
            end_bar: plan.clock.nodes.last().map_or(n, |p| p.0).max(n + 0.01),
            label: if fx.kind == FxKind::Space {
                "Cut with reverb tail"
            } else {
                "Cut with echo throw"
            }
            .into(),
        },
    ];
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::SectionLabel as S;

    #[test]
    fn echo_tails_stop_ringing_within_bounds() {
        let fx = echo(FxKind::LowCutEcho, 0.75, 0.45, 128.);
        assert!(fx.valid());
        assert!(fx.tail_seconds >= 1. && fx.tail_seconds <= 8.);
        assert!(reverb(2.5).valid());
    }

    #[test]
    fn arrange_clears_send_when_key_does_not_match() {
        let a = crate::support::test_track(120., S::Outro, 32, 0.9, 0.2);
        let b = crate::support::test_track(120., S::Intro, 32, 0.9, 0.2);
        let mut plan = MixPlan {
            t_in_a: 0.,
            t_out_a: 8.,
            t_in_b: 0.,
            t_end_b: 8.,
            send_fx: Some(reverb(2.5)),
            ..Default::default()
        };
        plan.lanes.fx_send_a = Polyline::constant(0.3);
        arrange(&a, &b, &mut plan, 1.0, (0.2, 3.0, true));
        assert!(plan.send_fx.is_none());
        assert_eq!(plan.lanes.fx_send_a.sample(0.), 0.);
        assert_eq!(plan.lanes.fx_send_b.sample(0.), 0.);
    }

    #[test]
    fn cut_tail_stays_dry_on_drop_and_uses_reverb_across_tempo_gap() {
        let mut a = crate::support::test_track(128., S::Outro, 32, 0.9, 0.2);
        for bar in &mut a.bars {
            bar.vocal_presence = 0.9;
            bar.vocal_confidence = Some(0.9);
        }
        let b_gap = crate::support::test_track(105., S::Intro, 32, 0.8, 0.2);
        let mut plan = MixPlan {
            t_in_a: 0.,
            t_out_a: 8.,
            t_in_b: 0.,
            t_end_b: 8.,
            incoming_start_bar: 1.0,
            clock: Polyline {
                nodes: vec![(0., 0.), (1., 1.875)],
            },
            ..Default::default()
        };
        assert!(!cut_tail(
            &a,
            &b_gap,
            &mut plan,
            1.0,
            CutTailFacts {
                harmonic: true,
                incoming_is_drop: true,
                dissonance: None,
            }
        ));
        assert!(plan.send_fx.is_none());

        assert!(cut_tail(
            &a,
            &b_gap,
            &mut plan,
            1.0,
            CutTailFacts {
                harmonic: true,
                incoming_is_drop: false,
                dissonance: None,
            }
        ));
        assert_eq!(plan.send_fx.unwrap().kind, FxKind::Space);

        let b_same = crate::support::test_track(128., S::Intro, 32, 0.8, 0.2);
        plan.send_fx = None;
        assert!(cut_tail(
            &a,
            &b_same,
            &mut plan,
            1.0,
            CutTailFacts {
                harmonic: true,
                incoming_is_drop: false,
                dissonance: None,
            }
        ));
        assert_eq!(plan.send_fx.unwrap().kind, FxKind::LowCutEcho);
    }
}
