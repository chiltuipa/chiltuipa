//! Integration tests using small synthetic `CSPL` models (no large weight file required).
use chilpa_chiltuipa_separate::{
    Cancel, Error, HighBand, Separator, Sound, Spleeter, MAX_SECONDS, MODEL_FP16_SHA256,
    RATE_LEAST, RATE_MOST, SOURCE_ARCHIVE_SHA256,
};
use core::f32::consts::PI;

const ENC_CHANNELS: [(usize, usize); 6] = [
    (2, 16), (16, 32), (32, 64), (64, 128), (128, 256), (256, 512),
];
const DEC_CHANNELS: [(usize, usize); 6] = [
    (512, 256), (512, 128), (256, 64), (128, 32), (64, 16), (32, 1),
];

/// Builds a valid synthetic CSPL model where `vocals` bias yields sigmoid(`v_bias`) and
/// `accomp` bias yields sigmoid(`a_bias`).
fn synthetic_model(dtype: u32, v_bias: f32, a_bias: f32) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"CSPL");
    for v in [1u32, dtype, 0, 44_100, 4096, 1024, 1024, 512] {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    let push_zeros = |buf: &mut Vec<u8>, count: usize, is_f32: bool| {
        buf.resize(buf.len() + count * if is_f32 { 4 } else { 2 }, 0);
    };
    let push_f32s = |buf: &mut Vec<u8>, count: usize, val: f32| {
        for _ in 0..count {
            buf.extend_from_slice(&val.to_le_bytes());
        }
    };
    for out_bias in [v_bias, a_bias] {
        for (i, &(in_c, out_c)) in ENC_CHANNELS.iter().enumerate() {
            push_zeros(&mut buf, 25 * in_c * out_c, dtype == 1);
            push_f32s(&mut buf, out_c, 0.0);
            if i < 5 {
                push_f32s(&mut buf, out_c, 1.0);
                push_f32s(&mut buf, out_c, 0.0);
            }
        }
        for &(in_c, out_c) in &DEC_CHANNELS {
            push_zeros(&mut buf, 25 * out_c * in_c, dtype == 1);
            push_f32s(&mut buf, out_c, 0.0);
            push_f32s(&mut buf, out_c, 1.0);
            push_f32s(&mut buf, out_c, 0.0);
        }
        push_f32s(&mut buf, 4 * 4 * 2, 0.0);
        push_f32s(&mut buf, 2, out_bias);
    }
    buf
}

fn synth_stereo(rate: u32, seconds: f32, freq_l: f32, freq_r: f32) -> Vec<f32> {
    let frames = (rate as f32 * seconds) as usize;
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / rate as f32;
        out.push(0.4 * (2.0 * PI * freq_l * t).sin());
        out.push(0.4 * (2.0 * PI * freq_r * t).sin());
    }
    out
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

