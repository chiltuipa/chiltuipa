//! End-to-end cost measurement for one DJ mode change across all DJ crates, all in Rust.
//!
//! Usage:
//!   dj_change A.flac B.flac --models DIR --threads N --out mix.wav --json cost.json \[options\]
//!
//! No window, no audio device, no network.

mod audio;
mod loudness;
mod metrics;
mod vad;

use audio::{decode_full, decode_window_f32, read_f32_raw, scan_streaming, write_f32_raw, write_wav_i16, SongAudio};
use chilpa_chiltuipa_beats::{self as beats, Beat as RawBeat, Found as BeatsFound, Model as BeatModel};
use chilpa_chiltuipa_dj::{self as dj_fmt, MixSheet as ValidSheet, Song as ValidSong, SHEET_VERSION};
use chilpa_chiltuipa_dj_plan::{
    self as dj_plan, Beat as PlanBeat, Ending, EndingKind, Mark, Marks, Song as PlanSong, SongNotes as PlanNotes,
    Voice as PlanVoice,
};
use chilpa_chiltuipa_lines::{
    check_voice_gate_stereo, find_lines, place_line, Placement, PlacementResult, TwoStems, VoiceGateOptions,
};
use chilpa_chiltuipa_mixer::{Deck, Format as MixFormat, Mixer};
use chilpa_chiltuipa_separate::{Cancel, RtenRunner, ScFormer, Sound as SepSound};
use chilpa_chiltuipa_tempo::{shift as pitch_shift, Speeds, Stretch};
use metrics::{read_status_kb, CostReport, LiftedSummary, StepCost, StepTimer};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[derive(Clone)]
struct Args {
    song_a: PathBuf,
    song_b: PathBuf,
    models: PathBuf,
    beat_model: Option<PathBuf>,
    sep_model: Option<PathBuf>,
    threads: usize,
    out: PathBuf,
    json: Option<PathBuf>,
    helper: bool,
    analyze_a: bool,
    audio_fmt: String,
    sep_seconds: f64,
    sep_chunk_seconds: f64,
    sep_border_pad: bool,
    sep_step_samples: Option<usize>,
    sep_fade_samples: Option<usize>,
    sep_hann_fade: bool,
    beats_window_s: f64,
    share_spec: bool,
    order: String,
    skip_separate: bool,
    // Internal child-process helper arguments.
    helper_step: Option<String>,
    helper_in_a: Option<PathBuf>,
    helper_out_v: Option<PathBuf>,
    helper_out_m: Option<PathBuf>,
    helper_out_json: Option<PathBuf>,
    helper_rate: u32,
    helper_begins_at: f64,
}

fn parse_args() -> Result<Args, String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut positional = Vec::new();
    let mut models = PathBuf::from(".");
    let mut beat_model = None;
    let mut sep_model = None;
    let mut threads = 1usize;
    let mut out = PathBuf::from("mix.wav");
    let mut json = None;
    let mut helper = false;
    let mut analyze_a = false;
    let mut audio_fmt = String::from("f32");
    let mut sep_seconds = 30.0_f64;
    let mut sep_chunk_seconds = 8.0_f64;
    let mut sep_border_pad = false;
    let mut sep_step_samples = Some(323_400usize);
    let mut sep_fade_samples = Some(11_025usize);
    let mut sep_hann_fade = true;
    let mut beats_window_s = 0.0_f64;
    let mut share_spec = false;
    let mut order = String::from("default");
    let mut skip_separate = false;

    let mut helper_step = None;
    let mut helper_in_a = None;
    let mut helper_out_v = None;
    let mut helper_out_m = None;
    let mut helper_out_json = None;
    let mut helper_rate = 44_100u32;
    let mut helper_begins_at = 0.0_f64;

    let mut i = 0;
    while i < argv.len() {
        let next = |i: &mut usize, flag: &str| -> Result<String, String> {
            *i += 1;
            argv.get(*i).cloned().ok_or_else(|| format!("missing value for {flag}"))
        };
        match argv[i].as_str() {
            "--models" => models = PathBuf::from(next(&mut i, "--models")?),
            "--beat-model" => beat_model = Some(PathBuf::from(next(&mut i, "--beat-model")?)),
            "--sep-model" => sep_model = Some(PathBuf::from(next(&mut i, "--sep-model")?)),
            "--threads" => threads = next(&mut i, "--threads")?.parse().map_err(|_| "bad --threads")?,
            "--out" => out = PathBuf::from(next(&mut i, "--out")?),
            "--json" => json = Some(PathBuf::from(next(&mut i, "--json")?)),
            "--helper" => helper = true,
            "--analyze-a" => analyze_a = true,
            "--audio-fmt" => {
                audio_fmt = next(&mut i, "--audio-fmt")?;
                if !matches!(audio_fmt.as_str(), "f32" | "i16" | "stream") {
                    return Err("--audio-fmt must be f32, i16, or stream".into());
                }
            }
            "--sep-seconds" => sep_seconds = next(&mut i, "--sep-seconds")?.parse().map_err(|_| "bad --sep-seconds")?,
            "--sep-chunk-seconds" => {
                sep_chunk_seconds = next(&mut i, "--sep-chunk-seconds")?.parse().map_err(|_| "bad --sep-chunk-seconds")?
            }
            "--sep-border-pad" => {
                sep_border_pad = true;
                sep_step_samples = None;
                sep_fade_samples = None;
                sep_hann_fade = false;
            }
            "--sep-no-border-pad" => sep_border_pad = false,
            "--sep-step-samples" => {
                sep_step_samples = Some(next(&mut i, "--sep-step-samples")?.parse().map_err(|_| "bad --sep-step-samples")?)
            }
            "--sep-fade-samples" => {
                sep_fade_samples = Some(next(&mut i, "--sep-fade-samples")?.parse().map_err(|_| "bad --sep-fade-samples")?)
            }
            "--sep-hann-fade" => sep_hann_fade = true,
            "--sep-linear-fade" => sep_hann_fade = false,
            "--beats-window" => beats_window_s = next(&mut i, "--beats-window")?.parse().map_err(|_| "bad --beats-window")?,
            "--share-spec" => share_spec = true,
            "--order" => {
                order = next(&mut i, "--order")?;
                if !matches!(order.as_str(), "default" | "plan-first") {
                    return Err("--order must be default or plan-first".into());
                }
            }
            "--skip-separate" => skip_separate = true,
            "--helper-step" => helper_step = Some(next(&mut i, "--helper-step")?),
            "--helper-in" => helper_in_a = Some(PathBuf::from(next(&mut i, "--helper-in")?)),
            "--helper-out-v" => helper_out_v = Some(PathBuf::from(next(&mut i, "--helper-out-v")?)),
            "--helper-out-m" => helper_out_m = Some(PathBuf::from(next(&mut i, "--helper-out-m")?)),
            "--helper-out-json" => helper_out_json = Some(PathBuf::from(next(&mut i, "--helper-out-json")?)),
            "--helper-rate" => helper_rate = next(&mut i, "--helper-rate")?.parse().map_err(|_| "bad --helper-rate")?,
            "--helper-begins-at" => {
                helper_begins_at = next(&mut i, "--helper-begins-at")?.parse().map_err(|_| "bad --helper-begins-at")?
            }
            other if !other.starts_with("--") => positional.push(PathBuf::from(other)),
            other => return Err(format!("unknown flag: {other}")),
        }
        i += 1;
    }

    if helper_step.is_none() && positional.len() != 2 {
        return Err("usage: dj_change A.flac B.flac --models DIR --threads N --out mix.wav --json cost.json".into());
    }
    let song_a = positional.first().cloned().unwrap_or_default();
    let song_b = positional.get(1).cloned().unwrap_or_default();

    Ok(Args {
        song_a,
        song_b,
        models,
        beat_model,
        sep_model,
        threads: threads.clamp(1, 16),
        out,
        json,
        helper,
        analyze_a,
        audio_fmt,
        sep_seconds: sep_seconds.clamp(1.0, 30.0),
        sep_chunk_seconds: sep_chunk_seconds.clamp(2.0, 16.0),
        sep_border_pad,
        sep_step_samples,
        sep_fade_samples,
        sep_hann_fade,
        beats_window_s: beats_window_s.max(0.0),
        share_spec,
        order,
        skip_separate,
        helper_step,
        helper_in_a,
        helper_out_v,
        helper_out_m,
        helper_out_json,
        helper_rate,
        helper_begins_at,
    })
}

