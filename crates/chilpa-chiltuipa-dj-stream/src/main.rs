//! `chiltuipa-dj`: turns a list of songs into one continuous DJ stream.
//!
//! Commands:
//! - `look FILE`: prints `SongNotes` JSON (loudness, marks, ending; optional beats/voices).
//! - `plan FILES...`: writes a `MixSheet` JSON (`-o FILE` or stdout).
//! - `play SHEET`: renders a `MixSheet` JSON to a WAV file (`-o FILE`) or raw PCM on stdout.
//! - `run FILES...`: runs look, plan and play in one streaming command.
//! - `pairs FILES...`: writes the clips of a blind test, ours and a plain crossfade for each two neighbours.
//! - `pass INPUT OUTPUT`: passes one file through (bit-identical for 8/16-bit, 24-bit and 32-bit float inputs when gain is 1 and rate matches).
use chilpa_chiltuipa_beats::Model as BeatsModel;
use chilpa_chiltuipa_dj::MixSheet;
use chilpa_chiltuipa_dj_stream::{
    choose_pass_sample_out, look_file, pairs, plan_songs, prepare_sheet_files, render_pass, render_sheet_with_sources,
    resolve_song_path, sanitize_terminal_text, validate_supported, AudioSource, Error, FileSource, LookOptions,
    RawSink, RenderOptions, Result, SampleOut, StreamSink, WavSink,
};
use chilpa_chiltuipa_voices::Model as VoicesModel;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

fn usage() -> &'static str {
    "chiltuipa-dj - turn a list of songs into one continuous DJ stream

Usage:
  chiltuipa-dj look FILE [--beats] [--beats-model PATH] [--voices-model PATH]
  chiltuipa-dj plan FILES... [-o SHEET.json] [--beats] [--beats-model PATH] [--voices-model PATH] [--album]
  chiltuipa-dj play SHEET.json [-o OUT.wav | --raw f32|i16|i24] [--rate HZ] [--channels N] [--float]
  chiltuipa-dj run FILES... [-o OUT.wav | --raw f32|i16|i24] [--sheet SHEET.json] [--rate HZ] [--channels N] [--float]
                    [--beats] [--beats-model PATH] [--voices-model PATH] [--album]
  chiltuipa-dj pairs FILES... -o FOLDER [--beats] [--beats-model PATH] [--voices-model PATH]
  chiltuipa-dj pass INPUT OUTPUT [--gain FACTOR] [--rate HZ] [--float]
  chiltuipa-dj --version
  chiltuipa-dj --help
"
}

/// Prints one sanitized line to stderr so untrusted paths or sheet text cannot steer a terminal.
fn write_stderr_line(msg: &str) {
    let clean = sanitize_terminal_text(msg);
    let _ = writeln!(io::stderr(), "{clean}");
}

fn main() {
    if let Err(err) = run() {
        write_stderr_line(&format!("error: {err}"));
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = Vec::new();
    for raw in std::env::args_os().skip(1) {
        let text = raw
            .into_string()
            .map_err(|_| Error::Args("command-line arguments must be valid UTF-8".to_string()))?;
        args.push(text);
    }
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
        "pairs" => cmd_pairs(&args[1..]),
        "pass" => cmd_pass(&args[1..]),
        other => {
            let _ = write!(io::stderr(), "{}", usage());
            Err(Error::Args(format!("unknown command '{other}'")))
        }
    }
}

fn next_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| Error::Args(format!("{flag} needs a value")))
}

fn validate_rate(rate: u32) -> Result<()> {
    if !(8_000..=768_000).contains(&rate) {
        return Err(Error::BadRate(rate));
    }
    Ok(())
}

fn validate_channels(channels: usize) -> Result<()> {
    if !(1..=8).contains(&channels) {
        return Err(Error::BadChannels(channels));
    }
    Ok(())
}

fn validate_gain(gain: f64) -> Result<()> {
    if !gain.is_finite() || !(0.0..=4.0).contains(&gain) {
        return Err(Error::BadGain(gain));
    }
    Ok(())
}

/// Normalizes `.` and `..` components without touching the filesystem.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp);
                }
            }
            other => out.push(other),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Resolves a path for equality checking, following symlinks (including dangling ones)
