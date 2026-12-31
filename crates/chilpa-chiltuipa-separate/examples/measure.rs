//! Measures parity against TensorFlow reference arrays, f16 vs f32 difference,
//! speed and peak RSS on 30 s of made-up audio, and >11 kHz mask policies.
//!
//! Usage:
//!   cargo run --release -p chilpa-chiltuipa-separate --example measure -- MODEL_F16 MODEL_F32 TF_REF_DIR
use chilpa_chiltuipa_separate::{Cancel, HighBand, Separator, Sound, Spleeter};
use core::f32::consts::PI;
use std::fs;
use std::path::Path;
use std::time::Instant;

fn read_f32s(path: &Path) -> Vec<f32> {
    let bytes = fs::read(path).expect("read f32 file");
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

fn stats(name: &str, a: &[f32], b: &[f32]) {
    let mut max_err = 0.0f32;
    let mut sq_err = 0.0f64;
    let mut sq_ref = 0.0f64;
    for (&x, &y) in a.iter().zip(b) {
        let e = (x - y).abs();
        if e > max_err {
            max_err = e;
        }
        sq_err += f64::from(e) * f64::from(e);
        sq_ref += f64::from(y) * f64::from(y);
    }
    let rmse = (sq_err / a.len() as f64).sqrt();
    let snr = if sq_err > 0.0 { 10.0 * (sq_ref / sq_err).log10() } else { f64::INFINITY };
    println!("  {name:24} max_err={max_err:.6e}  rmse={rmse:.6e}  snr={snr:.2} dB");
}

fn peak_rss_mb() -> f64 {
    let Ok(s) = fs::read_to_string("/proc/self/status") else { return 0.0 };
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: f64 = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            return kb / 1024.0;
        }
    }
    0.0
}

fn synth_case(sr: u32, seconds: f32, case: &str) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = (sr as f32 * seconds) as usize;
    let mut mix = Vec::with_capacity(n * 2);
    let mut voice_ref = Vec::with_capacity(n * 2);
    let mut music_ref = Vec::with_capacity(n * 2);
    let mut phase = 0.0f32;
    let mut seed: u32 = 0x1234_5678;
    let mut next_noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 8) as f32 / (1u32 << 24) as f32) * 2.0 - 1.0
    };
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let f0 = 330.0 + 15.0 * (2.0 * PI * 5.0 * t).sin();
        phase += 2.0 * PI * f0 / sr as f32;
        let env = 0.5 + 0.5 * (2.0 * PI * 1.5 * t).sin();
        let v_low = (0.25 * phase.sin() + 0.15 * (2.0 * phase).sin() + 0.10 * (3.0 * phase).sin()) * env;
        let sib = 0.10 * (2.0 * PI * 13_500.0 * t).sin() * env;
        let bass = 0.25 * (2.0 * PI * 82.41 * t).sin() + 0.10 * (2.0 * PI * 164.82 * t).sin();
        let burst = if (t * 4.0) % 1.0 < 0.08 { 0.15 } else { 0.0 };
        let hat_l = burst * next_noise();
        let hat_r = burst * next_noise();
        let sparkle = 0.10 * (2.0 * PI * 14_500.0 * t).sin();
        let (vl, vr, ml, mr) = match case {
            "sib_only" => (v_low + sib, v_low + sib, bass, -0.5 * bass),
            "hat_only" => (v_low, v_low, bass + hat_l, -0.5 * bass + hat_r),
            "sib_and_hat" => (v_low + sib, v_low + sib, bass + hat_l, -0.5 * bass + hat_r),
            "inst_hf" => (0.4 * v_low, 0.4 * v_low, bass + sparkle, -0.5 * bass + sparkle),
            _ => (v_low + sib, v_low + sib, bass + hat_l, -0.5 * bass + hat_r),
        };
        voice_ref.push(vl);
        voice_ref.push(vr);
        music_ref.push(ml);
        music_ref.push(mr);
        mix.push(vl + ml);
        mix.push(vr + mr);
    }
    (mix, voice_ref, music_ref)
}

