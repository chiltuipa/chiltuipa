//! `chiltuipa-dj`: turns a list of songs into one continuous DJ stream.
//!
//! Commands:
//! - `look FILE`: prints `SongNotes` JSON (loudness, marks, ending; optional beats/voices).
//! - `plan FILES...`: writes a `MixSheet` JSON (`-o FILE` or stdout).
//! - `play SHEET`: renders a `MixSheet` JSON to a WAV file (`-o FILE`) or raw PCM on stdout.
//! - `run FILES...`: runs look, plan and play in one streaming command.
//! - `pass INPUT OUTPUT`: passes one file through (bit-identical when gain is 1 and rate matches).
use chilpa_chiltuipa_beats::Model as BeatsModel;
use chilpa_chiltuipa_dj::MixSheet;
use chilpa_chiltuipa_dj_stream::{
    look_file, plan_songs, render_pass, render_sheet_files, AudioSource, Error, FileSource, LookOptions, RawSink,
    RenderOptions, Result, SampleOut, StreamSink, WavSink,
};
use chilpa_chiltuipa_voices::Model as VoicesModel;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn usage() -> &'static str {
    "chiltuipa-dj - turn a list of songs into one continuous DJ stream

Usage:
  chiltuipa-dj look FILE [--beats] [--beats-model PATH] [--voices-model PATH]
  chiltuipa-dj plan FILES... [-o SHEET.json] [--beats] [--beats-model PATH] [--voices-model PATH] [--album]
  chiltuipa-dj play SHEET.json [-o OUT.wav | --raw f32|i16] [--rate HZ] [--channels N] [--float]
  chiltuipa-dj run FILES... [-o OUT.wav | --raw f32|i16] [--sheet SHEET.json] [--rate HZ] [--channels N] [--float]
                    [--beats] [--beats-model PATH] [--voices-model PATH] [--album]
  chiltuipa-dj pass INPUT OUTPUT [--gain FACTOR] [--rate HZ] [--float]
  chiltuipa-dj --version
  chiltuipa-dj --help
"
}

