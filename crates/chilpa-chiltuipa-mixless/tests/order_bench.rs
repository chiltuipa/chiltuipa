//! Measures mixless's `order::best_cycle` on 20, 100, and 500 synthetic songs.
mod common;
use std::time::Instant;

use chilpa_chiltuipa_mixless::{best_cycle, PlannerOptions, TrackAnalysis};
use common::Made;

fn lcg(state: &mut u64) -> usize {
    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    (*state >> 33) as usize
}

fn make_library(count: usize, seed: u64) -> Vec<TrackAnalysis> {
    let mut rng = seed;
    let bpms = [80.0, 88.0, 95.0, 100.0, 110.0, 118.0, 120.0, 122.0, 124.0, 126.0, 128.0, 132.0, 140.0, 160.0, 174.0];
    let keys = [0, 2, 4, 5, 7, 9, 11, 6];
    (0..count)
        .map(|i| {
            let made = Made {
                id: i as u64 + 1,
                bpm: bpms[lcg(&mut rng) % bpms.len()],
                seconds: 180.0 + (lcg(&mut rng) % 90) as f64,
                key: keys[lcg(&mut rng) % keys.len()],
                ..Made::default()
            };
            made.enriched_analysis()
        })
        .collect()
}

fn tempo_jumps(tracks: &[TrackAnalysis], order: &[usize]) -> usize {
    order
        .windows(2)
        .filter(|w| {
            let a = tracks[w[0]].tempo.global_bpm;
            let b = tracks[w[1]].tempo.global_bpm;
            let ratio = a / b;
            let closest = [0.5f32, 1.0, 2.0].into_iter().map(|f| (ratio * f - 1.0).abs()).fold(f32::INFINITY, f32::min);
            closest > 0.08
        })
        .count()
}

#[test]
fn order_benchmark_20_100_500() {
    let opts = PlannerOptions::default();
    for count in [20, 100, 500] {
        let tracks = make_library(count, 42 + count as u64);
        let refs: Vec<&TrackAnalysis> = tracks.iter().collect();
        let before_jumps = tempo_jumps(&tracks, &(0..count).collect::<Vec<_>>());
        let start = Instant::now();
        let order = best_cycle(&refs, &opts);
        let elapsed = start.elapsed();
        let after_jumps = tempo_jumps(&tracks, &order);

        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..count).collect::<Vec<_>>(), "order must be a permutation");

        println!(
            "order.rs n={count:>3}: {:.3}s | tempo jumps (>8%): {before_jumps} -> {after_jumps}",
            elapsed.as_secs_f64()
        );
    }
}
