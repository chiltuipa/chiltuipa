use chilpa_chiltuipa_sound::{
    distance, extract_features, nearness_from_distance, nearest_for_seed,
    store::{nearness_from_db, SoundEntry, SoundStore},
    FeatureStats, SoundVec, ALGO_VER, MAX_NEARNESS_RESULTS, MIN_NEARNESS, TARGET_SR, VECTOR_LEN,
};
use std::f32::consts::PI;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_db(name: &str) -> PathBuf {
    let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("chiltuipa-sound-{name}-{}-{id}.db", std::process::id()))
}

fn sine_wave(freq: f32, secs: f32, amp: f32) -> Vec<f32> {
    let n = (TARGET_SR as f32 * secs) as usize;
    (0..n).map(|i| amp * (2.0 * PI * freq * i as f32 / TARGET_SR as f32).sin()).collect()
}

fn white_noise(secs: f32, seed: u64, amp: f32) -> Vec<f32> {
    let n = (TARGET_SR as f32 * secs) as usize;
    let mut state = seed.max(1);
    (0..n)
        .map(|_| {
            // xorshift64*
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let v = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
            let unit = (v as f64 / u64::MAX as f64) * 2.0 - 1.0;
            unit as f32 * amp
        })
        .collect()
}

fn click_track(bpm: f32, secs: f32) -> Vec<f32> {
    let n = (TARGET_SR as f32 * secs) as usize;
    let interval = (TARGET_SR as f32 * 60.0 / bpm).round() as usize;
    let pulse_len = (TARGET_SR as usize) / 100; // 10 ms burst
    let mut out = vec![0.0f32; n];
    let mut pos = 0usize;
    while pos < n {
        for j in 0..pulse_len.min(n - pos) {
            let env = 1.0 - (j as f32 / pulse_len as f32);
            out[pos + j] = env * (2.0 * PI * 1000.0 * j as f32 / TARGET_SR as f32).sin();
        }
        pos += interval.max(1);
    }
    out
}

#[test]
fn vec_bytes_round_trip_and_rejects_bad_data() {
    let mut arr = [0.0f32; VECTOR_LEN];
    for (i, v) in arr.iter_mut().enumerate() {
        *v = (i as f32) * 0.25 - 3.0;
    }
    let vec = SoundVec(arr);
    assert!(vec.is_finite());
    assert_eq!(vec.as_bytes().len(), VECTOR_LEN * 4);
    assert_eq!(SoundVec::from_bytes(vec.as_bytes()), Some(vec));

    // Wrong length
    assert_eq!(SoundVec::from_bytes(&[0u8; 8]), None);

    // Non-finite float rejected
    let mut bad = arr;
    bad[10] = f32::NAN;
    let bad_vec = SoundVec(bad);
    assert!(!bad_vec.is_finite());
    assert_eq!(SoundVec::from_bytes(bad_vec.as_bytes()), None);
}

#[test]
fn synthetic_tones_noise_and_silence_separate_cleanly() {
    let tone_a1 = extract_features(&sine_wave(440.0, 2.0, 0.5), TARGET_SR);
    let tone_a2 = extract_features(&sine_wave(440.0, 2.0, 0.1), TARGET_SR);
    let tone_high = extract_features(&sine_wave(3520.0, 2.0, 0.5), TARGET_SR);
    let noise = extract_features(&white_noise(2.0, 42, 0.3), TARGET_SR);
    let silence = extract_features(&vec![0.0; TARGET_SR as usize * 2], TARGET_SR);

    for v in [tone_a1, tone_a2, tone_high, noise, silence] {
        assert!(v.is_finite(), "feature vector contained non-finite value");
    }

    // White noise has much higher spectral flatness (index 24) than a pure sine tone.
    assert!(noise.0[24] > tone_a1.0[24] + 0.3, "noise flatness {} vs tone {}", noise.0[24], tone_a1.0[24]);
    // High-frequency tone has higher spectral centroid (index 20) than low tone.
    assert!(tone_high.0[20] > tone_a1.0[20] + 0.15, "high centroid {} vs low {}", tone_high.0[20], tone_a1.0[20]);

    // Same pitch at different volumes should be closer than tone vs noise.
    let entries = vec![(1, tone_a1), (2, tone_a2), (3, tone_high), (4, noise)];
    let stats = FeatureStats::from_entries(&entries);
    let d_same = distance(&tone_a1, &tone_a2, &stats);
    let d_noise = distance(&tone_a1, &noise, &stats);
    let d_high = distance(&tone_a1, &tone_high, &stats);
    assert!(d_same < d_noise, "same-tone dist {d_same} should be < noise dist {d_noise}");
    assert!(d_same < d_high, "same-tone dist {d_same} should be < high-tone dist {d_high}");
}

