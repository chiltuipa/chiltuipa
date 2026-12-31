//! Thirty songs in any order: a plan without help, and each of its changes keeps the rules.
mod common;
use common::{beats_apart, check, thirty, Chance};
use chilpa_chiltuipa_dj_plan::*;
use std::collections::BTreeMap;

#[test]
fn thirty_songs_in_any_order() {
    let mut seen: BTreeMap<Kind, usize> = BTreeMap::new();
    for seed in 0..40 {
        let mut songs = thirty(seed);
        let mut chance = Chance(seed + 1000);
        for n in (1..songs.len()).rev() { songs.swap(n, chance.roll(n + 1)); }
        let set = plan(&songs, &[]);
        assert_eq!(set, plan(&songs, &[]), "the same songs give the same plan");
        assert_eq!((set.sheet.songs.len(), set.sheet.changes.len(), set.plans.len()), (30, 29, 29));
        let (mut entered, mut free) = (0.0, 0.0);
        for (pair, plan) in songs.windows(2).zip(&set.plans) {
            assert_eq!((plan.old, plan.new), (pair[0].id, pair[1].id));
            assert!(!plan.change.reason.is_empty());
            free = check(&pair[0], &pair[1], &plan.change, entered, free);
            entered = plan.change.enter.from;
            assert!((free - plan.free).abs() < 0.01, "{plan:?}");
            if matches!(plan.why, Reason::TogetherFor { .. } | Reason::TwiceTheTempo { .. }) {
                let mut apart = beats_apart(&pair[0], &pair[1], &plan.change);
                apart.sort_by(f64::total_cmp);
                // Into a song half as fast every second beat stands alone.
                let paired = if plan.change.kind == Kind::HalfOrDouble { apart.len() / 2 } else { apart.len() };
                assert!(paired >= 8 && apart[..paired].iter().all(|a| *a < BEATS_APART), "{plan:?}\n{apart:?}");
            }
            *seen.entry(plan.change.kind).or_default() += 1;
        }
        let kinds: Vec<Kind> = set.plans.iter().map(|p| p.change.kind).collect();
        let plain = |k: Kind| matches!(k, Kind::Fade | Kind::LastHit | Kind::Joined);
        assert!(kinds.windows(2).all(|w| plain(w[0]) || w[0] != w[1]), "{kinds:?}");
        let showy = |k: &Kind| matches!(k, Kind::EchoAndDrop | Kind::HalfOrDouble);
        assert!(kinds.windows(3).all(|w| w.iter().filter(|k| showy(k)).count() <= 1), "{kinds:?}");
    }
    println!("{seen:?}");
    assert_eq!(seen.len(), 8, "every kind comes up: {seen:?}");
}
