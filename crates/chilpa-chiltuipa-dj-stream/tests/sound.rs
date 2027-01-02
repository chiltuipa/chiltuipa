//! What is measured in a song, the change of the sample rate and the format that is written.
mod common;

use chilpa_chiltuipa_dj::EndingKind;
use chilpa_chiltuipa_dj_stream::{look_source, normalize_channels, LookOptions, Resampler, SampleOut, StreamSink, WavSink};
use common::{rms, stereo_sine, temp_dir, MemSource};
use core::f64::consts::PI;

#[test]
fn look_keeps_the_sure_stretches_of_the_beats() {
    // A hit every half second for longer than both windows together, so there is a hole in the middle.
    let rate = 22_050;
    let hits = (0..rate as usize * 110).flat_map(|i| {
        let since = (i % (rate as usize / 2)) as f64 / f64::from(rate);
        let hit = (-40.0 * since).exp() * (2.0 * PI * 180.0 * since).cos() * 0.8;
        [hit, hit]
    });
    let notes = look_source(&mut MemSource::new(rate, 2, hits.collect()), &LookOptions { beats: true, ..LookOptions::default() }).unwrap();
    let (beats, stretches) = (notes.beats.unwrap(), notes.stretches.unwrap());
    assert!(stretches.iter().any(|s| s.to < 46.0) && stretches.iter().any(|s| s.from > 64.0), "{stretches:?}");
    for stretch in &stretches {
        let within = beats.iter().filter(|b| b.time >= stretch.from && b.time <= stretch.to).count();
        assert_eq!(within, 16, "{stretch:?}");
        assert!(stretch.certainty > 0.0 && (stretch.to < 46.0 || stretch.from > 64.0), "{stretch:?}");
    }
    // Who was not asked for beats says nothing about them.
    let silent = look_source(&mut MemSource::new(rate, 2, vec![0.0; 44_100]), &LookOptions::default()).unwrap();
    assert!(silent.beats.is_none() && silent.stretches.is_none());
}

#[test]
fn look_measures_loudness_marks_and_all_ending_kinds() {
    let rate = 44_100;
    let opts = LookOptions::default();

    // 1 kHz stereo sine at 0.5 peak (-6 dBFS).
    let sine = stereo_sine(rate, 4.0, 1000.0, 0.5);
    let notes = look_source(&mut MemSource::new(rate, 2, sine), &opts).unwrap();
    let lufs = notes.loudness.unwrap();
    assert!(lufs > -7.5 && lufs < -5.0, "expected ~-6 LUFS, got {lufs}");
    assert_eq!(notes.ending.unwrap().kind, EndingKind::Cut);
    assert!(notes.marks.first_sound.unwrap().time <= notes.marks.intro_end.unwrap().time);
    assert!(notes.marks.intro_end.unwrap().time <= notes.marks.outro_start.unwrap().time);
    assert!(notes.marks.outro_start.unwrap().time <= notes.marks.last_sound.unwrap().time);

    // Silence => -120 LUFS and Unknown ending.
    let silence = vec![0.0; rate as usize * 4];
    let silent_notes = look_source(&mut MemSource::new(rate, 2, silence), &opts).unwrap();
    assert_eq!(silent_notes.loudness.unwrap(), -120.0);
    assert_eq!(silent_notes.ending.unwrap().kind, EndingKind::Unknown);

    // Fade ending: steady body then 4 s linear fade down to silence.
    let mut fade = stereo_sine(rate, 8.0, 440.0, 0.5);
    let total = fade.len() / 2;
    let fade_start = total - (rate as usize * 4);
    for i in fade_start..total {
        let g = 1.0 - (i - fade_start) as f64 / (total - fade_start) as f64;
        fade[i * 2] *= g;
        fade[i * 2 + 1] *= g;
    }
    let fade_notes = look_source(&mut MemSource::new(rate, 2, fade), &opts).unwrap();
    assert_eq!(fade_notes.ending.unwrap().kind, EndingKind::Fade);

    // Hit ending: steady body, sharp peak at 4.0 s, rapid decay in 0.4 s, trailing silence.
    let mut hit = vec![0.0; rate as usize * 6 * 2];
    for i in 0..(rate as usize * 4) {
        let v = 0.25 * (2.0 * PI * 330.0 * i as f64 / f64::from(rate)).sin();
        hit[i * 2] = v;
        hit[i * 2 + 1] = v;
    }
    for i in (rate as usize * 4)..(rate as usize * 5) {
        let dt = (i - rate as usize * 4) as f64 / f64::from(rate);
        let env = (-dt * 8.0).exp() * 0.9;
        let v = env * (2.0 * PI * 220.0 * dt).sin();
        hit[i * 2] = v;
        hit[i * 2 + 1] = v;
    }
    let hit_notes = look_source(&mut MemSource::new(rate, 2, hit), &opts).unwrap();
    assert_eq!(hit_notes.ending.unwrap().kind, EndingKind::Hit);

    // Long chord ending: steady body, sustained 2.5 s decaying chord + trailing silence.
    let mut chord = vec![0.0; rate as usize * 8 * 2];
    for i in 0..(rate as usize * 4) {
        let v = 0.3 * (2.0 * PI * 261.6 * i as f64 / f64::from(rate)).sin();
        chord[i * 2] = v;
        chord[i * 2 + 1] = v;
    }
    for i in (rate as usize * 4)..(rate as usize * 7) {
        let dt = (i - rate as usize * 4) as f64 / f64::from(rate);
        let env = (-dt * 0.6).exp() * 0.6;
        let v = env * (2.0 * PI * 261.6 * dt).sin();
        chord[i * 2] = v;
        chord[i * 2 + 1] = v;
    }
    let chord_notes = look_source(&mut MemSource::new(rate, 2, chord), &opts).unwrap();
    assert_eq!(chord_notes.ending.unwrap().kind, EndingKind::LongChord);
}