fn sdr_db(est: &[f32], ref_sig: &[f32]) -> f64 {
    let mut num = 0.0f64;
    let mut den = 0.0f64;
    for (&e, &r) in est.iter().zip(ref_sig) {
        let d = f64::from(e) - f64::from(r);
        num += f64::from(r) * f64::from(r);
        den += d * d;
    }
    if den > 0.0 { 10.0 * (num / den).log10() } else { f64::INFINITY }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "--rss-30s" {
        let f16_bytes = fs::read(&args[2]).expect("read f16 model");
        let s = Spleeter::read(&f16_bytes).expect("load f16 model").with_threads(4);
        let (mix30, _, _) = synth_case(44_100, 30.0, "sib_and_hat");
        let t0 = Instant::now();
        let out = s.separate(Sound { samples: &mix30, channels: 2, rate: 44_100 }, &Cancel::new()).unwrap();
        let dt = t0.elapsed().as_secs_f64();
        let recon_err = out.voice.iter().zip(&out.music).zip(&mix30).map(|((v, m), x)| (v + m - x).abs()).fold(0.0f32, f32::max);
        println!("standalone 30s fp16 (4 threads): {dt:.3} s  peak_rss={:.1} MiB  recon_max={recon_err:.2e}", peak_rss_mb());
        return;
    }
    if args.len() < 4 {
        eprintln!("usage: measure MODEL_F16 MODEL_F32 TF_REF_DIR | measure --rss-30s MODEL_F16");
        std::process::exit(2);
    }
    let f16_bytes = fs::read(&args[1]).expect("read f16 model");
    let f32_bytes = fs::read(&args[2]).expect("read f32 model");
    let ref_dir = Path::new(&args[3]);
    let cancel = Cancel::new();

    let sep16 = Spleeter::read(&f16_bytes).expect("load f16 model (sha256 verified)");
    let sep32 = Spleeter::unchecked(&f32_bytes).expect("load f32 model");

    let spec0 = read_f32s(&ref_dir.join("spec0.f32"));
    let tf_mv = read_f32s(&ref_dir.join("mv0.f32"));
    let tf_ma = read_f32s(&ref_dir.join("ma0.f32"));
    let tf_ratio = read_f32s(&ref_dir.join("ratio_v0.f32"));

    println!("=== 1. Parity vs original TensorFlow (5 s made-up signal) ===");
    let (mv32, ma32, r32) = sep32.run_masks(&spec0, &cancel).expect("run f32 masks");
    let (mv16, ma16, r16) = sep16.run_masks(&spec0, &cancel).expect("run f16 masks");
    stats("f32 vs TF mv", &mv32, &tf_mv);
    stats("f32 vs TF ma", &ma32, &tf_ma);
    stats("f32 vs TF ratio_v", &r32, &tf_ratio);
    stats("f16 vs TF mv", &mv16, &tf_mv);
    stats("f16 vs TF ma", &ma16, &tf_ma);
    stats("f16 vs TF ratio_v", &r16, &tf_ratio);

    println!("=== 2. fp16 vs fp32 difference (masks and waveform) ===");
    stats("f16 vs f32 mv", &mv16, &mv32);
    stats("f16 vs f32 ma", &ma16, &ma32);
    stats("f16 vs f32 ratio_v", &r16, &r32);
    let (mix_w, _, _) = synth_case(44_100, 5.0, "sib_and_hat");
    let out16 = sep16.separate(Sound { samples: &mix_w, channels: 2, rate: 44_100 }, &cancel).unwrap();
    let out32 = sep32.separate(Sound { samples: &mix_w, channels: 2, rate: 44_100 }, &cancel).unwrap();
    stats("f16 vs f32 voice wav", &out16.voice, &out32.voice);
    stats("f16 vs f32 music wav", &out16.music, &out32.music);

    println!("=== 3. Waveform >11 kHz policy comparison (4 made-up cases, 5 s each) ===");
    for case in ["sib_only", "hat_only", "sib_and_hat", "inst_hf"] {
        let (mix5, vref5, mref5) = synth_case(44_100, 5.0, case);
        for (label, hb) in [("Mute", HighBand::Mute), ("RepeatTop", HighBand::RepeatTop)] {
            let s = Spleeter::read(&f16_bytes).unwrap().with_high_band(hb).with_threads(4);
            let out = s.separate(Sound { samples: &mix5, channels: 2, rate: 44_100 }, &cancel).unwrap();
            let recon_err = out.voice.iter().zip(&out.music).zip(&mix5).map(|((v, m), x)| (v + m - x).abs()).fold(0.0f32, f32::max);
            println!(
                "  {case:12} {label:10} voice_sdr={:.2} dB  music_sdr={:.2} dB  recon_max={recon_err:.2e}",
                sdr_db(&out.voice, &vref5),
                sdr_db(&out.music, &mref5),
            );
        }
    }

    println!("=== 4. Speed on 30 s stereo 44.1 kHz (fp16) ===");
    let (mix30, _, _) = synth_case(44_100, 30.0, "sib_and_hat");
    for threads in [1usize, 4, 6] {
        let s = Spleeter::read(&f16_bytes).unwrap().with_threads(threads);
        let t0 = Instant::now();
        let out = s.separate(Sound { samples: &mix30, channels: 2, rate: 44_100 }, &cancel).unwrap();
        let dt = t0.elapsed().as_secs_f64();
        let recon_err = out.voice.iter().zip(&out.music).zip(&mix30).map(|((v, m), x)| (v + m - x).abs()).fold(0.0f32, f32::max);
        println!("  threads={threads}: {dt:.3} s for 30 s  (recon_max={recon_err:.2e})");
    }
}