/// and canonicalizing the longest existing parent directory when the target does not exist yet.
fn resolve_for_compare(path: &Path, depth: usize) -> PathBuf {
    if depth > 16 {
        return normalize_lexical(path);
    }
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            if let Ok(target) = fs::read_link(path) {
                let joined = if target.is_absolute() {
                    target
                } else if let Some(parent) = path.parent() {
                    parent.join(target)
                } else {
                    target
                };
                return resolve_for_compare(&joined, depth + 1);
            }
        }
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let norm = normalize_lexical(&abs);
    let mut existing = norm.as_path();
    let mut tail = Vec::new();
    while !existing.as_os_str().is_empty() {
        if let Ok(canon) = fs::canonicalize(existing) {
            let mut out = canon;
            for part in tail.into_iter().rev() {
                out.push(part);
            }
            return out;
        }
        let Some(name) = existing.file_name() else { break };
        tail.push(name.to_os_string());
        let Some(parent) = existing.parent() else { break };
        existing = parent;
    }
    norm
}

/// True if `a` and `b` refer to the same file (via OS file identity on Unix and Windows,
/// symlink chain, or resolved canonical path when either path does not exist yet).
fn same_file(a: &Path, b: &Path) -> bool {
    if let Ok(true) = same_file::is_same_file(a, b) {
        return true;
    }
    let ra = resolve_for_compare(a, 0);
    let rb = resolve_for_compare(b, 0);
    #[cfg(windows)]
    {
        ra.to_string_lossy().to_lowercase() == rb.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        ra == rb
    }
}

/// Refuses to write `output` if it points to the same file as any entry in `inputs`.
fn check_output_not_inputs(output: &Path, inputs: &[PathBuf], what: &str) -> Result<()> {
    for input in inputs {
        if same_file(output, input) {
            return Err(Error::Args(format!(
                "refusing to write {what} '{}': it is the same file as '{}'",
                output.display(),
                input.display()
            )));
        }
    }
    Ok(())
}

/// Formats `song_path` so it resolves cleanly from the folder containing `sheet_path`.
///
/// When the sheet's folder goes through a symlink or junction at a different depth, writes an
/// absolute canonical path because Windows removes `..` before following junctions.
fn path_for_sheet(song_path: &str, sheet_path: Option<&Path>) -> String {
    let sp = Path::new(song_path);
    if sp.is_absolute() {
        return song_path.to_string();
    }
    let Some(sheet_file) = sheet_path else {
        return song_path.to_string();
    };
    let Ok(cwd) = std::env::current_dir() else {
        return song_path.to_string();
    };
    let sheet_parent = sheet_file.parent().unwrap_or_else(|| Path::new(""));
    let from_raw = if sheet_parent.is_absolute() {
        sheet_parent.to_path_buf()
    } else if sheet_parent.as_os_str().is_empty() {
        cwd.clone()
    } else {
        cwd.join(sheet_parent)
    };
    let from_norm = normalize_lexical(&from_raw);
    let from_dir = resolve_for_compare(&from_raw, 0);
    let target = resolve_for_compare(&cwd.join(sp), 0);
    let same_dir = same_normalized_dir(&from_norm, &from_dir);
    if same_dir {
        if let Some(rel) = relative_path(&from_dir, &target) {
            if let Some(text) = rel.to_str() {
                return text.to_string();
            }
        }
    }
    target.to_str().unwrap_or(song_path).to_string()
}