#[test]
fn resampler_roundtrip_and_bypass_and_stopband() {
    // 1. Bypass is bit-for-bit identical.
    let input = stereo_sine(48_000, 0.5, 1000.0, 0.5);
    let mut same = Resampler::new(48_000, 48_000, 2);
    let mut out = Vec::new();
    same.process(&input, &mut out);
    same.flush(&mut out);
    assert_eq!(out, input);

    // 2. 44.1 -> 48 -> 44.1 keeps 1 kHz level within 0.1 dB and exact length.
    let src44 = stereo_sine(44_100, 2.0, 1000.0, 0.5);
    let mut up = Resampler::new(44_100, 48_000, 2);
    let mut mid = Vec::new();
    for chunk in src44.chunks(2048) {
        up.process(chunk, &mut mid);
    }
    up.flush(&mut mid);
    assert!(((mid.len() / 2) as isize - 96_000).abs() <= 1);

    let mut dn = Resampler::new(48_000, 44_100, 2);
    let mut back = Vec::new();
    for chunk in mid.chunks(2048) {
        dn.process(chunk, &mut back);
    }
    dn.flush(&mut back);
    assert!(((back.len() / 2) as isize - 88_200).abs() <= 1);

    let trim = 4410;
    let r_in = rms(&src44[trim * 2..src44.len() - trim * 2]);
    let r_out = rms(&back[trim * 2..back.len() - trim * 2]);
    let diff_db = 20.0 * (r_out / r_in).log10();
    assert!(diff_db.abs() < 0.1, "44.1->48->44.1 gain drift {diff_db} dB");

    // 3. 96 -> 44.1 rejects ultrasonic 30 kHz alias by > 60 dB.
    let ultra = stereo_sine(96_000, 0.5, 30_000.0, 0.5);
    let mut d96 = Resampler::new(96_000, 44_100, 2);
    let mut aliased = Vec::new();
    d96.process(&ultra, &mut aliased);
    d96.flush(&mut aliased);
    let mid_aliased = rms(&aliased[4000..aliased.len() - 4000]);
    let atten_db = 20.0 * (mid_aliased / 0.3535).log10();
    assert!(atten_db < -60.0, "expected >60 dB stopband rejection, got {atten_db} dB");

    // 4. Channel normalization mono -> stereo and 5.1 -> stereo never clip.
    let mut mono_out = Vec::new();
    normalize_channels(&[0.5, -0.5], 1, 2, &mut mono_out);
    assert_eq!(mono_out, vec![0.5, 0.5, -0.5, -0.5]);
    let mut s51_out = Vec::new();
    normalize_channels(&[1.0, 1.0, 1.0, 1.0, 1.0, 1.0], 6, 2, &mut s51_out);
    assert!(s51_out.iter().all(|v| v.abs() <= 1.0));
}