#[test]
fn constants_are_valid_sha256_hex() {
    assert_eq!(SOURCE_ARCHIVE_SHA256.len(), 64);
    assert_eq!(MODEL_FP16_SHA256.len(), 64);
    assert!(SOURCE_ARCHIVE_SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(MODEL_FP16_SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
}

#[test]
fn refuses_wrong_checksum_and_corrupt_headers() {
    let bytes = synthetic_model(2, 0.0, 0.0);
    assert_eq!(Spleeter::read(&bytes).err(), Some(Error::OtherModel));

    let mut bad_magic = bytes.clone();
    bad_magic[0] = b'X';
    assert_eq!(Spleeter::unchecked(&bad_magic).err(), Some(Error::BrokenModel));

    let mut bad_ver = bytes.clone();
    bad_ver[4] = 9;
    assert_eq!(Spleeter::unchecked(&bad_ver).err(), Some(Error::BrokenModel));

    let mut bad_dtype = bytes.clone();
    bad_dtype[8] = 7;
    assert_eq!(Spleeter::unchecked(&bad_dtype).err(), Some(Error::BrokenModel));

    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(Spleeter::unchecked(&trailing).err(), Some(Error::BrokenModel));

    assert_eq!(Spleeter::unchecked(&bytes[..bytes.len() - 1]).err(), Some(Error::BrokenModel));
    assert_eq!(Spleeter::unchecked(&[]).err(), Some(Error::BrokenModel));
}

#[test]
fn validates_channels_rates_duration_and_ranges() {
    let sep = Spleeter::unchecked(&synthetic_model(2, 0.0, 0.0)).unwrap();
    let cancel = Cancel::new();

    assert_eq!(
        sep.separate(Sound { samples: &[0.0; 4], channels: 1, rate: 44_100 }, &cancel),
        Err(Error::Channels { samples: 4, channels: 1 })
    );
    assert_eq!(
        sep.separate(Sound { samples: &[0.0; 3], channels: 2, rate: 44_100 }, &cancel),
        Err(Error::Channels { samples: 3, channels: 2 })
    );
    assert_eq!(
        sep.separate(Sound { samples: &[0.0; 2], channels: 2, rate: RATE_LEAST - 1 }, &cancel),
        Err(Error::Rate(RATE_LEAST - 1))
    );
    assert_eq!(
        sep.separate(Sound { samples: &[0.0; 2], channels: 2, rate: RATE_MOST + 1 }, &cancel),
        Err(Error::Rate(RATE_MOST + 1))
    );
    let too_long = vec![0.0f32; (MAX_SECONDS * 8_000 + 1) * 2];
    assert!(matches!(
        sep.separate(Sound { samples: &too_long, channels: 2, rate: 8_000 }, &cancel),
        Err(Error::TooLong { .. })
    ));

    let short = vec![0.0f32; 20];
    assert!(matches!(
        sep.separate_range(Sound { samples: &short, channels: 2, rate: 44_100 }, 8, 5, &cancel),
        Err(Error::Range { start: 8, count: 5, frames: 10 })
    ));
    assert!(matches!(
        sep.separate_range(Sound { samples: &short, channels: 2, rate: 44_100 }, usize::MAX, 1, &cancel),
        Err(Error::Range { .. })
    ));
}

#[test]
fn handles_empty_input_and_cancellation() {
    let sep = Spleeter::unchecked(&synthetic_model(2, 0.0, 0.0)).unwrap();
    let ok = sep.separate(Sound { samples: &[], channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();
    assert!(ok.voice.is_empty() && ok.music.is_empty());
    assert_eq!(ok.channels, 2);
    assert_eq!(ok.rate, 44_100);

    let cancel = Cancel::new();
    cancel.cancel();
    let audio = synth_stereo(44_100, 0.1, 440.0, 660.0);
    assert_eq!(
        sep.separate(Sound { samples: &audio, channels: 2, rate: 44_100 }, &cancel),
        Err(Error::Cancelled)
    );
}

#[test]
fn preserves_length_rate_and_exact_sum_across_sample_rates() {
    let sep: Box<dyn Separator> = Box::new(Spleeter::unchecked(&synthetic_model(2, 2.0, -2.0)).unwrap().with_threads(2));
    assert_eq!(sep.name(), "spleeter-2stems");

    for rate in [8_000, 16_000, 22_050, 44_100, 48_000, 96_000, 44_056] {
        let input = synth_stereo(rate, 0.2, 440.0, 880.0);
        let out = sep.separate(Sound { samples: &input, channels: 2, rate }, &Cancel::new()).unwrap();
        assert_eq!(out.voice.len(), input.len(), "rate {rate} voice len");
        assert_eq!(out.music.len(), input.len(), "rate {rate} music len");
        assert_eq!(out.channels, 2);
        assert_eq!(out.rate, rate);
        let max_err = out
            .voice
            .iter()
            .zip(&out.music)
            .zip(&input)
            .map(|((v, m), x)| (v + m - x).abs())
            .fold(0.0f32, f32::max);
        assert!(max_err < 1e-6, "rate {rate} recon max_err={max_err}");
    }
}

#[test]
fn non_finite_samples_are_cleaned_without_panicking() {
    let sep = Spleeter::unchecked(&synthetic_model(2, 0.0, 0.0)).unwrap();
    let input = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 100.0, 0.2, -0.2, 0.1, -0.1];
    let out = sep.separate(Sound { samples: &input, channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();
    assert!(out.voice.iter().all(|s| s.is_finite()));
    assert!(out.music.iter().all(|s| s.is_finite()));
    assert_eq!(out.voice.len(), input.len());
}

#[test]
fn high_band_mute_keeps_ultrasonics_in_music_while_repeat_passes_them() {
    // Voice mask near 1.0, accompaniment mask near 0.0 inside 0..11 kHz.
    let bytes = synthetic_model(2, 8.0, -8.0);
    let mute = Spleeter::unchecked(&bytes).unwrap().with_high_band(HighBand::Mute).with_threads(2);
    let repeat = Spleeter::unchecked(&bytes).unwrap().with_high_band(HighBand::RepeatTop).with_threads(2);

    // Pure 15 kHz tone (strictly above Spleeter's 11 kHz ceiling).
    let hf = synth_stereo(44_100, 0.3, 15_000.0, 15_000.0);
    let o_mute = mute.separate(Sound { samples: &hf, channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();
    let o_rep = repeat.separate(Sound { samples: &hf, channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();

    assert!(rms(&o_mute.voice) < 5e-3, "mute should keep 15 kHz out of voice, got {}", rms(&o_mute.voice));
    assert!(rms(&o_rep.voice) > 0.2, "repeat should pass 15 kHz to voice, got {}", rms(&o_rep.voice));
}

#[test]
fn f16_and_f32_synthetic_models_agree_and_range_matches_slice() {
    let f16 = Spleeter::unchecked(&synthetic_model(2, 1.5, -1.5)).unwrap().with_threads(1);
    let f32 = Spleeter::unchecked(&synthetic_model(1, 1.5, -1.5)).unwrap().with_threads(1);
    let audio = synth_stereo(44_100, 0.25, 440.0, 550.0);

    let o16 = f16.separate(Sound { samples: &audio, channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();
    let o32 = f32.separate(Sound { samples: &audio, channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();
    let diff = o16.voice.iter().zip(&o32.voice).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(diff < 1e-5, "f16 vs f32 diff={diff}");

    let ranged = f16.separate_range(Sound { samples: &audio, channels: 2, rate: 44_100 }, 1000, 4000, &Cancel::new()).unwrap();
    let direct = f16.separate(Sound { samples: &audio[2000..10_000], channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();
    assert_eq!(ranged, direct);
}

#[test]
fn voice_follows_input_across_non_44k_rates_with_unit_mask() {
    // Voice mask near 1.0, accompaniment mask near 0.0 across 0..11 kHz.
    let sep = Spleeter::unchecked(&synthetic_model(2, 10.0, -10.0)).unwrap().with_threads(2);
    for rate in [8_000, 16_000, 22_050, 48_000, 96_000, 44_056] {
        let input = synth_stereo(rate, 0.4, 440.0, 880.0);
        let out = sep.separate(Sound { samples: &input, channels: 2, rate }, &Cancel::new()).unwrap();
        // Skip 50 ms at each edge to avoid resampler/STFT startup transients.
        let skip = (rate as usize / 20) * 2;
        let x = &input[skip..input.len() - skip];
        let v = &out.voice[skip..out.voice.len() - skip];
        let diff_rms = rms(&x.iter().zip(v).map(|(a, b)| a - b).collect::<Vec<_>>());
        let sig_rms = rms(x);
        assert!(
            diff_rms < sig_rms * 0.02,
            "rate {rate}: voice did not follow input (diff_rms={diff_rms:.5}, sig_rms={sig_rms:.5})"
        );
    }
}

#[test]
fn multi_chunk_overlap_keeps_exact_sum_and_avoids_seam_drop() {
    // 14 s at 44.1 kHz spans two overlapping U-Net chunks (~11.89 s chunk, 0.74 s overlap).
    let sep = Spleeter::unchecked(&synthetic_model(2, 1.5, -1.5)).unwrap().with_threads(2);
    let audio = synth_stereo(44_100, 14.0, 440.0, 660.0);
    let out = sep.separate(Sound { samples: &audio, channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();
    assert_eq!(out.voice.len(), audio.len());
    assert_eq!(out.music.len(), audio.len());
    let max_err = out
        .voice
        .iter()
        .zip(&out.music)
        .zip(&audio)
        .map(|((v, m), x)| (v + m - x).abs())
        .fold(0.0f32, f32::max);
    assert!(max_err < 1e-6, "multi-chunk recon max_err={max_err}");

    // Steady sine should have no amplitude step across the overlap/seam zone (~10.8..12.2 s).
    let win = 441;
    let db = |s: &[f32]| 20.0 * rms(s).max(1e-7).log10();
    let mut worst_jump = 0.0f32;
    let start = (10.8 * 44_100.0) as usize * 2;
    let end = (12.2 * 44_100.0) as usize * 2;
    for p in (start..end).step_by(win * 2) {
        let a = db(&out.voice[p - win * 2..p]);
        let b = db(&out.voice[p..p + win * 2]);
        worst_jump = worst_jump.max((b - a).abs());
    }
    assert!(worst_jump < 0.5, "unexpected multi-chunk seam jump: {worst_jump:.2} dB");
}