#[test]
fn click_track_estimates_bpm_and_crest_factor() {
    let clicks_120 = extract_features(&click_track(120.0, 6.0), TARGET_SR);
    let clicks_90 = extract_features(&click_track(90.0, 6.0), TARGET_SR);

    assert!(clicks_120.is_finite());
    assert!(clicks_90.is_finite());
    assert!((clicks_120.0[44] - 120.0).abs() < 6.0, "expected ~120 BPM, got {}", clicks_120.0[44]);
    assert!((clicks_90.0[44] - 90.0).abs() < 6.0, "expected ~90 BPM, got {}", clicks_90.0[44]);
    assert!(clicks_120.0[47] > 10.0, "click track should have high crest factor dB, got {}", clicks_120.0[47]);
}

#[test]
fn nearness_mapping_and_ranking_respect_bounds() {
    assert_eq!(nearness_from_distance(0.0), 1000);
    assert!(nearness_from_distance(0.5) < 1000 && nearness_from_distance(0.5) > 1);
    assert_eq!(nearness_from_distance(f32::NAN), 1);

    // Build 600 identical vectors to verify top-N truncation.
    let entries: Vec<(i64, SoundVec)> = (1..=600).map(|id| (id, SoundVec([0.1; VECTOR_LEN]))).collect();
    let ranked = nearest_for_seed(1, &entries);
    assert!(!ranked.contains_key(&1));
    assert_eq!(ranked.len(), MAX_NEARNESS_RESULTS);
    assert!(ranked.values().all(|&n| (MIN_NEARNESS..=1000).contains(&n)));
}

#[test]
fn store_wal_round_trip_batch_and_graceful_noop() {
    let missing = temp_db("missing");
    let _ = std::fs::remove_file(&missing);
    assert!(nearness_from_db(&missing, 1).is_empty());

    let path = temp_db("roundtrip");
    let _ = std::fs::remove_file(&path);
    let mut store = SoundStore::open(&path).expect("open store");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).expect("db metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "db file should be owner-only, got {:o}", mode);
    }
    assert_eq!(store.count().unwrap(), 0);
    assert!(store.needs_update(1, 100, 200, ALGO_VER).unwrap());

    let v1 = extract_features(&sine_wave(440.0, 1.5, 0.5), TARGET_SR);
    let v2 = extract_features(&sine_wave(442.0, 1.5, 0.5), TARGET_SR);
    let v3 = extract_features(&white_noise(1.5, 7, 0.3), TARGET_SR);
    let entries = vec![
        SoundEntry { track_id: 1, size: 100, mtime: 200, algo_ver: ALGO_VER, vec: v1 },
        SoundEntry { track_id: 2, size: 101, mtime: 200, algo_ver: ALGO_VER, vec: v2 },
        SoundEntry { track_id: 3, size: 102, mtime: 200, algo_ver: ALGO_VER, vec: v3 },
        // Old algo_ver should be ignored by load_all_vectors.
        SoundEntry { track_id: 4, size: 103, mtime: 200, algo_ver: ALGO_VER + 1, vec: v1 },
    ];
    store.upsert_batch(&entries).unwrap();
    assert_eq!(store.count().unwrap(), 4);
    assert!(!store.needs_update(1, 100, 200, ALGO_VER).unwrap());
    assert!(store.needs_update(1, 105, 200, ALGO_VER).unwrap());
    assert!(store.needs_update(1, 100, 201, ALGO_VER).unwrap());
    assert!(store.needs_update(1, 100, 200, ALGO_VER + 1).unwrap());
    assert_eq!(store.get(1).unwrap().unwrap().vec, v1);

    let loaded = store.load_all_vectors().unwrap();
    assert_eq!(loaded.len(), 3);

    let near = nearness_from_db(&path, 1);
    assert!(near.contains_key(&2), "near sine should be returned");
    if let Some(&n_noise) = near.get(&3) {
        assert!(near[&2] > n_noise, "near sine {} should beat noise {}", near[&2], n_noise);
    }

    store.remove(3).unwrap();
    assert_eq!(store.count().unwrap(), 3);
    assert!(store.get(3).unwrap().is_none());

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));
}
