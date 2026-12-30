use chilpa_chiltuipa_sound::{
    bpm_score, camelot_score, lufs_score, octave_bpm_delta, pick_next, score_transition, Arc, Candidate, DjMeta, Recipe, SoundVec, VECTOR_LEN,
};

fn make_vec(seed: f32) -> SoundVec {
    let mut arr = [0.0f32; VECTOR_LEN];
    // Give timbre bins distinct directions per seed so cosine distance separates them clearly.
    for (i, slot) in arr.iter_mut().enumerate().take(20) {
        *slot = (seed + i as f32 * 0.37).sin();
    }
    for (i, slot) in arr.iter_mut().enumerate().take(32).skip(20) {
        *slot = seed * 0.1 + (i as f32) * 0.05;
    }
    // Normalized chroma peak around pitch class determined by seed.
    let bin = (seed.abs().round() as usize) % 12;
    arr[32 + bin] = 1.0;
    arr[44] = 120.0;
    arr[45] = 0.5;
    arr[46] = 0.2;
    arr[47] = 12.0;
    SoundVec(arr)
}

#[test]
fn camelot_wheel_transitions() {
    // Exact match
    assert!((camelot_score((8, false), (8, false)) - 1.0).abs() < 1e-6);
    assert!((camelot_score((12, true), (12, true)) - 1.0).abs() < 1e-6);

    // Relative major/minor
    assert!((camelot_score((8, false), (8, true)) - 0.85).abs() < 1e-6);
    assert!((camelot_score((1, true), (1, false)) - 0.85).abs() < 1e-6);

    // ±1 wheel step (including wrap-around 12 <-> 1)
    assert!((camelot_score((8, false), (9, false)) - 0.85).abs() < 1e-6);
    assert!((camelot_score((8, false), (7, false)) - 0.85).abs() < 1e-6);
    assert!((camelot_score((12, false), (1, false)) - 0.85).abs() < 1e-6);
    assert!((camelot_score((1, true), (12, true)) - 0.85).abs() < 1e-6);

    // ±2 wheel steps
    assert!((camelot_score((8, false), (10, false)) - 0.55).abs() < 1e-6);
    assert!((camelot_score((1, false), (11, false)) - 0.55).abs() < 1e-6);

    // Opposite side of the wheel
    assert!((camelot_score((8, false), (2, false)) - 0.2).abs() < 1e-6);
    assert!((camelot_score((1, true), (7, true)) - 0.2).abs() < 1e-6);

    // Monotonic drop from same -> ±1 -> ±2 -> opposite
    assert!(camelot_score((5, false), (5, false)) > camelot_score((5, false), (6, false)));
    assert!(camelot_score((5, false), (6, false)) > camelot_score((5, false), (7, false)));
    assert!(camelot_score((5, false), (7, false)) > camelot_score((5, false), (11, false)));

    // Invalid keys return neutral 0.5
    assert!((camelot_score((0, false), (8, false)) - 0.5).abs() < 1e-6);
    assert!((camelot_score((8, false), (13, true)) - 0.5).abs() < 1e-6);
}

#[test]
fn bpm_scoring_octave_aware_across_all_arcs() {
    // Octave folding checks
    assert!((octave_bpm_delta(120.0, 60.0) - 0.0).abs() < 1e-4);
    assert!((octave_bpm_delta(120.0, 62.0) - 4.0).abs() < 1e-4);
    assert!((octave_bpm_delta(60.0, 120.0) - 0.0).abs() < 1e-4);
    assert!((octave_bpm_delta(120.0, 244.0) - 2.0).abs() < 1e-4);

    // Cruise: tight step around 0 BPM; half-time 60 matches 120.
    let cruise_same = bpm_score(120.0, 120.0, Arc::Cruise);
    let cruise_half = bpm_score(120.0, 60.0, Arc::Cruise);
    let cruise_jump = bpm_score(120.0, 134.0, Arc::Cruise);
    assert!((cruise_same - 1.0).abs() < 1e-6);
    assert!((cruise_half - 1.0).abs() < 1e-6);
    assert!(cruise_same > cruise_jump + 0.5);

    // Build: modest climb (+4) beats staying flat (0) and beats dropping (-4).
    let build_up = bpm_score(120.0, 124.0, Arc::Build);
    let build_flat = bpm_score(120.0, 120.0, Arc::Build);
    let build_down = bpm_score(120.0, 116.0, Arc::Build);
    let build_half_up = bpm_score(120.0, 62.0, Arc::Build);
    assert!((build_up - build_half_up).abs() < 1e-6);
    assert!(build_up > build_flat && build_flat > build_down);

    // WindDown: gentle drop (-4) beats staying flat (0) and beats climbing (+4).
    let wind_down = bpm_score(120.0, 116.0, Arc::WindDown);
    let wind_flat = bpm_score(120.0, 120.0, Arc::WindDown);
    let wind_up = bpm_score(120.0, 124.0, Arc::WindDown);
    assert!(wind_down > wind_flat && wind_flat > wind_up);

    // Wander: wider tolerance than Cruise for large BPM changes.
    let wander_jump = bpm_score(120.0, 134.0, Arc::Wander);
    assert!(wander_jump > cruise_jump + 0.4);

    // Invalid BPM returns neutral 0.5
    assert!((bpm_score(0.0, 120.0, Arc::Cruise) - 0.5).abs() < 1e-6);
    assert!((bpm_score(120.0, f32::NAN, Arc::Build) - 0.5).abs() < 1e-6);

    // LUFS score drops smoothly with loudness difference
    assert!((lufs_score(-14.0, -14.0) - 1.0).abs() < 1e-6);
    assert!(lufs_score(-14.0, -13.0) > lufs_score(-14.0, -22.0));
}