fn find_model(override_path: Option<&Path>, dir: &Path, candidates: &[&str]) -> Option<PathBuf> {
    if let Some(p) = override_path {
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    for name in candidates {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    if let Some(step) = args.helper_step.clone() {
        return run_helper_child(&step, &args);
    }
    run_pipeline(&args)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct HelperBeatsOut {
    beats: Vec<(f64, u8, f64, f64)>,
    phrases: Vec<(f64, u8, f64)>,
    notes: Vec<(f64, f64, [f64; 12])>,
    cost: StepCost,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct HelperSepOut {
    cost: StepCost,
}

fn run_helper_child(step: &str, args: &Args) -> Result<(), String> {
    match step {
        "beats" => {
            let timer = StepTimer::start("beats_child");
            let in_path = args.helper_in_a.as_deref().ok_or("missing --helper-in")?;
            let out_json = args.helper_out_json.as_deref().ok_or("missing --helper-out-json")?;
            let model_path = find_model(
                args.beat_model.as_deref(),
                &args.models,
                &["beat_this-small0.ckpt", "small0.ckpt"],
            )
            .ok_or("beat model not found")?;
            let mono = read_f32_raw(in_path)?;
            let found = run_beats_model(&mono, args.helper_rate, args.helper_begins_at, &model_path, args.threads)?;
            let mut cost = timer.finish(format!(
                "helper model={} beats={} threads={}",
                model_path.file_name().and_then(|n| n.to_str()).unwrap_or("ckpt"),
                found.beats.len(),
                args.threads
            ));
            cost.helper = true;
            let payload = HelperBeatsOut {
                beats: found.beats.into_iter().map(|b| (b.time, b.place, b.certainty, b.place_certainty)).collect(),
                phrases: found.phrases.into_iter().map(|p| (p.time, p.bars, p.certainty)).collect(),
                notes: found.notes.into_iter().map(|n| (n.from, n.to, n.strength)).collect(),
                cost,
            };
            let text = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
            fs::write(out_json, text).map_err(|e| e.to_string())
        }
        "separate" => {
            let timer = StepTimer::start("separate_child");
            let in_path = args.helper_in_a.as_deref().ok_or("missing --helper-in")?;
            let out_v = args.helper_out_v.as_deref().ok_or("missing --helper-out-v")?;
            let out_m = args.helper_out_m.as_deref().ok_or("missing --helper-out-m")?;
            let out_json = args.helper_out_json.as_deref().ok_or("missing --helper-out-json")?;
            let model_path = find_model(
                args.sep_model.as_deref(),
                &args.models,
                &["sc8_sr_qlin_loop7_all.onnx", "scf/sc8_sr_qlin_loop7_all.onnx"],
            )
            .ok_or("separator model not found")?;
            let stereo = read_f32_raw(in_path)?;
            let (vocals, music, note) = run_scformer(&stereo, args.helper_rate, &model_path, args)?;
            write_f32_raw(out_v, &vocals)?;
            write_f32_raw(out_m, &music)?;
            drop(vocals);
            drop(music);
            let mut cost = timer.finish(format!("helper {note}"));
            cost.helper = true;
            let text = serde_json::to_string(&HelperSepOut { cost }).map_err(|e| e.to_string())?;
            fs::write(out_json, text).map_err(|e| e.to_string())
        }
        other => Err(format!("unknown helper step: {other}")),
    }
}

fn run_beats_model(mono: &[f32], rate: u32, begins_at: f64, model_path: &Path, threads: usize) -> Result<BeatsFound, String> {
    let bytes = fs::read(model_path).map_err(|e| format!("read {}: {e}", model_path.display()))?;
    let model = BeatModel::read(&bytes).map_err(|e| format!("beat model: {e}"))?;
    drop(bytes);
    let found = model.look_with_threads(mono, rate, begins_at, threads).map_err(|e| format!("beat look: {e}"))?;
    drop(model);
    Ok(found)
}

/// Chooses the `[start_frame, end_frame)` window for song A's beat detection so it does not
/// land inside a fade-out tail or sparse outro. Finds the last 5 s stretch whose mean 100 ms
/// level is still within 6 dB of the song's integrated loudness (ignoring brief tail swells
/// like on 64450.flac), falling back to the last single bucket within 6 dB or the song end.
fn select_beats_window_a(
    rate: u32,
    total_frames: usize,
    level: &[f64],
    integrated_lufs: f64,
    window_s: f64,
) -> (usize, usize) {
    if window_s <= 0.0 || total_frames == 0 {
        return (0, total_frames);
    }
    let win_frames = ((window_s * f64::from(rate)).round() as usize).min(total_frames);
    if win_frames >= total_frames {
        return (0, total_frames);
    }
    let thresh = integrated_lufs - 6.0;
    let sustained = 50usize; // 5 s at 100 ms per bucket
    let last_bucket = if level.len() >= sustained {
        (0..=level.len() - sustained)
            .rev()
            .find(|&start| {
                let sum: f64 = level[start..start + sustained].iter().sum();
                sum / sustained as f64 >= thresh
            })
            .map(|start| start + sustained)
            .or_else(|| level.iter().rposition(|&l| l >= thresh).map(|i| i + 1))
    } else {
        level.iter().rposition(|&l| l >= thresh).map(|i| i + 1)
    };
    let end_frame = last_bucket
        .map(|end_idx| {
            let end_s = end_idx as f64 * loudness::LEVEL_SECONDS;
            ((end_s * f64::from(rate)).round() as usize).min(total_frames)
        })
        .unwrap_or(total_frames);
    if end_frame <= win_frames {
        (0, win_frames)
    } else {
        (end_frame - win_frames, end_frame)
    }
}

fn run_scformer(stereo: &[f32], rate: u32, model_path: &Path, args: &Args) -> Result<(Vec<f32>, Vec<f32>, String), String> {
    let chunk_samples = (args.sep_chunk_seconds * f64::from(rate.min(44_100))).round() as usize;
    let runner = RtenRunner::load_file_opts(model_path, args.threads, false)
        .map_err(|e| format!("rten load {}: {e}", model_path.display()))?;
    let mut sep = ScFormer::from_runner(runner, chunk_samples)
        .with_border_pad(args.sep_border_pad)
        .with_hann_fade(args.sep_hann_fade);
    if let Some(step) = args.sep_step_samples {
        sep = sep.with_step_samples(step);
    }
    if let Some(fade) = args.sep_fade_samples {
        sep = sep.with_fade_samples(fade);
    }
    let four = sep
        .separate_four(SepSound { samples: stereo, channels: 2, rate }, &Cancel::new())
        .map_err(|e| format!("scformer separate: {e}"))?;
    drop(sep);
    let cleaned: Vec<f32> = stereo.iter().map(|&s| if s.is_finite() { s.clamp(-8.0, 8.0) } else { 0.0 }).collect();
    let separated = four.into_separated(&cleaned);
    let dur_s = (stereo.len() / 2) as f64 / f64::from(rate.max(1));
    let note = format!(
        "model={} dur={dur_s:.1}s chunk={:.1}s border_pad={} threads={}",
        model_path.file_name().and_then(|n| n.to_str()).unwrap_or("onnx"),
        args.sep_chunk_seconds,
        args.sep_border_pad,
        args.threads
    );
    Ok((separated.voice, separated.music, note))
}

fn call_helper_beats(step_label: &str, mono: &[f32], rate: u32, begins_at: f64, args: &Args) -> Result<(BeatsFound, StepCost), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = make_tmp_dir(step_label)?;
    let in_path = dir.join("in.f32");
    let out_json = dir.join("out.json");
    let timer_parent = Instant::now();
    write_f32_raw(&in_path, mono)?;
    let mut cmd = Command::new(exe);
    cmd.args(["--helper-step", "beats", "--models"])
        .arg(&args.models)
        .args(["--helper-in"])
        .arg(&in_path)
        .args(["--helper-out-json"])
        .arg(&out_json)
        .args(["--helper-rate", &rate.to_string(), "--helper-begins-at", &begins_at.to_string(), "--threads", &args.threads.to_string()]);
    if let Some(bm) = &args.beat_model {
        cmd.arg("--beat-model").arg(bm);
    }
    let status = cmd.status().map_err(|e| format!("spawn helper beats: {e}"))?;
    if !status.success() {
        let _ = fs::remove_file(&in_path);
        let _ = fs::remove_file(&out_json);
        let _ = fs::remove_dir(&dir);
        return Err(format!("helper beats exited with {status}"));
    }
    let text = fs::read_to_string(&out_json).map_err(|e| e.to_string())?;
    let parsed: HelperBeatsOut = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&in_path);
    let _ = fs::remove_file(&out_json);
    let _ = fs::remove_dir(&dir);

    let found = BeatsFound {
        beats: parsed
            .beats
            .into_iter()
            .map(|(time, place, certainty, place_certainty)| RawBeat { time, place, certainty, place_certainty })
            .collect(),
        phrases: parsed
            .phrases
            .into_iter()
            .map(|(time, bars, certainty)| beats::Phrase { time, bars, certainty })
            .collect(),
        notes: parsed
            .notes
            .into_iter()
            .map(|(from, to, strength)| beats::Notes { from, to, strength })
            .collect(),
    };
    let mut cost = parsed.cost;
    cost.step = step_label.to_string();
    cost.wall_ms = timer_parent.elapsed().as_secs_f64() * 1000.0;
    let parent_rss = read_status_kb("VmRSS:");
    cost.vmrss_after_kb = parent_rss;
    cost.note = format!("{} parent={:.1}MiB", cost.note, parent_rss as f64 / 1024.0);
    Ok((found, cost))
}

fn call_helper_separate(step_label: &str, stereo: &[f32], rate: u32, args: &Args) -> Result<(Vec<f32>, Vec<f32>, StepCost), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = make_tmp_dir(step_label)?;
    let in_path = dir.join("in.f32");
    let out_v = dir.join("v.f32");
    let out_m = dir.join("m.f32");
    let out_json = dir.join("out.json");
    let timer_parent = Instant::now();
    write_f32_raw(&in_path, stereo)?;
    let mut cmd = Command::new(exe);
    cmd.args(["--helper-step", "separate", "--models"])
        .arg(&args.models)
        .args(["--helper-in"])
        .arg(&in_path)
        .args(["--helper-out-v"])
        .arg(&out_v)
        .args(["--helper-out-m"])
        .arg(&out_m)
        .args(["--helper-out-json"])
        .arg(&out_json)
        .args([
            "--helper-rate",
            &rate.to_string(),
            "--threads",
            &args.threads.to_string(),
            "--sep-chunk-seconds",
            &args.sep_chunk_seconds.to_string(),
        ]);
    if args.sep_border_pad {
        cmd.arg("--sep-border-pad");
    } else {
        cmd.arg("--sep-no-border-pad");
    }
    if let Some(step) = args.sep_step_samples {
        cmd.args(["--sep-step-samples", &step.to_string()]);
    }
    if let Some(fade) = args.sep_fade_samples {
        cmd.args(["--sep-fade-samples", &fade.to_string()]);
    }
    cmd.arg(if args.sep_hann_fade { "--sep-hann-fade" } else { "--sep-linear-fade" });
    if let Some(sm) = &args.sep_model {
        cmd.arg("--sep-model").arg(sm);
    }
    let status = cmd.status().map_err(|e| format!("spawn helper separate: {e}"))?;
    if !status.success() {
        for p in [&in_path, &out_v, &out_m, &out_json] {
            let _ = fs::remove_file(p);
        }
        let _ = fs::remove_dir(&dir);
        return Err(format!("helper separate exited with {status}"));
    }
    let vocals = read_f32_raw(&out_v)?;
    let music = read_f32_raw(&out_m)?;
    let text = fs::read_to_string(&out_json).map_err(|e| e.to_string())?;
    let parsed: HelperSepOut = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    for p in [&in_path, &out_v, &out_m, &out_json] {
        let _ = fs::remove_file(p);
    }
    let _ = fs::remove_dir(&dir);
    let mut cost = parsed.cost;
    cost.step = step_label.to_string();
    cost.wall_ms = timer_parent.elapsed().as_secs_f64() * 1000.0;
    let parent_rss = read_status_kb("VmRSS:");
    cost.vmrss_after_kb = parent_rss;
    cost.note = format!("{} parent={:.1}MiB", cost.note, parent_rss as f64 / 1024.0);
    Ok((vocals, music, cost))
}

fn make_tmp_dir(tag: &str) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("dj_change_{}_{}", std::process::id(), tag));
    fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    Ok(dir)
}