fn main() {
    if let Err(err) = run() {
        let _ = writeln!(io::stderr(), "error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        let _ = write!(io::stderr(), "{}", usage());
        return Err(Error::Args("missing command".to_string()));
    };
    match cmd {
        "--help" | "-h" | "help" => {
            let _ = write!(io::stdout(), "{}", usage());
            Ok(())
        }
        "--version" | "-V" => {
            let _ = writeln!(io::stdout(), "chiltuipa-dj {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "look" => cmd_look(&args[1..]),
        "plan" => cmd_plan(&args[1..]),
        "play" => cmd_play(&args[1..]),
        "run" => cmd_run(&args[1..]),
        "pass" => cmd_pass(&args[1..]),
        other => Err(Error::Args(format!("unknown command '{other}'\n\n{}", usage()))),
    }
}

fn next_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| Error::Args(format!("{flag} needs a value")))
}

fn load_beats_model(path: Option<&Path>) -> Result<Option<BeatsModel>> {
    let Some(p) = path else { return Ok(None) };
    let bytes = fs::read(p).map_err(|e| Error::Io(format!("{}: {e}", p.display())))?;
    BeatsModel::read(&bytes).map(Some).map_err(|e| Error::Beats(e.to_string()))
}

fn load_voices_model(path: Option<&Path>) -> Result<Option<VoicesModel>> {
    let Some(p) = path else { return Ok(None) };
    let bytes = fs::read(p).map_err(|e| Error::Io(format!("{}: {e}", p.display())))?;
    VoicesModel::read(&bytes).map(Some).map_err(|e| Error::Voices(e.to_string()))
}

fn make_sink(out: Option<&Path>, raw: Option<SampleOut>, rate: u32, channels: usize, float_wav: bool) -> Result<Box<dyn StreamSink>> {
    match (out, raw) {
        (Some(path), None) => {
            let fmt = if float_wav { SampleOut::F32 } else { SampleOut::I16 };
            Ok(Box::new(WavSink::create(path, rate, channels, fmt)?))
        }
        (None, Some(fmt)) => Ok(Box::new(RawSink::new(io::stdout(), fmt))),
        (Some(path), Some(fmt)) => {
            let file = fs::File::create(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
            Ok(Box::new(RawSink::new(file, fmt)))
        }
        (None, None) => Ok(Box::new(RawSink::new(io::stdout(), SampleOut::I16))),
    }
}

fn parse_raw(s: &str) -> Result<SampleOut> {
    match s {
        "f32" => Ok(SampleOut::F32),
        "i16" => Ok(SampleOut::I16),
        other => Err(Error::Args(format!("--raw expects 'f32' or 'i16', got '{other}'"))),
    }
}

fn cmd_look(args: &[String]) -> Result<()> {
    let mut file: Option<PathBuf> = None;
    let mut beats = false;
    let mut beats_model_path: Option<PathBuf> = None;
    let mut voices_model_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--beats" => beats = true,
            "--beats-model" => beats_model_path = Some(PathBuf::from(next_value(args, &mut i, "--beats-model")?)),
            "--voices-model" => voices_model_path = Some(PathBuf::from(next_value(args, &mut i, "--voices-model")?)),
            other if other.starts_with('-') => return Err(Error::Args(format!("unknown option '{other}'"))),
            other => {
                if file.is_some() {
                    return Err(Error::Args("look takes one file".to_string()));
                }
                file = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    let path = file.ok_or_else(|| Error::Args("look needs a file".to_string()))?;
    let bm = load_beats_model(beats_model_path.as_deref())?;
    let vm = load_voices_model(voices_model_path.as_deref())?;
    let opts = LookOptions { beats, beats_model: bm.as_ref(), voices_model: vm.as_ref() };
    let notes = look_file(&path, &opts)?;
    let json = notes.to_json().map_err(|e| Error::Format(e.to_string()))?;
    writeln!(io::stdout(), "{json}").map_err(|e| Error::Io(e.to_string()))
}

fn cmd_plan(args: &[String]) -> Result<()> {
    let mut files: Vec<String> = Vec::new();
    let mut out: Option<PathBuf> = None;
    let mut beats = false;
    let mut album = false;
    let mut beats_model_path: Option<PathBuf> = None;
    let mut voices_model_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => out = Some(PathBuf::from(next_value(args, &mut i, "-o")?)),
            "--beats" => beats = true,
            "--album" => album = true,
            "--beats-model" => beats_model_path = Some(PathBuf::from(next_value(args, &mut i, "--beats-model")?)),
            "--voices-model" => voices_model_path = Some(PathBuf::from(next_value(args, &mut i, "--voices-model")?)),
            other if other.starts_with('-') => return Err(Error::Args(format!("unknown option '{other}'"))),
            other => files.push(other.to_string()),
        }
        i += 1;
    }
    if files.is_empty() {
        return Err(Error::NoSongs);
    }
    let bm = load_beats_model(beats_model_path.as_deref())?;
    let vm = load_voices_model(voices_model_path.as_deref())?;
    let opts = LookOptions { beats, beats_model: bm.as_ref(), voices_model: vm.as_ref() };
    let mut analyzed = Vec::with_capacity(files.len());
    for f in &files {
        let notes = look_file(Path::new(f), &opts)?;
        analyzed.push((f.clone(), notes));
    }
    let sheet = plan_songs(&analyzed, album)?;
    let json = sheet.to_json().map_err(|e| Error::Format(e.to_string()))?;
    match out {
        Some(path) => fs::write(&path, format!("{json}\n")).map_err(|e| Error::Io(format!("{}: {e}", path.display()))),
        None => writeln!(io::stdout(), "{json}").map_err(|e| Error::Io(e.to_string())),
    }
}

fn cmd_play(args: &[String]) -> Result<()> {
    let mut sheet_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut raw: Option<SampleOut> = None;
    let mut rate: Option<u32> = None;
    let mut channels: Option<usize> = Some(2);
    let mut float_wav = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => out = Some(PathBuf::from(next_value(args, &mut i, "-o")?)),
            "--raw" => raw = Some(parse_raw(next_value(args, &mut i, "--raw")?)?),
            "--rate" => {
                let s = next_value(args, &mut i, "--rate")?;
                rate = Some(s.parse().map_err(|_| Error::Args(format!("invalid rate '{s}'")))?);
            }
            "--channels" => {
                let s = next_value(args, &mut i, "--channels")?;
                channels = Some(s.parse().map_err(|_| Error::Args(format!("invalid channels '{s}'")))?);
            }
            "--float" => float_wav = true,
            other if other.starts_with('-') => return Err(Error::Args(format!("unknown option '{other}'"))),
            other => {
                if sheet_path.is_some() {
                    return Err(Error::Args("play takes one sheet file".to_string()));
                }
                sheet_path = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    let path = sheet_path.ok_or_else(|| Error::Args("play needs a sheet file".to_string()))?;
    let text = fs::read_to_string(&path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
    let sheet = MixSheet::from_json(&text).map_err(|e| Error::BadSheet(e.to_string()))?;
    let base_dir = path.parent().map(Path::to_path_buf);
    let opts = RenderOptions { rate, channels, base_dir: base_dir.clone() };
    let first_path = chilpa_chiltuipa_dj_stream::resolve_song_path(&sheet.songs[0].file, base_dir.as_deref());
    let first_rate = FileSource::open(&first_path)?.format().rate;
    let out_rate = rate.unwrap_or(first_rate);
    let out_ch = channels.unwrap_or(2);
    let sink = make_sink(out.as_deref(), raw, out_rate, out_ch, float_wav)?;
    let report = render_sheet_files(&sheet, &opts, sink)?;
    let _ = writeln!(
        io::stderr(),
        "rendered {:.2} s at {} Hz ({} ch), peak {:.4}, {} change(s)",
        report.total_frames as f64 / f64::from(report.rate),
        report.rate,
        report.channels,
        report.peak,
        report.changes.len()
    );
    Ok(())
}

fn cmd_run(args: &[String]) -> Result<()> {
    let mut files: Vec<String> = Vec::new();
    let mut out: Option<PathBuf> = None;
    let mut sheet_out: Option<PathBuf> = None;
    let mut raw: Option<SampleOut> = None;
    let mut rate: Option<u32> = None;
    let mut channels: Option<usize> = Some(2);
    let mut float_wav = false;
    let mut beats = false;
    let mut album = false;
    let mut beats_model_path: Option<PathBuf> = None;
    let mut voices_model_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => out = Some(PathBuf::from(next_value(args, &mut i, "-o")?)),
            "--sheet" => sheet_out = Some(PathBuf::from(next_value(args, &mut i, "--sheet")?)),
            "--raw" => raw = Some(parse_raw(next_value(args, &mut i, "--raw")?)?),
            "--rate" => {
                let s = next_value(args, &mut i, "--rate")?;
                rate = Some(s.parse().map_err(|_| Error::Args(format!("invalid rate '{s}'")))?);
            }
            "--channels" => {
                let s = next_value(args, &mut i, "--channels")?;
                channels = Some(s.parse().map_err(|_| Error::Args(format!("invalid channels '{s}'")))?);
            }
            "--float" => float_wav = true,
            "--beats" => beats = true,
            "--album" => album = true,
            "--beats-model" => beats_model_path = Some(PathBuf::from(next_value(args, &mut i, "--beats-model")?)),
            "--voices-model" => voices_model_path = Some(PathBuf::from(next_value(args, &mut i, "--voices-model")?)),
            other if other.starts_with('-') => return Err(Error::Args(format!("unknown option '{other}'"))),
            other => files.push(other.to_string()),
        }
        i += 1;
    }
    if files.is_empty() {
        return Err(Error::NoSongs);
    }
    let bm = load_beats_model(beats_model_path.as_deref())?;
    let vm = load_voices_model(voices_model_path.as_deref())?;
    let look_opts = LookOptions { beats, beats_model: bm.as_ref(), voices_model: vm.as_ref() };

    let mut analyzed = Vec::with_capacity(files.len());
    for f in &files {
        let notes = look_file(Path::new(f), &look_opts)?;
        analyzed.push((f.clone(), notes));
    }
    let sheet = plan_songs(&analyzed, album)?;
    if let Some(sp) = sheet_out {
        let json = sheet.to_json().map_err(|e| Error::Format(e.to_string()))?;
        fs::write(&sp, format!("{json}\n")).map_err(|e| Error::Io(format!("{}: {e}", sp.display())))?;
    }
    let first_rate = FileSource::open(Path::new(&files[0]))?.format().rate;
    let out_rate = rate.unwrap_or(first_rate);
    let out_ch = channels.unwrap_or(2);
    let sink = make_sink(out.as_deref(), raw, out_rate, out_ch, float_wav)?;
    let render_opts = RenderOptions { rate: Some(out_rate), channels: Some(out_ch), base_dir: None };
    let report = render_sheet_files(&sheet, &render_opts, sink)?;
    let _ = writeln!(
        io::stderr(),
        "rendered {:.2} s at {} Hz ({} ch), peak {:.4}, {} change(s)",
        report.total_frames as f64 / f64::from(report.rate),
        report.rate,
        report.channels,
        report.peak,
        report.changes.len()
    );
    for c in &report.changes {
        let _ = writeln!(
            io::stderr(),
            "  change {}: {:?} at {:.2}..{:.2} s (enter after {:.2} s at {:.2} s){}: {}",
            c.index,
            c.kind,
            c.leave_begin,
            c.leave_end,
            c.enter_after,
            c.enter_from,
            if c.fallback_early { " [early fallback]" } else { "" },
            c.reason
        );
    }
    Ok(())
}

fn cmd_pass(args: &[String]) -> Result<()> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut gain = 1.0_f64;
    let mut rate: Option<u32> = None;
    let mut float_wav = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--gain" => {
                let s = next_value(args, &mut i, "--gain")?;
                gain = s.parse().map_err(|_| Error::Args(format!("invalid gain '{s}'")))?;
            }
            "--rate" => {
                let s = next_value(args, &mut i, "--rate")?;
                rate = Some(s.parse().map_err(|_| Error::Args(format!("invalid rate '{s}'")))?);
            }
            "--float" => float_wav = true,
            other if other.starts_with('-') => return Err(Error::Args(format!("unknown option '{other}'"))),
            other => paths.push(PathBuf::from(other)),
        }
        i += 1;
    }
    if paths.len() != 2 {
        return Err(Error::Args("pass needs INPUT OUTPUT".to_string()));
    }
    let src = FileSource::open(&paths[0])?;
    let out_rate = rate.unwrap_or(src.format().rate);
    let out_ch = src.format().channels;
    let fmt = if float_wav { SampleOut::F32 } else { SampleOut::I16 };
    let sink = Box::new(WavSink::create(&paths[1], out_rate, out_ch, fmt)?);
    render_pass(Box::new(src), rate, gain, sink)?;
    Ok(())
}