#[test]
fn skip_steering_demotes_tracks_near_avoid_vecs() {
    let from_vec = make_vec(1.0);
    let to_vec = make_vec(1.05);
    let meta = DjMeta {
        camelot: Some((8, false)),
        bpm: Some(120.0),
        lufs: Some(-14.0),
    };

    let clean = score_transition(&from_vec, &meta, &to_vec, &meta, Arc::Cruise, &[]);
    let steered = score_transition(&from_vec, &meta, &to_vec, &meta, Arc::Cruise, &[&to_vec]);
    assert!(steered.total < clean.total, "skip steering should demote: {} vs {}", steered.total, clean.total);
    assert!(clean.total - steered.total > 300);
    assert!(steered.reason.contains("Near skipped"));

    // Distant avoid vector causes minimal penalty
    let unrelated = make_vec(4.2);
    let mild = score_transition(&from_vec, &meta, &to_vec, &meta, Arc::Cruise, &[&unrelated]);
    assert!(mild.total > steered.total);
}

#[test]
fn pick_next_respects_bpm_bounds_and_recent_history() {
    let from_vec = make_vec(1.0);
    let from_meta = DjMeta {
        camelot: Some((8, false)),
        bpm: Some(120.0),
        lufs: Some(-14.0),
    };

    let v_close = make_vec(1.02);
    let v_fast = make_vec(1.01);
    let v_good = make_vec(1.05);
    let v_slow = make_vec(1.03);

    let m_close = DjMeta { camelot: Some((8, false)), bpm: Some(120.0), lufs: Some(-14.0) };
    let m_fast = DjMeta { camelot: Some((8, false)), bpm: Some(140.0), lufs: Some(-14.0) };
    let m_good = DjMeta { camelot: Some((9, false)), bpm: Some(123.0), lufs: Some(-14.0) };
    let m_slow = DjMeta { camelot: Some((8, false)), bpm: Some(95.0), lufs: Some(-14.0) };

    let pool = [
        Candidate { id: 1, vec: &from_vec, meta: &from_meta },
        Candidate { id: 2, vec: &v_close, meta: &m_close },
        Candidate { id: 3, vec: &v_fast, meta: &m_fast },
        Candidate { id: 4, vec: &v_good, meta: &m_good },
        Candidate { id: 5, vec: &v_slow, meta: &m_slow },
    ];

    let recipe = Recipe::new("Steady Set", Arc::Cruise).with_bpm_range(115.0, 128.0);

    // Track 2 is recently played, track 3 exceeds max_bpm, track 5 is below min_bpm,
    // track 1 is from_id -> track 4 must be chosen.
    let (picked_id, score) = pick_next(1, &from_vec, &from_meta, &pool, &recipe, &[2], &[])
        .expect("should pick track 4");
    assert_eq!(picked_id, 4);
    assert!(score.total > 0 && score.total <= 1000);
    assert!(score.reason.contains("+3 BPM"), "unexpected reason: {}", score.reason);
    assert!(score.reason.contains("8A→9A"), "unexpected reason: {}", score.reason);

    // When all valid tracks are in recent_ids, returns None.
    assert!(pick_next(1, &from_vec, &from_meta, &pool, &recipe, &[2, 4], &[]).is_none());
}

#[test]
fn reason_formatting_is_concise_and_accurate() {
    let v_from = make_vec(2.0);
    let v_to = make_vec(2.02);
    let m_from = DjMeta { camelot: Some((8, false)), bpm: Some(120.0), lufs: Some(-14.0) };
    let m_to = DjMeta { camelot: Some((9, false)), bpm: Some(123.0), lufs: Some(-11.0) };

    let score = score_transition(&v_from, &m_from, &v_to, &m_to, Arc::Build, &[]);
    assert_eq!(score.reason, "Similar warmth · +3 BPM · 8A→9A · +3 LUFS");

    // Partial metadata omits missing fields cleanly.
    let empty = DjMeta::default();
    let score_min = score_transition(&v_from, &empty, &v_to, &empty, Arc::Cruise, &[]);
    assert_eq!(score_min.reason, "Similar warmth");

    // Same BPM formats cleanly.
    let m_same = DjMeta { camelot: Some((8, true)), bpm: Some(60.0), lufs: Some(-14.0) };
    let score_same = score_transition(&v_from, &m_from, &v_to, &m_same, Arc::Cruise, &[]);
    assert_eq!(score_same.reason, "Similar warmth · Same BPM · 8A→8B");
}