fn to_plan_notes(
    loudness: f64,
    level: &[f64],
    duration: f64,
    found: &BeatsFound,
    voices: &[PlanVoice],
) -> PlanNotes {
    let first_sound = level.iter().position(|&l| l > -60.0).map(|i| Mark { time: i as f64 * 0.1, certainty: 0.7 });
    let last_sound = level.iter().rposition(|&l| l > -60.0).map(|i| Mark { time: ((i + 1) as f64 * 0.1).min(duration), certainty: 0.7 });
    let tail_drop = level.iter().rev().take(20).filter(|&&l| l < loudness - 15.0).count();
    let ending = Some(Ending {
        kind: if tail_drop >= 10 { EndingKind::Fade } else { EndingKind::Hit },
        certainty: 0.5,
    });
    PlanNotes {
        loudness: Some(loudness),
        level: Some(level.to_vec()),
        marks: Marks { first_sound, intro_end: None, outro_start: None, last_sound },
        ending,
        beats: Some(found.beats.iter().map(|b| PlanBeat { time: b.time, place: b.place, certainty: b.certainty }).collect()),
        phrases: Some(found.phrases.iter().map(|p| Mark { time: p.time, certainty: p.certainty }).collect()),
        voices: Some(voices.to_vec()),
        notes: Some(
            found
                .notes
                .iter()
                .map(|n| dj_plan::Chroma { from: n.from, to: n.to, strength: n.strength, certainty: 0.5 })
                .collect(),
        ),
    }
}

