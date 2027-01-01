//! Command-line example separating a WAV excerpt into four stems (`vocals.wav`, `bass.wav`,
//! `drums.wav`, `other.wav`) using SC-Former Small with either `rten` or `ort`.
//!
//! Usage:
//!   cargo run --release -p chilpa-chiltuipa-separate --features scformer-rten \
//!     --example separate_wav -- --runner rten --model MODEL.onnx \
//!     --input song.wav --start 10 --duration 30 --out-dir out/ --chunk-samples 352800 --threads 4
//!
//!   cargo run --release -p chilpa-chiltuipa-separate --features scformer-ort \
//!     --example separate_wav -- --runner ort --ort-dylib /path/to/libonnxruntime.so \
//!     --model MODEL.onnx --input song.wav --out-dir out/
#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
use std::fs;
#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
use std::path::{Path, PathBuf};
#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
use std::time::Instant;

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
use chilpa_chiltuipa_separate::{Cancel, ScFormer, ScFormerRunner, Sound, SCFORMER_DEFAULT_CHUNK, SCFORMER_DEFAULT_OVERLAP};

fn main() {
    #[cfg(not(any(feature = "scformer-rten", feature = "scformer-ort")))]
    {
        eprintln!("build with --features scformer-rten and/or --features scformer-ort");
        std::process::exit(2);
    }
    #[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
    if let Err(msg) = run() {
        eprintln!("error: {msg}");
        std::process::exit(1);
    }
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
struct Args {
    runner: String,
    model: PathBuf,
    #[cfg_attr(not(feature = "scformer-ort"), allow(dead_code))]
    ort_dylib: Option<PathBuf>,
    input: Option<PathBuf>,
    raw_in: Option<PathBuf>,
    raw_out: Option<PathBuf>,
    raw_out_all: Option<PathBuf>,
    verify_ref: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    start_s: f64,
    duration_s: Option<f64>,
    chunk_samples: usize,
    overlap: usize,
    step_samples: Option<usize>,
    fade_samples: Option<usize>,
    no_border_pad: bool,
    hann_fade: bool,
    prepack: bool,
    diag: bool,
    threads: usize,
    rate: u32,
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn parse_args() -> Result<Args, String> {
    let mut runner = String::from("rten");
    let mut model = None;
    let mut ort_dylib = None;
    let mut input = None;
    let mut raw_in = None;
    let mut raw_out = None;
    let mut raw_out_all = None;
    let mut verify_ref = None;
    let mut out_dir = None;
    let mut start_s = 0.0f64;
    let mut duration_s = None;
    let mut chunk_samples = SCFORMER_DEFAULT_CHUNK;
    let mut overlap = SCFORMER_DEFAULT_OVERLAP;
    let mut step_samples = None;
    let mut fade_samples = None;
    let mut no_border_pad = false;
    let mut hann_fade = false;
    let mut prepack = false;
    let mut diag = false;
    let mut threads = 4usize;
    let mut rate = 44_100u32;

    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        let next = |i: &mut usize, flag: &str| -> Result<String, String> {
            *i += 1;
            argv.get(*i).cloned().ok_or_else(|| format!("missing value for {flag}"))
        };
        match argv[i].as_str() {
            "--runner" => runner = next(&mut i, "--runner")?,
            "--model" => model = Some(PathBuf::from(next(&mut i, "--model")?)),
            "--ort-dylib" => ort_dylib = Some(PathBuf::from(next(&mut i, "--ort-dylib")?)),
            "--input" => input = Some(PathBuf::from(next(&mut i, "--input")?)),
            "--raw-in" => raw_in = Some(PathBuf::from(next(&mut i, "--raw-in")?)),
            "--raw-out" => raw_out = Some(PathBuf::from(next(&mut i, "--raw-out")?)),
            "--raw-out-all" => raw_out_all = Some(PathBuf::from(next(&mut i, "--raw-out-all")?)),
            "--verify-ref" => verify_ref = Some(PathBuf::from(next(&mut i, "--verify-ref")?)),
            "--out-dir" => out_dir = Some(PathBuf::from(next(&mut i, "--out-dir")?)),
            "--start" => start_s = next(&mut i, "--start")?.parse().map_err(|_| "bad --start")?,
            "--duration" => duration_s = Some(next(&mut i, "--duration")?.parse().map_err(|_| "bad --duration")?),
            "--chunk-samples" => chunk_samples = next(&mut i, "--chunk-samples")?.parse().map_err(|_| "bad --chunk-samples")?,
            "--overlap" => overlap = next(&mut i, "--overlap")?.parse().map_err(|_| "bad --overlap")?,
            "--step-samples" => step_samples = Some(next(&mut i, "--step-samples")?.parse().map_err(|_| "bad --step-samples")?),
            "--fade-samples" => fade_samples = Some(next(&mut i, "--fade-samples")?.parse().map_err(|_| "bad --fade-samples")?),
            "--no-border-pad" => no_border_pad = true,
            "--hann-fade" => hann_fade = true,
            "--prepack" => prepack = true,
            "--diag" => diag = true,
            "--threads" => threads = next(&mut i, "--threads")?.parse().map_err(|_| "bad --threads")?,
            "--rate" => rate = next(&mut i, "--rate")?.parse().map_err(|_| "bad --rate")?,
            other => return Err(format!("unknown flag: {other}")),
        }
        i += 1;
    }

    Ok(Args {
        runner,
        model: model.ok_or("--model is required")?,
        ort_dylib,
        input,
        raw_in,
        raw_out,
        raw_out_all,
        verify_ref,
        out_dir,
        start_s,
        duration_s,
        chunk_samples,
        overlap,
        step_samples,
        fade_samples,
        no_border_pad,
        hann_fade,
        prepack,
        diag,
        threads,
        rate,
    })
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn configure_sep<R: ScFormerRunner>(runner: R, args: &Args) -> ScFormer<R> {
    let mut sep = ScFormer::from_runner(runner, args.chunk_samples).with_num_overlap(args.overlap);
    if let Some(s) = args.step_samples {
        sep = sep.with_step_samples(s);
    }
    if let Some(f) = args.fade_samples {
        sep = sep.with_fade_samples(f);
    }
    if args.no_border_pad {
        sep = sep.with_border_pad(false);
    }
    if args.hann_fade {
        sep = sep.with_hann_fade(true);
    }
    sep
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn run() -> Result<(), String> {
    let args = parse_args()?;
    match args.runner.as_str() {
        #[cfg(feature = "scformer-rten")]
        "rten" => {
            if args.diag {
                let frames = chilpa_chiltuipa_separate::scformer_frame_count(args.chunk_samples);
                let mut opts = rten::ModelOptions::with_all_ops();
                opts.prepack_weights(args.prepack);
                let model = opts.load_file(&args.model).map_err(|e| format!("rten load error: {e}"))?;
                let in_id = model.node_id("spec").map_err(|e| format!("rten node spec: {e}"))?;
                let out_id = model.node_id("masks").map_err(|e| format!("rten node masks: {e}"))?;
                let dummy = vec![0.0f32; 4 * 2048 * frames];
                let input = rten::ValueView::from_shape([1, 4, 2048, frames], &dummy).map_err(|e| format!("input: {e}"))?;
                let pool = std::sync::Arc::new(rten::ThreadPool::with_num_threads(args.threads.clamp(1, 16)));
                let ropts = rten::RunOptions::default().with_thread_pool(Some(pool));
                let _ = model.run_n(vec![(in_id, input.into())], [out_id], Some(ropts)).map_err(|e| format!("rten run error: {e}"))?;
                println!("diag ok");
                return Ok(());
            }
            let t_load = Instant::now();
            let r = chilpa_chiltuipa_separate::RtenRunner::load_file_opts(&args.model, args.threads, args.prepack)
                .map_err(|e| format!("load rten model: {e}"))?;
            let load_s = t_load.elapsed().as_secs_f64();
            execute_with_runner(configure_sep(r, &args), &args, load_s)
        }
        #[cfg(feature = "scformer-ort")]
        "ort" => {
            let dylib = args.ort_dylib.as_deref().ok_or("--ort-dylib is required for --runner ort")?;
            let t_load = Instant::now();
            let r = chilpa_chiltuipa_separate::OrtRunner::load_file(dylib, &args.model, args.threads)
                .map_err(|e| format!("load ort model: {e}"))?;
            let load_s = t_load.elapsed().as_secs_f64();
            execute_with_runner(configure_sep(r, &args), &args, load_s)
        }
        other => Err(format!("runner '{other}' is not enabled in this build")),
    }
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn execute_with_runner<R: ScFormerRunner>(sep: ScFormer<R>, args: &Args, load_s: f64) -> Result<(), String> {
    if let Some(ref_dir) = &args.verify_ref {
        let spec = read_f32_file(&ref_dir.join("spec.f32"))?;
        let ref_masks = read_f32_file(&ref_dir.join("masks.f32"))?;
        let t0 = Instant::now();
        let got = sep.run_masks(&spec).map_err(|e| format!("run_masks: {e}"))?;
        let dt = t0.elapsed().as_secs_f64();
        let (max_err, rmse, snr) = error_stats(&got, &ref_masks);
        println!(
            "parity runner={} load={load_s:.3}s run={dt:.3}s max_err={max_err:.3e} rmse={rmse:.3e} snr={snr:.2} dB peak_rss={:.1} MiB",
            args.runner,
            peak_rss_mib()
        );
        if snr < 60.0 {
            return Err(format!("parity SNR {snr:.2} dB < 60 dB"));
        }
        return Ok(());
    }

    let (samples, rate) = if let Some(path) = &args.input {
        read_wav_stereo(path)?
    } else if let Some(path) = &args.raw_in {
        (read_f32_file(path)?, args.rate)
    } else {
        return Err("provide --input FILE.wav, --raw-in FILE.f32, or --verify-ref DIR".into());
    };

    let total_frames = samples.len() / 2;
    let start_frame = ((args.start_s.max(0.0) * f64::from(rate)).round() as usize).min(total_frames);
    let end_frame = match args.duration_s {
        Some(d) => start_frame.saturating_add((d.max(0.0) * f64::from(rate)).round() as usize).min(total_frames),
        None => total_frames,
    };
    let slice = &samples[start_frame * 2..end_frame * 2];

    let t0 = Instant::now();
    let four = sep
        .separate_four(Sound { samples: slice, channels: 2, rate }, &Cancel::new())
        .map_err(|e| format!("separate_four: {e}"))?;
    let dt = t0.elapsed().as_secs_f64();
    println!(
        "done runner={} chunk={} overlap={} threads={} frames={} load={load_s:.3}s run={dt:.3}s peak_rss={:.1} MiB",
        args.runner,
        args.chunk_samples,
        args.overlap,
        args.threads,
        end_frame - start_frame,
        peak_rss_mib()
    );

    if let Some(dir) = &args.out_dir {
        fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
        write_wav_f32(&dir.join("vocals.wav"), &four.vocals, rate)?;
        write_wav_f32(&dir.join("bass.wav"), &four.bass, rate)?;
        write_wav_f32(&dir.join("drums.wav"), &four.drums, rate)?;
        write_wav_f32(&dir.join("other.wav"), &four.other, rate)?;
        println!("wrote 4 WAV stems to {}", dir.display());
    }
    if let Some(path) = &args.raw_out {
        write_f32_file(path, &four.vocals)?;
    }
    if let Some(dir) = &args.raw_out_all {
        fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
        write_f32_file(&dir.join("vocals.f32"), &four.vocals)?;
        write_f32_file(&dir.join("bass.f32"), &four.bass)?;
        write_f32_file(&dir.join("drums.f32"), &four.drums)?;
        write_f32_file(&dir.join("other.f32"), &four.other)?;
    }
    Ok(())
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn read_f32_file(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if !bytes.len().is_multiple_of(4) {
        return Err(format!("{} size is not a multiple of 4 bytes", path.display()));
    }
    Ok(bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect())
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn write_f32_file(path: &Path, data: &[f32]) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(data.len() * 4);
    for &v in data {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    fs::write(path, &bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn error_stats(got: &[f32], reference: &[f32]) -> (f32, f64, f64) {
    let mut max_err = 0.0f32;
    let mut sq_err = 0.0f64;
    let mut sq_ref = 0.0f64;
    for (&g, &r) in got.iter().zip(reference) {
        let e = (g - r).abs();
        if e > max_err {
            max_err = e;
        }
        sq_err += f64::from(e) * f64::from(e);
        sq_ref += f64::from(r) * f64::from(r);
    }
    let rmse = (sq_err / got.len().max(1) as f64).sqrt();
    let snr = if sq_err > 0.0 { 10.0 * (sq_ref / sq_err).log10() } else { f64::INFINITY };
    (max_err, rmse, snr)
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn peak_rss_mib() -> f64 {
    let Ok(text) = fs::read_to_string("/proc/self/status") else { return 0.0 };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: f64 = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            return kb / 1024.0;
        }
    }
    0.0
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn read_wav_stereo(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let data = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(format!("{} is not a RIFF/WAVE file", path.display()));
    }
    let mut pos = 12usize;
    let mut fmt_tag = 0u16;
    let mut channels = 0u16;
    let mut rate = 0u32;
    let mut bits = 0u16;
    let mut pcm: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]) as usize;
        pos += 8;
        let end = pos.checked_add(size).ok_or("bad wav chunk size")?;
        if end > data.len() {
            return Err("truncated wav chunk".into());
        }
        if id == b"fmt " && size >= 16 {
            fmt_tag = u16::from_le_bytes([data[pos], data[pos + 1]]);
            channels = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
            rate = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]);
            bits = u16::from_le_bytes([data[pos + 14], data[pos + 15]]);
        } else if id == b"data" {
            pcm = Some(&data[pos..end]);
        }
        pos = end + (size % 2);
    }

    let raw = pcm.ok_or("wav missing data chunk")?;
    if channels != 1 && channels != 2 {
        return Err(format!("unsupported channel count: {channels}"));
    }
    let bps = usize::from(bits) / 8;
    let frames = raw.len() / (bps.max(1) * usize::from(channels));
    let mut out = Vec::with_capacity(frames * 2);
    for f in 0..frames {
        for ch in 0..2usize {
            let src_ch = ch.min(usize::from(channels) - 1);
            let off = (f * usize::from(channels) + src_ch) * bps;
            let s = match (fmt_tag, bits) {
                (1, 16) => i16::from_le_bytes([raw[off], raw[off + 1]]) as f32 / 32_768.0,
                (1, 24) => {
                    let v = ((raw[off] as i32) | ((raw[off + 1] as i32) << 8) | ((raw[off + 2] as i32) << 16)) << 8 >> 8;
                    v as f32 / 8_388_608.0
                }
                (3, 32) => f32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]),
                _ => return Err(format!("unsupported wav format tag={fmt_tag} bits={bits}")),
            };
            out.push(s);
        }
    }
    Ok((out, rate))
}

#[cfg(any(feature = "scformer-rten", feature = "scformer-ort"))]
fn write_wav_f32(path: &Path, samples: &[f32], rate: u32) -> Result<(), String> {
    let data_bytes = (samples.len() * 4) as u32;
    let byte_rate = rate * 2 * 4;
    let mut buf = Vec::with_capacity(44 + samples.len() * 4);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    buf.extend_from_slice(&2u16.to_le_bytes()); // stereo
    buf.extend_from_slice(&rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&8u16.to_le_bytes()); // block align
    buf.extend_from_slice(&32u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    fs::write(path, &buf).map_err(|e| format!("write {}: {e}", path.display()))
}
