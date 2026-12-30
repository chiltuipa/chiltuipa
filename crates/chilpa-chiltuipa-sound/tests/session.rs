use chilpa_chiltuipa_sound::{
    index_batch, Arc, Candidate, DjMeta, DjSession, IndexItem, Recipe, SoundEntry, SoundStore,
    SoundVec, ALGO_VER, MAX_AVOID, VECTOR_LEN,
};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn vec_filled(value: f32) -> SoundVec {
    let mut arr = [0.0f32; VECTOR_LEN];
    for (i, slot) in arr.iter_mut().enumerate() {
        *slot = value + (i as f32) * 0.001;
    }
    SoundVec(arr)
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("chiltuipa-sound-session-{label}-{nanos}"));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_sine_wav(path: &std::path::Path, sample_rate: u32, secs: f32, freq_hz: f32) {
    let frames = (sample_rate as f32 * secs) as usize;
    let data_bytes = (frames * 2) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..frames {
        let t = i as f32 / sample_rate as f32;
        let sample = (2.0 * std::f32::consts::PI * freq_hz * t).sin() * 0.5;
        let pcm = (sample * i16::MAX as f32) as i16;
        buf.extend_from_slice(&pcm.to_le_bytes());
    }
    std::fs::write(path, buf).expect("write wav");
}

#[test]
fn leveling_defaults_on_for_song_swarm_and_can_be_disabled() {
    let session = DjSession::new(Recipe::new("Default", Arc::Cruise));
    assert!(session.leveling());
    assert_eq!(session.gain_db_for(None), 0.0);
    assert_eq!(session.gain_db_for(Some(-14.0)), 0.0);
    assert_eq!(session.gain_db_for(Some(-18.0)), 4.0);
    let bit_perfect = session.with_leveling(false, -14.0);
    assert!(!bit_perfect.leveling());
    assert_eq!(bit_perfect.gain_db_for(Some(-8.0)), 0.0);
    assert_eq!(bit_perfect.gain_db_for(Some(-24.0)), 0.0);
}

#[test]
fn leveling_clamps_gain_and_handles_none() {
    let session = DjSession::new(Recipe::new("Level", Arc::Cruise)).with_leveling(true, -14.0);
    assert!(session.leveling());
    assert_eq!(session.gain_db_for(None), 0.0);
    assert_eq!(session.gain_db_for(Some(f32::NAN)), 0.0);
    assert_eq!(session.gain_db_for(Some(-14.0)), 0.0);
    assert_eq!(session.gain_db_for(Some(-18.0)), 4.0);
    assert_eq!(session.gain_db_for(Some(-30.0)), 6.0);
    assert_eq!(session.gain_db_for(Some(5.0)), -12.0);
}

#[test]
fn on_skip_steers_away_and_caps_avoid_at_eight() {
    let mut session = DjSession::new(Recipe::new("Skip", Arc::Cruise));
    let from_vec = vec_filled(0.0);
    let from_meta = DjMeta {
        camelot: Some((8, false)),
        bpm: Some(120.0),
        lufs: Some(-14.0),
    };
    let near_skipped = vec_filled(0.02);
    let distinct = vec_filled(5.0);

    let candidates = [
        Candidate {
            id: 2,
            vec: &near_skipped,
            meta: &from_meta,
        },
        Candidate {
            id: 3,
            vec: &distinct,
            meta: &from_meta,
        },
    ];

    // Before skipping, the closer track wins.
    let (before_id, _) = session
        .choose_next(1, &from_vec, &from_meta, &candidates)
        .expect("pick before skip");
    assert_eq!(before_id, 2);

    // Skipping a track with nearly identical timbre steers selection to the distinct track.
    session.on_skip(99, vec_filled(0.025));
    let (after_id, _) = session
        .choose_next(1, &from_vec, &from_meta, &candidates)
        .expect("pick after skip");
    assert_eq!(after_id, 3);
    assert!(session.recent().contains(&99));

    // Cap avoid history at 8, keeping the most recent skips.
    for i in 0..12 {
        session.on_skip(100 + i, vec_filled(10.0 + i as f32));
    }
    assert_eq!(session.avoid().len(), MAX_AVOID);
    assert_eq!(MAX_AVOID, 8);
    assert_eq!(session.avoid()[0], vec_filled(14.0));
    assert_eq!(session.avoid()[7], vec_filled(21.0));
}

#[test]
fn index_batch_skips_current_respects_cap_and_continues_past_errors() {
    let dir = unique_temp_dir("indexer");
    let db_path = dir.join("sound.db");
    let good_wav = dir.join("good.wav");
    let extra_wav = dir.join("extra.wav");
    let missing = dir.join("missing.wav");
    let bad_wav = dir.join("bad.wav");

    write_sine_wav(&good_wav, 22_050, 1.5, 440.0);
    write_sine_wav(&extra_wav, 22_050, 1.5, 880.0);
    std::fs::write(&bad_wav, b"not an audio file").expect("write bad file");

    let mut store = SoundStore::open(&db_path).expect("open store");
    store
        .upsert(&SoundEntry {
            track_id: 10,
            size: 100,
            mtime: 200,
            algo_ver: ALGO_VER,
            vec: vec_filled(1.0),
        })
        .expect("seed current row");

    let items = vec![
        IndexItem {
            track_id: 10,
            path: missing.clone(), // must not be read because it is already current
            size: 100,
            mtime: 200,
        },
        IndexItem {
            track_id: 11,
            path: missing,
            size: 10,
            mtime: 20,
        },
        IndexItem {
            track_id: 12,
            path: bad_wav,
            size: 17,
            mtime: 30,
        },
        IndexItem {
            track_id: 13,
            path: good_wav,
            size: 1000,
            mtime: 40,
        },
        IndexItem {
            track_id: 14,
            path: extra_wav, // excluded by max_per_run = 4
            size: 1000,
            mtime: 50,
        },
    ];

    let summary = index_batch(&mut store, &items, 4).expect("index batch");
    assert_eq!(summary.scanned, 4);
    assert_eq!(summary.skipped_current, 1);
    assert_eq!(summary.failed, 2);
    assert_eq!(summary.indexed, 1);
    assert!(store.get(13).expect("get 13").is_some());
    assert!(store.get(14).expect("get 14").is_none());

    let _ = std::fs::remove_dir_all(&dir);
}