fn same_normalized_dir(norm: &Path, resolved: &Path) -> bool {
    #[cfg(windows)]
    {
        let a = norm.to_string_lossy();
        let b = resolved.to_string_lossy();
        a.strip_prefix(r"\\?\").unwrap_or(&a).eq_ignore_ascii_case(b.strip_prefix(r"\\?\").unwrap_or(&b))
    }
    #[cfg(not(windows))]
    {
        norm == resolved
    }
}

fn relative_path(from_dir: &Path, target: &Path) -> Option<PathBuf> {
    let from_comps: Vec<Component<'_>> = from_dir.components().collect();
    let target_comps: Vec<Component<'_>> = target.components().collect();
    let mut common = 0usize;
    while common < from_comps.len() && common < target_comps.len() && from_comps[common] == target_comps[common] {
        common += 1;
    }
    if common == 0 {
        return None;
    }
    let mut rel = PathBuf::new();
    for _ in &from_comps[common..] {
        rel.push(Component::ParentDir);
    }
    for comp in &target_comps[common..] {
        rel.push(comp);
    }
    if rel.as_os_str().is_empty() {
        Some(PathBuf::from("."))
    } else {
        Some(rel)
    }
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
    validate_rate(rate)?;
    validate_channels(channels)?;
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
        "i24" => Ok(SampleOut::I24),
        "i16" => Ok(SampleOut::I16),
        other => Err(Error::Args(format!("--raw expects 'f32', 'i24' or 'i16', got '{other}'"))),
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
    let mut input_paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    if let Some(ref p) = beats_model_path {
        input_paths.push(p.clone());
    }
    if let Some(ref p) = voices_model_path {
        input_paths.push(p.clone());
    }
    if let Some(ref out_path) = out {
        check_output_not_inputs(out_path, &input_paths, "sheet")?;
    }
    let bm = load_beats_model(beats_model_path.as_deref())?;
    let vm = load_voices_model(voices_model_path.as_deref())?;
    let opts = LookOptions { beats, beats_model: bm.as_ref(), voices_model: vm.as_ref() };
    let mut analyzed = Vec::with_capacity(files.len());
    for f in &files {
        let notes = look_file(Path::new(f), &opts)?;
        let sheet_file = path_for_sheet(f, out.as_deref());
        analyzed.push((sheet_file, notes));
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
    if let Some(r) = rate {
        validate_rate(r)?;
    }
    if let Some(ch) = channels {
        validate_channels(ch)?;
    }
    let path = sheet_path.ok_or_else(|| Error::Args("play needs a sheet file".to_string()))?;
    let text = fs::read_to_string(&path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
    let sheet = MixSheet::from_json(&text).map_err(|e| Error::BadSheet(e.to_string()))?;
    let base_dir = path.parent().map(Path::to_path_buf);
    if let Some(ref out_path) = out {
        let mut protected = Vec::with_capacity(sheet.songs.len() + 1);
        protected.push(path.clone());
        for song in &sheet.songs {
            protected.push(resolve_song_path(&song.file, base_dir.as_deref()));
        }
        check_output_not_inputs(out_path, &protected, "output")?;
    }
    let opts = RenderOptions { rate, channels, base_dir: base_dir.clone() };
    let (prepared, out_rate, out_ch) = prepare_sheet_files(&sheet, &opts)?;
    let sink = make_sink(out.as_deref(), raw, out_rate, out_ch, float_wav)?;
    let render_opts = RenderOptions { rate: Some(out_rate), channels: Some(out_ch), base_dir };
    let mut opener = |song_idx: usize, file: &str| -> Result<Box<dyn AudioSource>> {
        let _ = song_idx;
        let song_path = resolve_song_path(file, render_opts.base_dir.as_deref());
        Ok(Box::new(FileSource::open(&song_path)?))
    };
    let report = render_sheet_with_sources(&prepared, &render_opts, sink, &mut opener)?;
    write_stderr_line(&format!(
        "rendered {:.2} s at {} Hz ({} ch), peak {:.4}, {} change(s)",
        report.total_frames as f64 / f64::from(report.rate),
        report.rate,
        report.channels,
        report.peak,
        report.changes.len()
    ));
    for c in &report.changes {
        if c.fallback_early {
            write_stderr_line(&format!("warning: change {} fell back early because the source ended or failed", c.index));
        }
    }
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
    if let Some(r) = rate {
        validate_rate(r)?;
    }
    if let Some(ch) = channels {
        validate_channels(ch)?;
    }
    let mut input_paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    if let Some(ref p) = beats_model_path {
        input_paths.push(p.clone());
    }
    if let Some(ref p) = voices_model_path {
        input_paths.push(p.clone());
    }
    if let Some(ref sp) = sheet_out {
        check_output_not_inputs(sp, &input_paths, "sheet")?;
    }
    if let Some(ref out_path) = out {
        check_output_not_inputs(out_path, &input_paths, "output")?;
        if let Some(ref sp) = sheet_out {
            check_output_not_inputs(out_path, std::slice::from_ref(sp), "output")?;
        }
    }
    let bm = load_beats_model(beats_model_path.as_deref())?;
    let vm = load_voices_model(voices_model_path.as_deref())?;
    let look_opts = LookOptions { beats, beats_model: bm.as_ref(), voices_model: vm.as_ref() };

    let mut analyzed = Vec::with_capacity(files.len());
    for f in &files {
        let notes = look_file(Path::new(f), &look_opts)?;
        let sheet_file = path_for_sheet(f, sheet_out.as_deref());
        analyzed.push((sheet_file, notes));
    }
    let sheet = plan_songs(&analyzed, album)?;
    validate_supported(&sheet)?;
    let base_dir = sheet_out.as_deref().and_then(Path::parent).map(Path::to_path_buf);
    let prep_opts = RenderOptions { rate, channels, base_dir: base_dir.clone() };
    let (prepared, out_rate, out_ch) = prepare_sheet_files(&sheet, &prep_opts)?;
    if let Some(ref sp) = sheet_out {
        let json = sheet.to_json().map_err(|e| Error::Format(e.to_string()))?;
        fs::write(sp, format!("{json}\n")).map_err(|e| Error::Io(format!("{}: {e}", sp.display())))?;
    }
    let sink = make_sink(out.as_deref(), raw, out_rate, out_ch, float_wav)?;
    let render_opts = RenderOptions { rate: Some(out_rate), channels: Some(out_ch), base_dir };
    let mut opener = |song_idx: usize, file: &str| -> Result<Box<dyn AudioSource>> {
        let _ = song_idx;
        let song_path = resolve_song_path(file, render_opts.base_dir.as_deref());
        Ok(Box::new(FileSource::open(&song_path)?))
    };
    let report = render_sheet_with_sources(&prepared, &render_opts, sink, &mut opener)?;
    write_stderr_line(&format!(
        "rendered {:.2} s at {} Hz ({} ch), peak {:.4}, {} change(s)",
        report.total_frames as f64 / f64::from(report.rate),
        report.rate,
        report.channels,
        report.peak,
        report.changes.len()
    ));
    for c in &report.changes {
        write_stderr_line(&format!(
            "  change {}: {:?} at {:.2}..{:.2} s (enter after {:.2} s at {:.2} s){}: {}",
            c.index,
            c.kind,
            c.leave_begin,
            c.leave_end,
            c.enter_after,
            c.enter_from,
            if c.fallback_early { " [early fallback]" } else { "" },
            c.reason
        ));
    }
    Ok(())
}

fn cmd_pairs(args: &[String]) -> Result<()> {
    let mut files: Vec<String> = Vec::new();
    let mut folder: Option<PathBuf> = None;
    let mut beats = false;
    let mut beats_model_path: Option<PathBuf> = None;
    let mut voices_model_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => folder = Some(PathBuf::from(next_value(args, &mut i, "-o")?)),
            "--beats" => beats = true,
            "--beats-model" => beats_model_path = Some(PathBuf::from(next_value(args, &mut i, "--beats-model")?)),
            "--voices-model" => voices_model_path = Some(PathBuf::from(next_value(args, &mut i, "--voices-model")?)),
            other if other.starts_with('-') => return Err(Error::Args(format!("unknown option '{other}'"))),
            other => files.push(other.to_string()),
        }
        i += 1;
    }
    let folder = folder.ok_or_else(|| Error::Args("pairs needs -o FOLDER".to_string()))?;
    let bm = load_beats_model(beats_model_path.as_deref())?;
    let vm = load_voices_model(voices_model_path.as_deref())?;
    let pairs = pairs::make(&files, &folder, &LookOptions { beats, beats_model: bm.as_ref(), voices_model: vm.as_ref() })?;
    for (name, why) in &pairs.left_out {
        write_stderr_line(&format!("pair {name} is left out: {why}"));
    }
    if pairs.made.is_empty() {
        return Err(Error::Args("no pair could be made".to_string()));
    }
    write_stderr_line(&format!("{} pair(s) in {}; pairs.txt there says what each one is", pairs.made.len(), folder.display()));
    Ok(())
}

fn choose_pass_format(src: &FileSource, float_wav: bool) -> SampleOut {
    let (fmt, warn) = choose_pass_sample_out(src.bits_per_sample(), src.is_float(), src.is_lossless(), float_wav);
    if let Some(msg) = warn {
        write_stderr_line(msg);
    }
    fmt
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
    validate_gain(gain)?;
    if let Some(r) = rate {
        validate_rate(r)?;
    }
    check_output_not_inputs(&paths[1], std::slice::from_ref(&paths[0]), "output")?;
    let src = FileSource::open(&paths[0])?;
    let out_rate = rate.unwrap_or(src.format().rate);
    let out_ch = src.format().channels;
    validate_rate(out_rate)?;
    validate_channels(out_ch)?;
    let fmt = choose_pass_format(&src, float_wav);
    let sink = Box::new(WavSink::create(&paths[1], out_rate, out_ch, fmt)?);
    render_pass(Box::new(src), rate, gain, sink)?;
    Ok(())
}