fn validate_with_dj_format(set: &dj_plan::Set) -> bool {
    let songs: Vec<ValidSong> = set
        .sheet
        .songs
        .iter()
        .map(|s| ValidSong { file: s.file.clone(), duration: s.duration, gain: s.gain })
        .collect();
    let changes: Vec<dj_fmt::Change> = set
        .sheet
        .changes
        .iter()
        .map(|c| {
            let kind = match c.kind {
                dj_plan::Kind::Joined => dj_fmt::Kind::Joined,
                dj_plan::Kind::LastHit => dj_fmt::Kind::LastHit,
                dj_plan::Kind::CleanCut => dj_fmt::Kind::CleanCut,
                dj_plan::Kind::EchoAndDrop => dj_fmt::Kind::EchoAndDrop,
                dj_plan::Kind::Fade => dj_fmt::Kind::Fade,
                dj_plan::Kind::BassHandover => dj_fmt::Kind::BassHandover,
                dj_plan::Kind::LongBlend => dj_fmt::Kind::LongBlend,
                dj_plan::Kind::HalfOrDouble => dj_fmt::Kind::HalfOrDouble,
            };
            let pt = |p: &dj_plan::Point| dj_fmt::Point { at: p.at, value: p.value };
            dj_fmt::Change {
                kind,
                reason: c.reason.clone(),
                leave: dj_fmt::Leave {
                    begin: c.leave.begin,
                    end: c.leave.end,
                    gain: c.leave.gain.iter().map(pt).collect(),
                    music: Vec::new(),
                    speed: Vec::new(),
                },
                enter: dj_fmt::Enter {
                    after: c.enter.after,
                    from: c.enter.from,
                    gain: c.enter.gain.iter().map(pt).collect(),
                    music: Vec::new(),
                    speed: c.enter.speed.iter().map(pt).collect(),
                },
                bass: c.bass,
                repeats: c
                    .repeats
                    .iter()
                    .map(|r| dj_fmt::Repeat {
                        from: r.from,
                        to: r.to,
                        at: r.at,
                        every: r.every,
                        times: r.times,
                        fade: r.fade,
                        without_bass: r.without_bass,
                    })
                    .collect(),
            }
        })
        .collect();
    let sheet = ValidSheet { version: SHEET_VERSION, songs, changes };
    dj_fmt::MixSheet::to_json(&sheet).is_ok()
}

fn downmix_stereo_to_mono(stereo: &[f32]) -> Vec<f32> {
    stereo.as_chunks::<2>().0.iter().map(|p| 0.5 * (p[0] + p[1])).collect()
}

fn split_stereo(interleaved: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let n = interleaved.len() / 2;
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for p in interleaved.as_chunks::<2>().0 {
        l.push(p[0]);
        r.push(p[1]);
    }
    (l, r)
}

