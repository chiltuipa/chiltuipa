//! Side-by-side comparison of mixless and chilpa-chiltuipa-dj-plan on synthetic song pairs.
mod common;
use chilpa_chiltuipa_dj_plan::{plan as dj_plan, EndingKind, Place};
use chilpa_chiltuipa_mixless::{
    from_mixplan, plan_pair, AnalysisOptions, PerformanceOffset, Planner, PlannerOptions, Untranslated,
};
use common::{check_rules, Made};

struct Case {
    name: &'static str,
    old: Made,
    new: Made,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "steady 120->122 same key",
            old: Made { id: 1, bpm: 120.0, key: 0, ..Made::default() },
            new: Made { id: 2, bpm: 122.0, key: 0, ..Made::default() },
        },
        Case {
            name: "steady 120->126 clash key",
            old: Made { id: 1, bpm: 120.0, key: 0, after_voice: 0, ..Made::default() },
            new: Made { id: 2, bpm: 126.0, key: 6, before_voice: 0, ..Made::default() },
        },
        Case {
            name: "steady far tempo 120->90",
            old: Made { id: 1, bpm: 120.0, key: 0, after_voice: 0, ..Made::default() },
            new: Made { id: 2, bpm: 90.0, key: 6, ..Made::default() },
        },
        Case {
            name: "half/double 160->80",
            old: Made { id: 1, bpm: 160.0, key: 0, ..Made::default() },
            new: Made { id: 2, bpm: 80.0, key: 0, ..Made::default() },
        },
        Case {
            name: "live drummer drifts (35ms)",
            old: Made { id: 1, bpm: 120.0, key: 0, jitter_sec: 0.035, ..Made::default() },
            new: Made { id: 2, bpm: 122.0, key: 0, ..Made::default() },
        },
        Case {
            name: "no sure beat -> steady",
            old: Made { id: 1, bpm: 120.0, key: 0, no_beat: true, ..Made::default() },
            new: Made { id: 2, bpm: 122.0, key: 0, ..Made::default() },
        },
        Case {
            name: "long quiet intro (8 bars -14dB)",
            old: Made { id: 1, bpm: 120.0, key: 0, ..Made::default() },
            new: Made { id: 2, bpm: 120.0, key: 0, bare_bars: 8, intro_drop_db: 14.0, ..Made::default() },
        },
        Case {
            name: "bare intro (4 bars -8dB)",
            old: Made { id: 1, bpm: 120.0, key: 0, ..Made::default() },
            new: Made { id: 2, bpm: 120.0, key: 0, bare_bars: 4, intro_drop_db: 8.0, ..Made::default() },
        },
        Case {
            name: "singing up to last second",
            old: Made { id: 1, bpm: 120.0, key: 0, sing_to_end: true, after_voice: 0, ..Made::default() },
            new: Made { id: 2, bpm: 120.0, key: 0, before_voice: 0, ..Made::default() },
        },
        Case {
            name: "cold hit ending clash key",
            old: Made { id: 1, bpm: 120.0, key: 0, ending: EndingKind::Hit, ..Made::default() },
            new: Made { id: 2, bpm: 122.0, key: 6, ..Made::default() },
        },
        Case {
            name: "long chord ending same key",
            old: Made { id: 1, bpm: 120.0, key: 0, ending: EndingKind::LongChord, ..Made::default() },
            new: Made { id: 2, bpm: 122.0, key: 0, ..Made::default() },
        },
        Case {
            name: "same album consecutive",
            old: Made { id: 1, bpm: 120.0, key: 0, album: Some(Place { album: 1, number: 1 }), ..Made::default() },
            new: Made { id: 2, bpm: 140.0, key: 6, album: Some(Place { album: 1, number: 2 }), ..Made::default() },
        },
        Case {
            name: "as_is classical/spoken",
            old: Made { id: 1, bpm: 120.0, key: 0, as_is: true, ..Made::default() },
            new: Made { id: 2, bpm: 120.0, key: 0, ..Made::default() },
        },
    ]
}

#[test]
fn side_by_side_comparison() {
    let opts = AnalysisOptions::default();
    let po = PlannerOptions::default();
    let po_shift = PlannerOptions { harmonic_key_shift: true, ..PlannerOptions::default() };

    println!("\n=== SIDE-BY-SIDE: HONEST SongNotes -> mixless vs dj-plan ===");
    println!(
        "{:<32} | {:<26} | {:<22} | {:<24} | mixless+shift",
        "case", "dj-plan (kind/len/viol)", "mixless honest", "mixless enriched"
    );
    for c in cases() {
        let old = c.old.song();
        let new = c.new.song();

        let ours = dj_plan(&[old.clone(), new.clone()], &[]).plans.remove(0);
        let ours_viol = check_rules(&old, &new, &ours.change, false);
        let ours_len = ours.change.leave.end - ours.change.leave.begin;

        let ml = plan_pair(&old, &new, &opts, &po).unwrap();
        let ml_pitch = ml.untranslated.contains(&Untranslated::PitchShift);
        let ml_viol = check_rules(&old, &new, &ml.plan.change, ml_pitch);
        let ml_len = ml.plan.change.leave.end - ml.plan.change.leave.begin;

        let oa = c.old.enriched_analysis();
        let na = c.new.enriched_analysis();
        let planner = Planner::with_options(po.clone());
        let mp_enr = planner.plan_pair(&oa, &na, &[], &[], PerformanceOffset::identity(), PerformanceOffset::identity());
        let ml_enr = from_mixplan(&old, &new, &oa, &na, &mp_enr);
        let enr_viol = check_rules(&old, &new, &ml_enr.plan.change, ml_enr.untranslated.contains(&Untranslated::PitchShift));
        let enr_len = ml_enr.plan.change.leave.end - ml_enr.plan.change.leave.begin;

        let ml_sh = plan_pair(&old, &new, &opts, &po_shift).unwrap();
        let sh_pitch = ml_sh.untranslated.contains(&Untranslated::PitchShift);

        println!(
            "{:<32} | {:?} {:.1}s {:?} | {:?}/{:?} {:.1}s {:?} | {:?}/{:?} {:.1}s {:?} | {:?} pitch={}",
            c.name,
            ours.change.kind,
            ours_len,
            ours_viol.0,
            ml.strategy,
            ml.plan.change.kind,
            ml_len,
            ml_viol.0,
            ml_enr.strategy,
            ml_enr.plan.change.kind,
            enr_len,
            enr_viol.0,
            ml_sh.strategy,
            sh_pitch,
        );
        if ml.strategy.is_none() || !ml_viol.0.is_empty() || !enr_viol.0.is_empty() {
            println!(
                "  detail: last={:.2}s ml_leave=[{:.2},{:.2}] enr_leave=[{:.2},{:.2}] warns={:?}",
                old.notes.marks.last_sound.map_or(old.length, |m| m.time),
                ml.plan.change.leave.begin,
                ml.plan.change.leave.end,
                ml_enr.plan.change.leave.begin,
                ml_enr.plan.change.leave.end,
                ml.warnings
            );
        }
    }
}