#[test]
fn resampler_extreme_768k_to_8k_never_panics() {
    let mut rs = Resampler::new(768_000, 8_000, 2);
    let mut out = Vec::new();
    let block_small = vec![0.25_f64; 10 * 2];
    for _ in 0..80 {
        rs.process(&block_small, &mut out);
    }
    let block_big = vec![0.25_f64; 2048 * 2];
    for _ in 0..30 {
        rs.process(&block_big, &mut out);
    }
    rs.flush(&mut out);
    assert!(!out.is_empty());
    assert!(out.iter().all(|s| s.is_finite()));
}

#[test]
fn resampler_96k_and_192k_to_44k1_passband_and_stopband() {
    for in_rate in [96_000u32, 192_000u32] {
        // 1. Passband at 18 kHz stays flat.
        let tone18 = stereo_sine(in_rate, 0.5, 18_000.0, 0.5);
        let mut rs_pb = Resampler::new(in_rate, 44_100, 2);
        let mut pb_out = Vec::new();
        rs_pb.process(&tone18, &mut pb_out);
        rs_pb.flush(&mut pb_out);
        let r_in = rms(&tone18[in_rate as usize / 10..tone18.len() - in_rate as usize / 10]);
        let r_out = rms(&pb_out[4000..pb_out.len() - 4000]);
        let pb_db = 20.0 * (r_out / r_in).log10();
        assert!(pb_db.abs() < 0.3, "{in_rate}->44100 18 kHz drift {pb_db:.2} dB");

        // 2. Stopband just above Nyquist (23 kHz and 24.1 kHz).
        for stop_hz in [23_000.0, 24_100.0] {
            let stop_sig = stereo_sine(in_rate, 0.5, stop_hz, 0.5);
            let mut rs_sb = Resampler::new(in_rate, 44_100, 2);
            let mut sb_out = Vec::new();
            rs_sb.process(&stop_sig, &mut sb_out);
            rs_sb.flush(&mut sb_out);
            let r_sb = rms(&sb_out[4000..sb_out.len() - 4000]);
            let sb_db = 20.0 * (r_sb / r_in).log10();
            assert!(sb_db < -60.0, "{in_rate}->44100 {stop_hz} Hz rejection {sb_db:.2} dB");
        }
    }
}

#[test]
fn pass_format_choice_for_alac_and_lossless_without_depth() {
    use chilpa_chiltuipa_dj_stream::{alac_bits_from_extra_data, choose_pass_sample_out};

    // 24-byte bare ALACSpecificConfig with bitDepth = 24 at byte 5.
    let mut cfg24 = vec![0u8; 24];
    cfg24[5] = 24;
    assert_eq!(alac_bits_from_extra_data(&cfg24), Some(24));

    // 36-byte full `alac` atom box with bitDepth = 24 at byte 17.
    let mut atom24 = vec![0u8; 36];
    atom24[4..8].copy_from_slice(b"alac");
    atom24[17] = 24;
    assert_eq!(alac_bits_from_extra_data(&atom24), Some(24));

    // Missing or too-short extra_data returns None.
    assert_eq!(alac_bits_from_extra_data(&[]), None);

    // Lossless codec with no stated depth chooses 32-bit float WITH a warning (never silently 16-bit).
    let (fmt, warn) = choose_pass_sample_out(None, false, true, false);
    assert_eq!(fmt, SampleOut::F32);
    assert!(warn.is_some(), "expected warning for lossless codec without stated depth");

    // Known 24-bit lossless chooses I24 with no warning; known 16-bit chooses I16 with no warning.
    assert_eq!(choose_pass_sample_out(Some(24), false, true, false), (SampleOut::I24, None));
    assert_eq!(choose_pass_sample_out(Some(16), false, true, false), (SampleOut::I16, None));
    // Lossy without stated depth stays I16 without warning.
    assert_eq!(choose_pass_sample_out(None, false, false, false), (SampleOut::I16, None));
}

#[test]
fn wav_samples_of_odd_length_are_padded() {
    let path = temp_dir("wav-pad").join("mono24.wav");
    for (frames, padding) in [(3usize, 1usize), (4, 0)] {
        let mut sink = Box::new(WavSink::create(&path, 48_000, 1, SampleOut::I24).unwrap());
        sink.write_samples(&vec![0.5; frames]).unwrap();
        sink.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let size = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), 44 + frames * 3 + padding, "{frames} frames");
        assert_eq!(size(4), bytes.len() - 8, "the RIFF size counts the padding byte");
        assert_eq!(size(40), frames * 3, "the size of the samples does not");
        assert!(bytes[44 + frames * 3..].iter().all(|b| *b == 0));
    }
}