fn run_pipeline(args: &Args) -> Result<(), String> {
    let overall_start = Instant::now();
    let overall_cpu_start = metrics::read_cpu_ms();
    let mut steps: Vec<StepCost> = Vec::new();
    let beat_model_path = find_model(
        args.beat_model.as_deref(),
        &args.models,
        &["beat_this-small0.ckpt", "small0.ckpt"],
    );
    let sep_model_path = find_model(
        args.sep_model.as_deref(),
        &args.models,
        &["sc8_sr_qlin_loop7_all.onnx", "scf/sc8_sr_qlin_loop7_all.onnx"],
    );
    let voice_model_path = find_model(None, &args.models, &["frame_mn10_strong_1.pt"]);

    let streaming = args.audio_fmt == "stream";
    let as_i16 = args.audio_fmt == "i16";

    // Step 1 & 2: decode + loudness (combined streaming pass when --audio-fmt stream).
    let (mut audio_a, mut audio_b, rate_a, rate_b, frames_a, frames_b, loud_a, loud_b): (
        Option<SongAudio>,
        Option<SongAudio>,
        u32,
        u32,
        usize,
        usize,
        loudness::LoudnessResult,
        loudness::LoudnessResult,
    ) = if streaming {
        let t_dec = StepTimer::start("decode+loudness");
        let sa = scan_streaming(&args.song_a)?;
        let sb = scan_streaming(&args.song_b)?;
        let note = format!(
            "streamed (no full PCM in RAM) A={:.1}s ({:.1} LUFS) B={:.1}s ({:.1} LUFS)",
            sa.duration_s(),
            sa.loudness.integrated_lufs,
            sb.duration_s(),
            sb.loudness.integrated_lufs
        );
        steps.push(t_dec.finish(note));
        (None, None, sa.rate, sb.rate, sa.frames, sb.frames, sa.loudness, sb.loudness)
    } else {
        let t_dec = StepTimer::start("decode");
        let a = decode_full(&args.song_a, as_i16)?;
        let b = decode_full(&args.song_b, as_i16)?;
        let mb = (a.heap_bytes() + b.heap_bytes()) as f64 / (1024.0 * 1024.0);
        let note = format!("fmt={} A={:.1}s B={:.1}s pcm={mb:.1} MiB", args.audio_fmt, a.duration_s(), b.duration_s());
        let (ra, rb, fa, fb) = (a.rate, b.rate, a.frames, b.frames);
        steps.push(t_dec.finish(note));

        let t_loud = StepTimer::start("loudness");
        let la = match &a.data {
            audio::AudioData::F32(v) => loudness::measure_stereo_f32(v, a.rate),
            audio::AudioData::I16(v) => loudness::measure_stereo_i16(v, a.rate),
        };
        let lb = match &b.data {
            audio::AudioData::F32(v) => loudness::measure_stereo_f32(v, b.rate),
            audio::AudioData::I16(v) => loudness::measure_stereo_i16(v, b.rate),
        };
        let note = format!("BS.1770-4 (no crate) A={:.1} LUFS B={:.1} LUFS", la.integrated_lufs, lb.integrated_lufs);
        steps.push(t_loud.finish(note));
        (Some(a), Some(b), ra, rb, fa, fb, la, lb)
    };

    let dur_a = frames_a as f64 / f64::from(rate_a.max(1));
    let dur_b = frames_b as f64 / f64::from(rate_b.max(1));

    // Helper closures to fetch windowed stereo/mono without keeping whole songs when streaming.
    let load_mono_window = |song: &Option<SongAudio>, path: &Path, rate: u32, start_f: usize, end_f: usize| -> Result<Vec<f32>, String> {
        if let Some(a) = song {
            Ok(a.slice_mono_f32(start_f, end_f))
        } else {
            let (st, r) = decode_window_f32(path, start_f, end_f)?;
            debug_assert_eq!(r, rate);
            Ok(downmix_stereo_to_mono(&st))
        }
    };

    let (start_a_beats, end_a_beats) = select_beats_window_a(
        rate_a,
        frames_a,
        &loud_a.level,
        loud_a.integrated_lufs,
        args.beats_window_s,
    );
    let win_b = if args.beats_window_s > 0.0 {
        ((args.beats_window_s * f64::from(rate_b)).round() as usize).min(frames_b)
    } else {
        frames_b
    };
    let begins_a_beats = start_a_beats as f64 / f64::from(rate_a.max(1));

    // Optionally share the downsampled mono buffer between beats and voices steps.
    let mut shared_mono_a: Option<Vec<f32>> = None;
    let mut shared_mono_b: Option<Vec<f32>> = None;
    if args.share_spec {
        if args.analyze_a {
            shared_mono_a = Some(load_mono_window(&audio_a, &args.song_a, rate_a, start_a_beats, end_a_beats)?);
        }
        shared_mono_b = Some(load_mono_window(&audio_b, &args.song_b, rate_b, 0, win_b)?);
    }

    // Step 3: beats & first beats of bar of B (and optionally A).
    let run_one_beats = |label: &str, mono: &[f32], rate: u32, begins_at: f64| -> Result<(BeatsFound, StepCost), String> {
        if args.helper && beat_model_path.is_some() {
            return call_helper_beats(label, mono, rate, begins_at, args);
        }
        let timer = StepTimer::start(label);
        if let Some(mp) = &beat_model_path {
            let found = run_beats_model(mono, rate, begins_at, mp, args.threads)?;
            let note = format!(
                "model={} at={begins_at:.1}..{:.1}s dur={:.1}s beats={} threads={}",
                mp.file_name().and_then(|n| n.to_str()).unwrap_or("ckpt"),
                begins_at + mono.len() as f64 / f64::from(rate.max(1)),
                mono.len() as f64 / f64::from(rate.max(1)),
                found.beats.len(),
                args.threads
            );
            Ok((found, timer.finish(note)))
        } else {
            let found = beats::look_with_threads(mono, rate, begins_at, args.threads).map_err(|e| format!("beats::look: {e}"))?;
            let note = format!("no model (math fallback) beats={} threads={}", found.beats.len(), args.threads);
            Ok((found, timer.finish(note)))
        }
    };

    let found_b = {
        let mono_b_owned;
        let mono_b: &[f32] = if let Some(ref m) = shared_mono_b {
            m
        } else {
            mono_b_owned = load_mono_window(&audio_b, &args.song_b, rate_b, 0, win_b)?;
            &mono_b_owned
        };
        let (fb, cost) = run_one_beats("beats_b", mono_b, rate_b, 0.0)?;
        steps.push(cost);
        fb
    };

    let found_a = if args.analyze_a {
        let mono_a_owned;
        let mono_a: &[f32] = if let Some(ref m) = shared_mono_a {
            m
        } else {
            mono_a_owned = load_mono_window(&audio_a, &args.song_a, rate_a, start_a_beats, end_a_beats)?;
            &mono_a_owned
        };
        let (fa, cost) = run_one_beats("beats_a", mono_a, rate_a, begins_a_beats)?;
        steps.push(cost);
        fa
    } else {
        steps.push(StepCost {
            step: "beats_a".into(),
            wall_ms: 0.0,
            cpu_ms: 0.0,
            vmhwm_step_kb: read_status_kb("VmHWM:"),
            vmrss_after_kb: read_status_kb("VmRSS:"),
            clear_refs_ok: true,
            note: "skipped (A assumed known; pass --analyze-a to measure)".into(),
            helper: false,
        });
        BeatsFound::default()
    };

    // Step 4: find where the voices are.
    let (voices_a, voices_b) = {
        let timer = StepTimer::start("voices");
        let mono_a_owned;
        let mono_a: &[f32] = if let Some(ref m) = shared_mono_a {
            m
        } else {
            mono_a_owned = load_mono_window(&audio_a, &args.song_a, rate_a, start_a_beats, end_a_beats)?;
            &mono_a_owned
        };
        let mono_b_owned;
        let mono_b: &[f32] = if let Some(ref m) = shared_mono_b {
            m
        } else {
            mono_b_owned = load_mono_window(&audio_b, &args.song_b, rate_b, 0, win_b)?;
            &mono_b_owned
        };
        let va = vad::detect_voices(mono_a, rate_a, begins_a_beats, voice_model_path.as_deref())?;
        let vb = vad::detect_voices(mono_b, rate_b, 0.0, voice_model_path.as_deref())?;
        let note = if va.used_model {
            format!("model=frame_mn10 A={} B={}", va.spans.len(), vb.spans.len())
        } else {
            format!("fallback energy VAD (frame_mn10 missing) A={} B={}", va.spans.len(), vb.spans.len())
        };
        steps.push(timer.finish(note));
        (va.spans, vb.spans)
    };
    drop(shared_mono_a);
    drop(shared_mono_b);

    // Step 5: choose the exit in A and the entry in B (dj-plan + dj format validation).
    let (set, plan_kind, plan_reason, mix_sheet_valid) = {
        let timer = StepTimer::start("plan");
        let song_a = PlanSong {
            id: 1,
            file: args.song_a.display().to_string(),
            length: dur_a,
            album: None,
            as_is: false,
            notes: to_plan_notes(loud_a.integrated_lufs, &loud_a.level, dur_a, &found_a, &voices_a),
        };
        let song_b = PlanSong {
            id: 2,
            file: args.song_b.display().to_string(),
            length: dur_b,
            album: None,
            as_is: false,
            notes: to_plan_notes(loud_b.integrated_lufs, &loud_b.level, dur_b, &found_b, &voices_b),
        };
        let set = dj_plan::plan(&[song_a, song_b], &[]);
        let valid = validate_with_dj_format(&set);
        let (kind, reason) = set
            .plans
            .first()
            .map(|p| (format!("{:?}", p.change.kind), p.change.reason.clone()))
            .unwrap_or_else(|| ("None".into(), String::new()));
        let note = format!("kind={kind} sheet_valid={valid} reason=\"{reason}\"");
        steps.push(timer.finish(note));
        (set, kind, reason, valid)
    };

    let change = set.plans.first().map(|p| &p.change);
    let exit_a_s = change.map_or((dur_a - 15.0).max(0.0), |c| c.leave.end);
    let entry_b_s = change.map_or(0.0, |c| c.enter.from);
    let gain_a = set.sheet.songs.first().map_or(1.0, |s| s.gain);
    let gain_b = set.sheet.songs.get(1).map_or(1.0, |s| s.gain);

    // Choose at most `sep_seconds` (<= 30 s) around exit in A and entry in B.
    let sep_a_end = exit_a_s.min(dur_a);
    let sep_a_start = (sep_a_end - args.sep_seconds).max(0.0);
    let sep_b_start = entry_b_s.max(0.0).min(dur_b);
    let sep_b_end = (sep_b_start + args.sep_seconds).min(dur_b);

    let sa_f0 = (sep_a_start * f64::from(rate_a)).round() as usize;
    let sa_f1 = (sep_a_end * f64::from(rate_a)).round() as usize;
    let sb_f0 = (sep_b_start * f64::from(rate_b)).round() as usize;
    let sb_f1 = (sep_b_end * f64::from(rate_b)).round() as usize;

    let slice_a = if let Some(ref a) = audio_a {
        a.slice_f32(sa_f0, sa_f1)
    } else {
        decode_window_f32(&args.song_a, sa_f0, sa_f1)?.0
    };
    let slice_b = if let Some(ref b) = audio_b {
        b.slice_f32(sb_f0, sb_f1)
    } else {
        decode_window_f32(&args.song_b, sb_f0, sb_f1)?.0
    };

    // In `plan-first` order, release full-song PCM buffers before loading SC-Former!
    if args.order == "plan-first" {
        audio_a = None;
        audio_b = None;
    }

    // Step 6: separate only the parts needed (at most 30 s each) with SC-Former 8 s pieces.
    let (sep_a, sep_b) = if args.skip_separate || sep_model_path.is_none() {
        let note = if args.skip_separate {
            "skipped (--skip-separate)".into()
        } else {
            "skipped (separator model not found)".into()
        };
        steps.push(StepCost {
            step: "separate".into(),
            wall_ms: 0.0,
            cpu_ms: 0.0,
            vmhwm_step_kb: read_status_kb("VmHWM:"),
            vmrss_after_kb: read_status_kb("VmRSS:"),
            clear_refs_ok: true,
            note,
            helper: false,
        });
        let zero_a = vec![0.0f32; slice_a.len()];
        let zero_b = vec![0.0f32; slice_b.len()];
        ((zero_a, slice_a.clone()), (zero_b, slice_b.clone()))
    } else if args.helper {
        let (va, ma, ca) = call_helper_separate("separate_a", &slice_a, rate_a, args)?;
        steps.push(ca);
        let (vb, mb, cb) = call_helper_separate("separate_b", &slice_b, rate_b, args)?;
        steps.push(cb);
        ((va, ma), (vb, mb))
    } else {
        let mp = sep_model_path.as_deref().ok_or("separator model missing")?;
        let t_a = StepTimer::start("separate_a");
        let (va, ma, na) = run_scformer(&slice_a, rate_a, mp, args)?;
        steps.push(t_a.finish(na));
        let t_b = StepTimer::start("separate_b");
        let (vb, mb, nb) = run_scformer(&slice_b, rate_b, mp, args)?;
        steps.push(t_b.finish(nb));
        ((va, ma), (vb, mb))
    };

    // Step 7: voice gate and line choice.
    let (gate_verdict, placed_info, lifted_voice_stereo) = {
        let timer = StepTimer::start("gate_and_lines");
        let (va_l, va_r) = split_stereo(&sep_a.0);
        let (ma_l, ma_r) = split_stereo(&sep_a.1);
        let (vb_l, vb_r) = split_stereo(&sep_b.0);
        let (mb_l, mb_r) = split_stereo(&sep_b.1);
        let dur_sep_a = (va_l.len()) as f64 / f64::from(rate_a.max(1));
        let gate_opts = VoiceGateOptions::default();
        let gate = check_voice_gate_stereo(&va_l, &va_r, &ma_l, &ma_r, rate_a, 0.0, dur_sep_a, &gate_opts)
            .map_err(|e| format!("voice gate: {e}"))?;
        let gate_str = if gate.passed() {
            format!("pass (score={:.2})", gate.score)
        } else {
            format!("reject: {} (score={:.2})", gate.reason.map_or("unknown", |r| r.as_str()), gate.score)
        };

        let (va_mid, va_side, ma_mid) = TwoStems::from_stereo_with_side(&va_l, &va_r, &ma_l, &ma_r);
        let (vb_mid, vb_side, mb_mid) = TwoStems::from_stereo_with_side(&vb_l, &vb_r, &mb_l, &mb_r);
        let stems_a = TwoStems::new(&va_mid, &ma_mid, rate_a)
            .with_vocal_side(&va_side)
            .with_begins_at(sep_a_start);
        let stems_b = TwoStems::new(&vb_mid, &mb_mid, rate_b)
            .with_vocal_side(&vb_side)
            .with_begins_at(sep_b_start);
        let found_lines = find_lines(&stems_a, &found_a.beats, &[]).map_err(|e| format!("find_lines: {e}"))?;
        let mut placed: Option<Placement> = None;
        let mut lifted_slice: Option<Vec<f32>> = None;
        let mut no_fit_note = String::new();
        if let Some(line) = found_lines.lines.first() {
            match place_line(line, &stems_a, &found_a.beats, &stems_b, &found_b.beats, &[])
                .map_err(|e| format!("place_line: {e}"))?
            {
                PlacementResult::Fit(p) => {
                    let lf0 = ((line.from - sep_a_start).max(0.0) * f64::from(rate_a)).round() as usize;
                    let lf1 = ((line.to - sep_a_start).max(0.0) * f64::from(rate_a)).round() as usize;
                    let s0 = (lf0 * 2).min(sep_a.0.len());
                    let s1 = (lf1 * 2).min(sep_a.0.len()).max(s0);
                    lifted_slice = Some(sep_a.0[s0..s1].to_vec());
                    placed = Some(p);
                }
                PlacementResult::NoFit { message, .. } => no_fit_note = message,
            }
        }
        let note = match &placed {
            Some(p) => format!("gate={gate_str} lines={} placed={:.2}..{:.2}s ratio={:.3} shift={}", found_lines.lines.len(), p.at, p.ends_at, p.tempo_ratio, p.key_shift),
            None => format!("gate={gate_str} lines={} no_fit=\"{no_fit_note}\"", found_lines.lines.len()),
        };
        steps.push(timer.finish(note));
        (gate_str, placed, lifted_slice)
    };
    drop(sep_a);
    drop(sep_b);

    // Step 8: change tempo (and pitch if ±1 semitone) of the voice.
    let (stretched_voice, lifted_summary) = {
        let timer = StepTimer::start("tempo");
        if let (Some(voice), Some(p)) = (lifted_voice_stereo, placed_info.as_ref()) {
            let ratio = p.tempo_ratio.clamp(0.9, 1.1);
            let shifted = if p.key_shift != 0 {
                pitch_shift(&voice, rate_a, 2, f64::from(p.key_shift))
                    .map_err(|e| format!("pitch shift: {e}"))?
            } else {
                voice
            };
            let speeds = Speeds::steady(ratio).map_err(|e| format!("speeds: {e}"))?;
            let mut stretch = Stretch::new(rate_a, 2, speeds).map_err(|e| format!("stretch new: {e}"))?;
            let mut out = Vec::with_capacity(shifted.len());
            let block = 4096 * 2;
            let mut tmp = vec![0.0f32; block];
            for chunk in shifted.chunks(block) {
                stretch.push(chunk);
                loop {
                    let n = stretch.pull(&mut tmp);
                    if n == 0 {
                        break;
                    }
                    out.extend_from_slice(&tmp[..n]);
                }
            }
            stretch.end();
            loop {
                let n = stretch.pull(&mut tmp);
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&tmp[..n]);
            }
            let summary = LiftedSummary {
                from_s: p.at,
                to_s: p.ends_at,
                target_start_s: p.at,
                tempo_ratio: ratio,
                key_shift: p.key_shift,
                score: p.score,
            };
            let note = format!("ratio={ratio:.4} shift={} in={} out={} frames", p.key_shift, shifted.len() / 2, out.len() / 2);
            steps.push(timer.finish(note));
            (Some(out), Some(summary))
        } else {
            steps.push(timer.finish("not needed (no line placed; plain crossfade)"));
            (None, None)
        }
    };

    // Step 9: mix the change using chilpa-chiltuipa-mixer.
    let mixed = {
        let timer = StepTimer::start("mix");
        let mix_rate = rate_a;
        let fmt = MixFormat { rate: mix_rate, channels: 2 };
        let mut mixer = Mixer::new(fmt).map_err(|e| format!("mixer new: {e}"))?;
        mixer.set_gain(Deck::A, gain_a).map_err(|e| format!("gain a: {e}"))?;
        mixer.cue(fmt, gain_b).map_err(|e| format!("cue b: {e}"))?;
        let fade_len_s = 8.0_f64.min((slice_a.len() / 2) as f64 / f64::from(mix_rate.max(1)))
            .min((slice_b.len() / 2) as f64 / f64::from(mix_rate.max(1)));
        let lead_in_s = 4.0_f64;
        let fade_frames = (fade_len_s * f64::from(mix_rate)).round() as u64;
        let start_in = (lead_in_s * f64::from(mix_rate)).round() as u64;
        let mut out = Vec::new();
        if fade_frames >= (mix_rate / 10) as u64 && !slice_a.is_empty() && !slice_b.is_empty() {
            let _ = mixer.crossfade(start_in, fade_frames);
            let total_frames = ((lead_in_s + fade_len_s + 4.0) * f64::from(mix_rate)).round() as usize;
            let a_tail = if slice_a.len() / 2 > (lead_in_s + fade_len_s) as usize * mix_rate as usize {
                let keep = ((lead_in_s + fade_len_s) * f64::from(mix_rate)).round() as usize * 2;
                &slice_a[slice_a.len() - keep..]
            } else {
                &slice_a[..]
            };
            let mut a_pos = 0usize;
            let mut b_pos = 0usize;
            let block = 2048usize;
            out.reserve(total_frames * 2);
            while out.len() / 2 < total_frames {
                let rem = total_frames - out.len() / 2;
                let n = rem.min(block);
                let need = mixer.needed(n);
                let a_end = (a_pos + need.a * 2).min(a_tail.len());
                let b_end = (b_pos + need.b * 2).min(slice_b.len());
                let mut buf = vec![0.0f32; n * 2];
                let taken = mixer.process(&a_tail[a_pos..a_end], &slice_b[b_pos..b_end], &mut buf);
                a_pos = (a_pos + taken.a * 2).min(a_tail.len());
                b_pos = (b_pos + taken.b * 2).min(slice_b.len());
                out.extend_from_slice(&buf);
            }
            if let Some(voice) = stretched_voice {
                let off = (start_in as usize) * 2;
                for (i, &s) in voice.iter().enumerate() {
                    if let Some(slot) = out.get_mut(off + i) {
                        *slot = (*slot + s * 0.8).clamp(-1.0, 1.0);
                    }
                }
            }
        }
        let dur_out = (out.len() / 2) as f64 / f64::from(mix_rate.max(1));
        steps.push(timer.finish(format!("rendered {dur_out:.1}s gain_a={gain_a:.3} gain_b={gain_b:.3}")));
        out
    };
    drop(audio_a);
    drop(audio_b);

    // Step 10: write mix.wav.
    {
        let timer = StepTimer::start("write");
        write_wav_i16(&args.out, &mixed, rate_a)?;
        let mb = (mixed.len() * 2) as f64 / (1024.0 * 1024.0);
        steps.push(timer.finish(format!("wrote {} ({mb:.2} MiB)", args.out.display())));
    }

    let total_wall_ms = overall_start.elapsed().as_secs_f64() * 1000.0;
    let parent_cpu_ms = (metrics::read_cpu_ms() - overall_cpu_start).max(0.0);
    let child_cpu_ms: f64 = steps.iter().filter(|s| s.helper).map(|s| s.cpu_ms).sum();
    let total_cpu_ms = parent_cpu_ms + child_cpu_ms;
    let max_step_vmhwm_kb = steps.iter().map(|s| s.vmhwm_step_kb).max().unwrap_or(0);
    let overall_vmhwm_kb = read_status_kb("VmHWM:").max(max_step_vmhwm_kb);
    let end_vmrss_kb = read_status_kb("VmRSS:");

    let report = CostReport {
        arch: std::env::consts::ARCH.into(),
        os: std::env::consts::OS.into(),
        song_a: args.song_a.display().to_string(),
        song_b: args.song_b.display().to_string(),
        duration_a_s: dur_a,
        duration_b_s: dur_b,
        rate_a,
        rate_b,
        threads: args.threads,
        helper_mode: args.helper,
        analyze_a: args.analyze_a,
        audio_fmt: args.audio_fmt.clone(),
        sep_seconds: args.sep_seconds,
        sep_chunk_seconds: args.sep_chunk_seconds,
        sep_border_pad: args.sep_border_pad,
        sep_step_samples: args.sep_step_samples,
        sep_fade_samples: args.sep_fade_samples,
        sep_hann_fade: args.sep_hann_fade,
        beats_window_s: args.beats_window_s,
        share_spec: args.share_spec,
        order: args.order.clone(),
        total_wall_ms,
        total_cpu_ms,
        overall_vmhwm_kb,
        max_step_vmhwm_kb,
        end_vmrss_kb,
        plan_kind,
        plan_reason,
        mix_sheet_valid,
        gate_verdict,
        lifted_line: lifted_summary,
        steps,
    };

    print_table(&report);
    if let Some(json_path) = &args.json {
        let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        fs::write(json_path, text).map_err(|e| format!("write {}: {e}", json_path.display()))?;
    }
    Ok(())
}

fn print_table(r: &CostReport) {
    println!(
        "\n=== dj_change ({} {}, threads={}, helper={}, fmt={}, sep={:.0}s, beats_win={:.0}s, order={}) ===",
        r.arch, r.os, r.threads, r.helper_mode, r.audio_fmt, r.sep_seconds, r.beats_window_s, r.order
    );
    println!("A: {} ({:.1}s, {} Hz) -> B: {} ({:.1}s, {} Hz)", r.song_a, r.duration_a_s, r.rate_a, r.song_b, r.duration_b_s, r.rate_b);
    println!("{:<16} {:>9} {:>9} {:>10} {:>10}  note", "step", "wall ms", "cpu ms", "peak MiB", "kept MiB");
    println!("{:-<96}", "");
    for s in &r.steps {
        println!(
            "{:<16} {:>9.1} {:>9.1} {:>10.1} {:>10.1}  {}{}",
            s.step,
            s.wall_ms,
            s.cpu_ms,
            s.vmhwm_step_kb as f64 / 1024.0,
            s.vmrss_after_kb as f64 / 1024.0,
            if s.helper { "[child] " } else { "" },
            s.note
        );
    }
    println!("{:-<96}", "");
    println!(
        "{:<16} {:>9.1} {:>9.1} {:>10.1} {:>10.1}  plan={} gate={}",
        "TOTAL",
        r.total_wall_ms,
        r.total_cpu_ms,
        r.overall_vmhwm_kb as f64 / 1024.0,
        r.end_vmrss_kb as f64 / 1024.0,
        r.plan_kind,
        r.gate_verdict
    );
}

#[cfg(test)]
mod tests {
    use super::select_beats_window_a;

    #[test]
    fn beats_window_a_skips_fade_out_tail() {
        let rate = 10_000u32;
        let total = 200 * rate as usize;
        // 140 s loud (-14 LUFS), then 60 s fade-out with a brief 1.5 s swell in the middle.
        let mut level = vec![-14.0; 1400];
        level.extend((0..600).map(|i| -24.0 - i as f64 * 0.04));
        for b in &mut level[1800..1815] {
            *b = -16.0;
        }
        let (s, e) = select_beats_window_a(rate, total, &level, -14.0, 45.0);
        // Rolling 5 s mean drops below -20 dB shortly after 140 s, ignoring the 1.5 s swell at 180 s.
        assert!(e >= 140 * rate as usize && e <= 145 * rate as usize, "end_s={}", e as f64 / f64::from(rate));
        assert_eq!(e - s, 45 * rate as usize);
    }

    #[test]
    fn beats_window_a_normal_and_edge_cases() {
        let rate = 10_000u32;
        let total = 100 * rate as usize;
        let loud = vec![-14.0; 1000];
        assert_eq!(select_beats_window_a(rate, total, &loud, -14.0, 45.0), (55 * rate as usize, total));
        assert_eq!(select_beats_window_a(rate, total, &loud, -14.0, 0.0), (0, total));
        assert_eq!(select_beats_window_a(rate, total, &loud, -14.0, 120.0), (0, total));
        // Silent song and song entirely below threshold fall back to the trailing window.
        let silent = vec![-120.0; 1000];
        assert_eq!(select_beats_window_a(rate, total, &silent, -120.0, 45.0), (55 * rate as usize, total));
        assert_eq!(select_beats_window_a(rate, total, &silent, -14.0, 45.0), (55 * rate as usize, total));
        // Fade-out leaving fewer than `window_s` loud seconds clamps to [0, window_s].
        let mut early = vec![-14.0; 200];
        early.extend(vec![-40.0; 800]);
        assert_eq!(select_beats_window_a(rate, total, &early, -14.0, 45.0), (0, 45 * rate as usize));
    }
}
