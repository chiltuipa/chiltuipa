//! Non-interactive shell commands: control a running background player, inspect status,
//! start headless playback, create smart playlists, and override `--language` for one run.

use chilpa_chiltuipa_open::plain;
use chilpa_chiltuipa_remote::convert::volume_to_wire;
use chilpa_chiltuipa_remote::state::{Mode, Model, Repeat};
#[cfg(unix)]
use chilpa_chiltuipa_remote::ClientKind;
use chilpa_chiltuipa_remote::{At, Cmd};
use std::ffi::OsString;
use std::io::{self, Write};
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

const WAIT: Duration = Duration::from_secs(5);
#[cfg(unix)]
const SETTLE: Duration = Duration::from_secs(12);

/// Extracts `--language CODE` (before `--`) and applies it immediately for this run only.
/// Returns the remaining arguments, or `(sentence, exit_code)` when `--language` is malformed or unknown.
pub fn extract_language() -> Result<Vec<OsString>, (String, i32)> {
    let mut kept = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--" {
            kept.push(arg);
            kept.extend(args);
            break;
        }
        if arg == "--language" {
            let Some(next) = args.next() else {
                return Err((crate::lang::t("--language needs a value"), 2));
            };
            let raw = next.to_str().ok_or_else(|| (crate::lang::t("--language takes a text code"), 2))?;
            let code = crate::services::parse_language_code(raw).map_err(|why| (why, 2))?;
            crate::services::set_language_override(code);
            continue;
        }
        if let Some(raw) = arg.to_str().and_then(|s| s.strip_prefix("--language=")) {
            let code = crate::services::parse_language_code(raw).map_err(|why| (why, 2))?;
            crate::services::set_language_override(code);
            continue;
        }
        kept.push(arg);
    }
    Ok(kept)
}

/// Runs a shell subcommand (`headless`, `--headless`, `toggle`, `next`, `previous`, `seek`, `volume`,
/// `queue`, `swarm`, `status`, `playlist`) if `args` names one; returns if normal startup should proceed.
pub fn try_run(args: &[OsString]) {
    let first = args.first().and_then(|a| a.to_str());
    if first == Some("player") || first == Some("--") {
        return;
    }
    let before_sep: Vec<&OsString> = args.iter().take_while(|a| *a != "--").collect();
    if let Some(word) = first {
        let code = match word {
            "headless" => run_headless(&args[1..]),
            "toggle" => run_simple(&args[1..], "toggle", Cmd::Toggle),
            "next" => run_with_current(&args[1..], "next", |from| Cmd::Next { from }),
            "previous" => run_with_current(&args[1..], "previous", |from| Cmd::Previous { from }),
            "seek" => run_seek(&args[1..]),
            "volume" => run_volume(&args[1..]),
            "queue" => run_queue(&args[1..]),
            "swarm" => run_swarm(&args[1..]),
            "status" => run_status(&args[1..]),
            "playlist" => run_playlist(&args[1..]),
            _ => {
                if before_sep.iter().any(|a| *a == "--headless") {
                    let rest = without_headless(args);
                    run_headless(&rest)
                } else {
                    return;
                }
            }
        };
        std::process::exit(code);
    }
    if before_sep.iter().any(|a| *a == "--headless") {
        let rest = without_headless(args);
        std::process::exit(run_headless(&rest));
    }
}

/// Strips control and invisible characters from text printed by shell commands.
pub fn clean_line(text: &str) -> String {
    plain(text, 1024)
}

fn fail(why: &str, code: i32) -> i32 {
    eprintln!("{}", clean_line(why));
    code
}

fn write_line(line: &str) -> bool {
    let mut out = io::stdout().lock();
    writeln!(out, "{line}").is_ok() && out.flush().is_ok()
}

#[cfg(unix)]
fn leave_err(app: crate::app::App, why: &str, started: bool, code: i32) -> ! {
    rollback_started_player(started);
    eprintln!("{}", clean_line(why));
    crate::overlay::leave_window(app.into_api(), code)
}

#[cfg(unix)]
fn connect_cli() -> Result<crate::player::RemotePlayer, (String, i32)> {
    use crate::player::client::Why;
    use crate::player::start::{nothing_playing, paths};
    let paths = paths().map_err(|why| (why, 1))?;
    let (build, _) = crate::player::identity();
    crate::player::RemotePlayer::connect_as(
        &paths,
        &build,
        Duration::from_secs(3),
        ClientKind::Cli,
        || Ok(()),
        crate::player::library_version(),
    )
    .map_err(|why| match why {
        Why::NoPlayer => (nothing_playing(), 1),
        other => (other.text(), 1),
    })
}

#[cfg(not(unix))]
fn connect_cli() -> Result<crate::player::RemotePlayer, (String, i32)> {
    Err((crate::player::unavailable(), 1))
}

#[cfg(unix)]
fn connect_or_start_player() -> Result<(crate::player::RemotePlayer, bool), String> {
    use crate::player::start::{own_exe, paths, player_runs, sentence, start, Limits, Outcome};
    let paths = paths()?;
    let (build, _) = crate::player::identity();
    if player_runs(&paths) {
        let player = crate::player::RemotePlayer::connect_as(
            &paths,
            &build,
            Duration::from_secs(5),
            ClientKind::Cli,
            crate::overlay::enter_window_once,
            crate::player::library_version(),
        )
        .map_err(|why| why.text())?;
        return Ok((player, false));
    }
    let exe = own_exe()?;
    let limits = Limits {
        before_threads: crate::overlay::enter_window_once,
        library: crate::player::library_version(),
        ..Limits::DEFAULT
    };
    match start(&paths, &exe, &[], &build, limits) {
        Outcome::Player(player) => Ok((player, true)),
        other => Err(sentence(other)),
    }
}

#[cfg(unix)]
fn rollback_started_player(started: bool) {
    if !started {
        return;
    }
    if let Ok(paths) = crate::player::start::paths() {
        let (build, _) = crate::player::identity();
        let _ = crate::player::start::stop(&paths, &build, Duration::from_secs(5));
    }
}

#[cfg(unix)]
fn headless_app(player: crate::player::RemotePlayer) -> crate::app::App {
    let api = crate::services::new_facade();
    let terminal = crate::term::Terminal {
        name: String::new(),
        tmux: false,
        colors: None,
        text: None,
        dark: true,
        art: crate::art::Kind::Off,
    };
    crate::app::App::with_playback(api, terminal, false, crate::app::Playback::remote(player))
}

#[cfg(unix)]
fn pump_while(app: &mut crate::app::App, timeout: Duration, mut cond: impl FnMut(&crate::app::App) -> bool) {
    let until = Instant::now() + timeout;
    while cond(app) && Instant::now() < until {
        app.tick();
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(unix)]
struct PlaybackBaseline {
    seq: u64,
    mode: Mode,
    current: Option<u64>,
    queue_len: usize,
    failed: usize,
    notice: String,
    trouble: String,
    station_said: String,
}

#[cfg(unix)]
impl PlaybackBaseline {
    fn capture(app: &crate::app::App) -> Self {
        let model = app.remote_model();
        PlaybackBaseline {
            seq: model.as_ref().map_or(0, |m| m.seq),
            mode: model.as_ref().map_or(Mode::Stopped, |m| m.transport.mode),
            current: model.as_ref().and_then(|m| m.current.map(|id| id.0)),
            queue_len: model.as_ref().map_or(0, |m| m.queue.len()),
            failed: app.remote_failed(),
            notice: app.notice.clone(),
            trouble: model.as_ref().map_or_else(String::new, |m| m.sound.trouble.clone()),
            station_said: model.as_ref().map_or_else(String::new, |m| m.sound.station_said.to_string()),
        }
    }
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartVerdict {
    Started,
    Wait,
    Fail,
}

#[cfg(unix)]
struct StartState<'a> {
    model: Option<&'a Model>,
    failed: usize,
    waiting: usize,
    play_running: bool,
    swarm_fresh: bool,
    mix_busy: bool,
    opening_busy: bool,
    require_theme: bool,
}

#[cfg(unix)]
fn playback_started(model: &Model, baseline: &PlaybackBaseline) -> bool {
    let progressed = model.current.map(|id| id.0) != baseline.current || (baseline.mode != Mode::Playing && model.seq != baseline.seq);
    model.transport.mode == Mode::Playing && progressed
}

#[cfg(unix)]
fn start_verdict(state: StartState<'_>, baseline: &PlaybackBaseline) -> StartVerdict {
    if state.failed > baseline.failed {
        return StartVerdict::Fail;
    }
    if state.require_theme && !state.play_running {
        return StartVerdict::Fail;
    }
    let Some(model) = state.model else {
        return if state.waiting > 0 { StartVerdict::Wait } else { StartVerdict::Fail };
    };
    let must_wait = state.waiting > 0 || state.opening_busy || (state.require_theme && state.swarm_fresh);
    if playback_started(model, baseline) {
        return if must_wait { StartVerdict::Wait } else { StartVerdict::Started };
    }
    if !model.sound.trouble.is_empty() && model.sound.trouble != baseline.trouble {
        return StartVerdict::Fail;
    }
    let current_changed = model.current.map(|id| id.0) != baseline.current;
    let queue_changed = model.queue.len() != baseline.queue_len;
    let theme_loading = state.require_theme && (state.mix_busy || state.play_running);
    if must_wait || current_changed || queue_changed || theme_loading {
        StartVerdict::Wait
    } else {
        StartVerdict::Fail
    }
}

#[cfg(unix)]
fn start_error(app: &crate::app::App, baseline: &PlaybackBaseline, use_station_said: bool) -> String {
    if let Some(model) = app.remote_model() {
        if !model.sound.trouble.is_empty() && model.sound.trouble != baseline.trouble {
            return model.sound.trouble.clone();
        }
        if use_station_said && !model.sound.station_said.is_empty() && *model.sound.station_said != *baseline.station_said.as_str() {
            return model.sound.station_said.to_string();
        }
    }
    if !app.notice.is_empty() && app.notice != baseline.notice {
        return app.notice.clone();
    }
    crate::lang::t("Nothing was started")
}

#[cfg(unix)]
fn confirm_started(app: &mut crate::app::App, baseline: &PlaybackBaseline, require_theme: bool) -> Result<(), String> {
    let until = Instant::now() + SETTLE;
    loop {
        app.tick();
        let model = app.remote_model();
        let verdict = start_verdict(
            StartState {
                model: model.as_deref(),
                failed: app.remote_failed(),
                waiting: app.remote_waiting(),
                play_running: app.play_running(),
                swarm_fresh: app.swarm_fresh(),
                mix_busy: app.mix_busy(),
                opening_busy: app.opening_busy(),
                require_theme,
            },
            baseline,
        );
        match verdict {
            StartVerdict::Started => return Ok(()),
            StartVerdict::Fail => return Err(start_error(app, baseline, false)),
            StartVerdict::Wait => {
                if Instant::now() >= until {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
    if app.opening_busy() || (require_theme && (app.swarm_fresh() || app.mix_busy())) {
        return Err(crate::lang::t("Nothing was started"));
    }
    Err(start_error(app, baseline, false))
}

#[cfg(unix)]
fn confirm_radio_started(app: &mut crate::app::App, baseline: &PlaybackBaseline, url: &str) -> Result<(), String> {
    let until = Instant::now() + SETTLE;
    let mut seen_station = false;
    while Instant::now() < until {
        app.tick();
        if app.remote_failed() > baseline.failed {
            return Err(start_error(app, baseline, true));
        }
        if let Some(model) = app.remote_model() {
            if !model.sound.trouble.is_empty() && model.sound.trouble != baseline.trouble {
                return Err(model.sound.trouble.clone());
            }
            let on_url = *model.sound.station == *url;
            if on_url {
                seen_station = true;
                let playing_new = model.transport.mode == Mode::Playing
                    && (baseline.mode != Mode::Playing || model.current.map(|id| id.0) != baseline.current);
                if playing_new {
                    return Ok(());
                }
            } else if seen_station {
                return Err(start_error(app, baseline, true));
            } else if app.remote_waiting() == 0
                && !model.sound.station_said.is_empty()
                && *model.sound.station_said != *baseline.station_said.as_str()
            {
                return Err(model.sound.station_said.to_string());
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(start_error(app, baseline, false))
}

#[cfg(unix)]
fn finish_app(mut app: crate::app::App, what: Option<&str>, line_out: &str) -> ! {
    pump_while(&mut app, Duration::from_secs(3), |a| a.remote_waiting() > 0);
    if line_out.is_empty() {
        let output = app.chosen_output_label();
        let line = describe_playing(&app, what, &output);
        let _ = write_line(&clean_line(&line));
    } else {
        let _ = write_line(&clean_line(line_out));
    }
    crate::overlay::leave_window(app.into_api(), 0)
}

#[cfg(unix)]
fn describe_playing(app: &crate::app::App, fallback: Option<&str>, output: &str) -> String {
    let Some(model) = app.remote_model() else {
        return fallback.map(|s| plain(s, 80)).unwrap_or_else(|| crate::lang::t("Playing"));
    };
    let what = match &model.now_playing {
        Some(now) if !now.title.is_empty() && !now.artist.is_empty() => format!("{} — {}", plain(&now.artist, 60), plain(&now.title, 60)),
        Some(now) if !now.title.is_empty() => plain(&now.title, 80),
        _ if !model.sound.station_name.is_empty() => plain(&model.sound.station_name, 80),
        _ => fallback.map(|s| plain(s, 80)).unwrap_or_else(|| crate::lang::t("Playing")),
    };
    if output.is_empty() {
        what
    } else {
        format!("{what} ({})", plain(output, 60))
    }
}

fn run_simple(args: &[OsString], name: &str, cmd: Cmd) -> i32 {
    if !args.is_empty() {
        return fail(&crate::lang::t_args("{} takes no arguments.", &[name]), 2);
    }
    let player = match connect_cli() {
        Ok(p) => p,
        Err((why, code)) => return fail(&why, code),
    };
    match player.send_and_wait(vec![cmd], WAIT) {
        Ok(()) => 0,
        Err(why) => fail(&why, 1),
    }
}

fn run_with_current(args: &[OsString], name: &str, build: impl FnOnce(u64) -> Cmd) -> i32 {
    if !args.is_empty() {
        return fail(&crate::lang::t_args("{} takes no arguments.", &[name]), 2);
    }
    let player = match connect_cli() {
        Ok(p) => p,
        Err((why, code)) => return fail(&why, code),
    };
    let Some(item) = player.model().current.map(|id| id.0) else {
        return fail(&crate::lang::t("Nothing is playing"), 1);
    };
    match player.send_and_wait(vec![build(item)], WAIT) {
        Ok(()) => 0,
        Err(why) => fail(&why, 1),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekSpec {
    RelativeMs(i64),
    AbsoluteMs(u64),
}

fn bad_seek() -> String {
    crate::lang::t("Seek takes seconds or minutes:seconds, for example 1:30 or +30.")
}

fn seek_too_large() -> String {
    crate::lang::t("That seek position is too large.")
}

pub fn parse_seek(raw: &str) -> Result<SeekSpec, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(bad_seek());
    }
    let (sign, rest) = if let Some(r) = trimmed.strip_prefix('+') {
        (Some(1i64), r)
    } else if let Some(r) = trimmed.strip_prefix('-') {
        (Some(-1i64), r)
    } else {
        (None, trimmed)
    };
    let rest = rest.strip_suffix('s').unwrap_or(rest);
    if rest.is_empty() {
        return Err(bad_seek());
    }
    let ms = if rest.contains(':') {
        let parts: Vec<&str> = rest.split(':').collect();
        if parts.len() > 3 || parts.iter().any(|p| p.is_empty()) {
            return Err(bad_seek());
        }
        let mut secs: u64 = 0;
        for (idx, part) in parts.iter().enumerate() {
            let n: u64 = part.parse().map_err(|_| bad_seek())?;
            if idx > 0 && n >= 60 {
                return Err(bad_seek());
            }
            secs = secs.checked_mul(60).and_then(|v| v.checked_add(n)).ok_or_else(seek_too_large)?;
        }
        secs.checked_mul(1000).ok_or_else(seek_too_large)?
    } else {
        let secs: f64 = rest.parse().map_err(|_| bad_seek())?;
        if !secs.is_finite() || secs < 0.0 || secs > 86_400_000.0 {
            return Err(bad_seek());
        }
        (secs * 1000.0).round() as u64
    };
    Ok(match sign {
        Some(s) => SeekSpec::RelativeMs((ms as i64).saturating_mul(s)),
        None => SeekSpec::AbsoluteMs(ms),
    })
}

fn run_seek(args: &[OsString]) -> i32 {
    if args.len() != 1 {
        return fail(&crate::lang::t("seek takes one time offset or position, for example seek +30 or seek 1:30."), 2);
    }
    let Some(raw) = args[0].to_str() else {
        return fail(&crate::lang::t("seek takes a text time, for example +30."), 2);
    };
    let spec = match parse_seek(raw) {
        Ok(s) => s,
        Err(why) => return fail(&why, 2),
    };
    let player = match connect_cli() {
        Ok(p) => p,
        Err((why, code)) => return fail(&why, code),
    };
    let Some(item) = player.model().current.map(|id| id.0) else {
        return fail(&crate::lang::t("Nothing is playing"), 1);
    };
    let cmd = match spec {
        SeekSpec::RelativeMs(by_ms) => Cmd::SeekBy { item, by_ms },
        SeekSpec::AbsoluteMs(to_ms) => Cmd::Seek { item, to_ms },
    };
    match player.send_and_wait(vec![cmd], WAIT) {
        Ok(()) => 0,
        Err(why) => fail(&why, 1),
    }
}

fn bad_volume() -> String {
    crate::lang::t("Volume takes a number from 0 to 100, or +N or -N.")
}

pub fn parse_volume(raw: &str, current: u8) -> Result<u8, String> {
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_suffix('%').unwrap_or(trimmed);
    if trimmed.starts_with('+') || trimmed.starts_with('-') {
        let delta: i32 = trimmed.parse().map_err(|_| bad_volume())?;
        return Ok(i32::from(current).saturating_add(delta).clamp(0, 100) as u8);
    }
    let value: i32 = trimmed.parse().map_err(|_| bad_volume())?;
    if !(0..=100).contains(&value) {
        return Err(crate::lang::t("Volume must be between 0 and 100."));
    }
    Ok(value as u8)
}

fn run_volume(args: &[OsString]) -> i32 {
    if args.len() != 1 {
        return fail(&crate::lang::t("volume takes a number from 0 to 100, or +N or -N."), 2);
    }
    let Some(raw) = args[0].to_str() else {
        return fail(&crate::lang::t("volume takes a number from 0 to 100."), 2);
    };
    if let Err(why) = parse_volume(raw, 50) {
        return fail(&why, 2);
    }
    let player = match connect_cli() {
        Ok(p) => p,
        Err((why, code)) => return fail(&why, code),
    };
    let model = player.model();
    if !model.sound.locked.is_empty() {
        return fail(&model.sound.locked, 1);
    }
    let target = match parse_volume(raw, model.volume) {
        Ok(v) => v,
        Err(why) => return fail(&why, 2),
    };
    match player.send_and_wait(vec![Cmd::SetVolume { volume: volume_to_wire(target) }], WAIT) {
        Ok(()) => 0,
        Err(why) => fail(&why, 1),
    }
}

fn run_queue(args: &[OsString]) -> i32 {
    if args.first().and_then(|a| a.to_str()) != Some("add") {
        return fail(&crate::lang::t("Use chiltuipa queue add FILE..."), 2);
    }
    let files: Vec<String> = args[1..].iter().filter_map(|a| a.to_str().map(String::from)).collect();
    if files.len() != args.len() - 1 || files.is_empty() {
        return fail(&crate::lang::t("queue add needs one or more audio files or folders."), 2);
    }
    let checked = match chilpa_chiltuipa_open::check_paths(&files) {
        Ok(paths) => paths,
        Err(why) => return fail(&why.to_string(), 2),
    };
    let media = match chilpa_api::open_media::read("launch", &chilpa_chiltuipa_open::launch_text(&checked)) {
        Ok(m) => m,
        Err(why) => return fail(&why.to_string(), 1),
    };
    let refs: Vec<String> = media.tracks.iter().map(|t| format!("path:{}", t.path)).collect();
    if refs.is_empty() {
        return fail(&crate::lang::t("No playable audio files were found."), 1);
    }
    let Some((cmds, _)) = crate::player::client::plan_add(&refs, At::Later) else {
        return fail(&crate::lang::t("Nothing could be queued."), 1);
    };
    let player = match connect_cli() {
        Ok(p) => p,
        Err((why, code)) => return fail(&why, code),
    };
    match player.send_and_wait(cmds, WAIT) {
        Ok(()) => 0,
        Err(why) => fail(&why, 1),
    }
}

#[cfg(unix)]
fn run_swarm(args: &[OsString]) -> i32 {
    let words: Vec<&str> = args.iter().filter_map(|a| a.to_str()).collect();
    if words.len() != args.len() {
        return fail(&crate::lang::t("swarm words must be text."), 2);
    }
    let typed = words.join(" ");
    let player = match connect_cli() {
        Ok(p) => p,
        Err((why, code)) => return fail(&why, code),
    };
    let model = player.model();
    if let Err(why) = crate::overlay::enter_window_once() {
        return fail(&why, 1);
    }
    let mut app = headless_app(player);
    let baseline = PlaybackBaseline::capture(&app);
    if typed.trim().is_empty() {
        let Some(now) = model.now_playing.clone() else {
            leave_err(app, &crate::lang::t("Nothing is playing"), false, 1);
        };
        let found = app
            .api
            .reader()
            .and_then(|r| {
                let needle = if now.artist.is_empty() { now.title.clone() } else { format!("{} {}", now.title, now.artist) };
                r.find(&needle, 10)
                    .tracks
                    .into_iter()
                    .find(|t| t.title == now.title && (now.artist.is_empty() || t.artist == now.artist))
            });
        let Some(track) = found else {
            let msg = app.api.t("Only a song of the library can start a Song Swarm");
            leave_err(app, &msg, false, 1);
        };
        app.swarm_seed(track.id, &track.title, &track.artist);
    } else if let Err(why) = app.swarm_words(&typed) {
        leave_err(app, &why, false, 1);
    }
    pump_while(&mut app, SETTLE, |a| a.swarm_fresh() || a.mix_busy() || a.remote_waiting() > 0);
    if let Err(why) = confirm_started(&mut app, &baseline, true) {
        leave_err(app, &why, false, 1);
    }
    let _ = app.leave_with_music();
    finish_app(app, None, "")
}

#[cfg(not(unix))]
fn run_swarm(_args: &[OsString]) -> i32 {
    fail(&crate::player::unavailable(), 1)
}

fn clock_short(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn status_json(model: &Model, position_ms: u64) -> String {
    let state = match model.transport.mode {
        Mode::Playing => "playing",
        Mode::Paused => "paused",
        Mode::Stopped => "stopped",
    };
    let now = model.now_playing.as_ref();
    let repeat = match model.repeat {
        Repeat::Off => "off",
        Repeat::All => "all",
        Repeat::One => "one",
    };
    serde_json::json!({
        "state": state,
        "title": now.map(|n| plain(&n.title, 200)).unwrap_or_default(),
        "artist": now.map(|n| plain(&n.artist, 200)).unwrap_or_default(),
        "album": now.map(|n| plain(&n.album, 200)).unwrap_or_default(),
        "station": plain(&model.sound.station_name, 200),
        "live": model.sound.live,
        "position_ms": position_ms,
        "duration_ms": now.map_or(0, |n| n.duration_ms),
        "volume": model.volume,
        "muted": model.sound.muted,
        "output": plain(&model.sound.output, 200),
        "output_id": model.sound.output_id,
        "queue_len": model.queue.len(),
        "shuffle": model.shuffle,
        "repeat": repeat,
    })
    .to_string()
}

pub fn format_status_line(fmt: &str, model: &Model, position_ms: u64) -> String {
    let state = match model.transport.mode {
        Mode::Playing => crate::lang::t("Playing"),
        Mode::Paused => crate::lang::t("Paused"),
        Mode::Stopped => crate::lang::t("Stopped"),
    };
    let now = model.now_playing.as_ref();
    let title = now.map(|n| plain(&n.title, 200)).unwrap_or_default();
    let artist = now.map(|n| plain(&n.artist, 200)).unwrap_or_default();
    let album = now.map(|n| plain(&n.album, 200)).unwrap_or_default();
    let station = plain(&model.sound.station_name, 200);
    let position = clock_short(position_ms);
    let duration = clock_short(now.map_or(0, |n| n.duration_ms));
    let volume = if model.sound.muted { crate::lang::t("Muted") } else { format!("{}%", model.volume) };
    let output = plain(&model.sound.output, 200);
    let queue = model.queue.len().to_string();
    let mut out = String::with_capacity(fmt.len() + 32);
    let mut rest = fmt;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('}') {
            let val = match &after[..end] {
                "state" => Some(state.as_str()),
                "title" => Some(title.as_str()),
                "artist" => Some(artist.as_str()),
                "album" => Some(album.as_str()),
                "station" => Some(station.as_str()),
                "position" => Some(position.as_str()),
                "duration" => Some(duration.as_str()),
                "volume" => Some(volume.as_str()),
                "output" => Some(output.as_str()),
                "queue" => Some(queue.as_str()),
                _ => None,
            };
            if let Some(val) = val {
                out.push_str(val);
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push('{');
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(unix)]
fn run_status(args: &[OsString]) -> i32 {
    let mut json = false;
    let mut watch = false;
    let mut format: Option<String> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.to_str() {
            Some("--json") => json = true,
            Some("--watch") => watch = true,
            Some("--format") => {
                let Some(val) = it.next().and_then(|v| v.to_str()) else {
                    return fail(&crate::lang::t("--format needs a value."), 2);
                };
                format = Some(val.to_string());
            }
            Some(s) if s.starts_with("--format=") => {
                format = Some(s["--format=".len()..].to_string());
            }
            Some(other) => return fail(&crate::lang::t_args("Unknown status option {}.", &[&plain(other, 40)]), 2),
            None => return fail(&crate::lang::t("Status options must be text."), 2),
        }
    }
    if json && format.is_some() {
        return fail(&crate::lang::t("--json and --format do not go together."), 2);
    }
    let player = match connect_cli() {
        Ok(p) => p,
        Err((why, code)) => return fail(&why, code),
    };
    let render = |model: &Model, pos: u64| {
        if json {
            status_json(model, pos)
        } else if let Some(fmt) = &format {
            format_status_line(fmt, model, pos)
        } else {
            crate::player::start::format_status(model, pos)
        }
    };
    let mut rev = player.rev();
    let mut last = render(&player.model(), player.position());
    if !write_line(&last) || !watch {
        return 0;
    }
    while matches!(player.state(), crate::player::client::State::Connected) {
        rev = player.wait_change(rev, None);
        if !matches!(player.state(), crate::player::client::State::Connected) {
            break;
        }
        let next = render(&player.model(), player.position());
        if next != last {
            if !write_line(&next) {
                return 0;
            }
            last = next;
        }
    }
    0
}

#[cfg(not(unix))]
fn run_status(_args: &[OsString]) -> i32 {
    fail(&crate::player::unavailable(), 1)
}

fn run_playlist(args: &[OsString]) -> i32 {
    if args.first().and_then(|a| a.to_str()) != Some("new") {
        return fail(&crate::lang::t("Use chiltuipa playlist new NAME --rules '...'."), 2);
    }
    let mut name: Option<String> = None;
    let mut rules: Option<String> = None;
    let mut play = false;
    let mut output: Option<String> = None;
    let mut it = args[1..].iter();
    while let Some(arg) = it.next() {
        match arg.to_str() {
            Some("--rules") => {
                let Some(val) = it.next().and_then(|v| v.to_str()) else {
                    return fail(&crate::lang::t("--rules needs rules."), 2);
                };
                rules = Some(val.to_string());
            }
            Some(s) if s.starts_with("--rules=") => rules = Some(s["--rules=".len()..].to_string()),
            Some("--play") => play = true,
            Some("--output") => {
                let Some(val) = it.next().and_then(|v| v.to_str()) else {
                    return fail(&crate::lang::t("--output needs a name."), 2);
                };
                output = Some(val.to_string());
            }
            Some(s) if s.starts_with("--output=") => output = Some(s["--output=".len()..].to_string()),
            Some(s) if s.starts_with('-') => return fail(&crate::lang::t_args("Unknown option {}.", &[&plain(s, 40)]), 2),
            Some(s) => {
                if name.is_some() {
                    return fail(&crate::lang::t("playlist new takes one playlist name and --rules '...'."), 2);
                }
                name = Some(s.to_string());
            }
            None => return fail(&crate::lang::t("Playlist arguments must be text."), 2),
        }
    }
    let Some(name) = name else {
        return fail(&crate::lang::t("playlist new needs a name and --rules '...'."), 2);
    };
    let Some(rules) = rules else {
        return fail(&crate::lang::t("playlist new needs --rules '...'."), 2);
    };
    if output.is_some() && !play {
        return fail(&crate::lang::t("--output on playlist new needs --play."), 2);
    }
    if play {
        #[cfg(unix)]
        {
            let (player, started_player) = match connect_or_start_player() {
                Ok(pair) => pair,
                Err(why) => return fail(&why, 1),
            };
            let mut app = headless_app(player);
            if let Some(out_name) = output.as_deref() {
                if let Err(why) = resolve_output_on(&mut app, out_name) {
                    leave_err(app, &why, started_player, 1);
                }
            }
            let (id, matched) = match crate::app::playlists::create_smart_playlist(&mut app.api, &name, &rules) {
                Ok(res) => res,
                Err(why) => leave_err(app, &why, started_player, 1),
            };
            let summary = created_sentence(&app.api, &name, matched);
            let baseline = PlaybackBaseline::capture(&app);
            if let Err(why) = app.play_smart_of(id, &name) {
                leave_err(app, &format!("{summary} {why}"), started_player, 1);
            }
            if let Err(why) = confirm_started(&mut app, &baseline, false) {
                leave_err(app, &format!("{summary} {why}"), started_player, 1);
            }
            let _ = write_line(&clean_line(&summary));
            finish_app(app, Some(&name), "");
        }
        #[cfg(not(unix))]
        return fail(&crate::player::unavailable(), 1);
    }
    if let Err(why) = crate::overlay::check_library(false) {
        return fail(&why, 1);
    }
    if let Err(why) = crate::overlay::enter_window_once() {
        return fail(&why, 1);
    }
    let mut api = crate::services::new_facade();
    let (code, line) = match crate::app::playlists::create_smart_playlist(&mut api, &name, &rules) {
        Ok((_, matched)) => (0, created_sentence(&api, &name, matched)),
        Err(why) => {
            eprintln!("{}", clean_line(&why));
            crate::overlay::leave_window(api, 1);
        }
    };
    let _ = write_line(&clean_line(&line));
    crate::overlay::leave_window(api, code)
}

/// `--import-playlist FILE...`: makes a playlist from each file, says how many of its songs were found and names the
/// others, and ends. 1 when a file gave no playlist.
pub fn import_playlists(files: &[std::path::PathBuf]) -> ! {
    if let Err(why) = crate::overlay::check_library(false) {
        std::process::exit(fail(&why, 1));
    }
    if let Err(why) = crate::overlay::enter_window_once() {
        std::process::exit(fail(&why, 1));
    }
    let mut api = crate::services::new_facade();
    let mut code = 0;
    let mut lists = Vec::new();
    for path in files {
        match crate::app::playlist_files::files_of(path) {
            Ok(found) => lists.extend(found),
            Err(why) => code = fail(&format!("{}: {why}", path.display()), 1),
        }
    }
    for file in &lists {
        let read = match api.reader() {
            Some(reader) => crate::app::playlist_files::read_file(file, &reader),
            None => Err(crate::lang::t("The library cannot be read")),
        };
        match read.and_then(|import| import.keep(&mut api).map(|kept| (import, kept))) {
            Ok((import, (made, said))) => {
                let _ = write_line(&clean_line(&said));
                if let Some(title) = import.lost_title() {
                    let _ = write_line(&format!("{title}:"));
                }
                for (number, shown) in import.lost_lines() {
                    let _ = write_line(&format!("  {number}  {}", clean_line(&shown)));
                }
                if made.is_none() {
                    code = 1;
                }
            }
            Err(why) => code = fail(&format!("{}: {why}", file.display()), 1),
        }
    }
    crate::overlay::leave_window(api, code)
}

fn created_sentence(api: &chilpa_api::Chilpa, name: &str, matched: usize) -> String {
    api.tf(
        "Created smart playlist \"{}\" ({} song).",
        "Created smart playlist \"{}\" ({} songs).",
        matched as i64,
        &[name, &matched.to_string()],
    )
}

#[cfg(unix)]
fn resolve_output_on(app: &mut crate::app::App, query: &str) -> Result<String, String> {
    app.output_name_command(query)?;
    pump_while(app, SETTLE, |a| a.output_pending());
    if app.output_pending() {
        return Err(crate::lang::t("The output did not answer in time."));
    }
    app.take_output_verdict().unwrap_or_else(|| Ok(app.chosen_output_label()))
}

#[cfg(unix)]
#[derive(Default)]
struct HeadlessArgs {
    stop: bool,
    play: Option<String>,
    swarm: Option<String>,
    radio: Option<String>,
    output: Option<String>,
    files: Vec<String>,
}

#[cfg(unix)]
fn parse_headless(args: &[OsString]) -> Result<HeadlessArgs, String> {
    let mut out = HeadlessArgs::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut val = || -> Result<String, String> {
            it.next()
                .and_then(|v| v.to_str().map(String::from))
                .ok_or_else(|| crate::lang::t_args("{} needs a value.", &[&plain(&arg.to_string_lossy(), 40)]))
        };
        match arg.to_str() {
            Some("--stop") => out.stop = true,
            Some("--play") => out.play = Some(val()?),
            Some(s) if s.starts_with("--play=") => out.play = Some(s["--play=".len()..].to_string()),
            Some("--swarm") => out.swarm = Some(val()?),
            Some(s) if s.starts_with("--swarm=") => out.swarm = Some(s["--swarm=".len()..].to_string()),
            Some("--radio") => out.radio = Some(val()?),
            Some(s) if s.starts_with("--radio=") => out.radio = Some(s["--radio=".len()..].to_string()),
            Some("--output") => out.output = Some(val()?),
            Some(s) if s.starts_with("--output=") => out.output = Some(s["--output=".len()..].to_string()),
            Some("--") => {
                for rest in it.by_ref() {
                    out.files.push(rest.to_str().ok_or_else(|| crate::lang::t("A name that is not text cannot be opened."))?.to_string());
                }
            }
            Some(s) if s.starts_with('-') => return Err(crate::lang::t_args("Unknown headless option {}.", &[&plain(s, 40)])),
            Some(word) => out.files.push(word.to_string()),
            None => return Err(crate::lang::t("A name that is not text cannot be opened.")),
        }
    }
    if out.stop && (out.play.is_some() || out.swarm.is_some() || out.radio.is_some() || out.output.is_some() || !out.files.is_empty()) {
        return Err(crate::lang::t("--stop does not go together with playback or output options."));
    }
    if out.play.is_some() && !out.files.is_empty() {
        return Err(crate::lang::t("--play takes words, not files: give the words in one piece, for example --play \"hip hop christmas\""));
    }
    if out.swarm.is_some() && !out.files.is_empty() {
        return Err(crate::lang::t("--swarm takes words, not files: give the words in one piece, for example --swarm \"ball and biscuit\""));
    }
    if out.play.is_some() && out.swarm.is_some() {
        return Err(crate::lang::t("--play and --swarm do not go together: --play chooses what fits the words, --swarm always starts a Song Swarm"));
    }
    if out.swarm.as_deref().is_some_and(|w| w.trim().is_empty()) {
        return Err(crate::lang::t("--swarm needs words to start from, for example --swarm \"ball and biscuit\""));
    }
    if out.radio.is_some() && !out.files.is_empty() {
        return Err(crate::lang::t("--radio takes a station address, not files"));
    }
    if out.radio.is_some() && (out.play.is_some() || out.swarm.is_some()) {
        return Err(crate::lang::t("--radio does not go together with --play or --swarm"));
    }
    if let Some(raw) = &out.radio {
        out.radio = Some(crate::radio::check_station_url(raw).map_err(|why| why.to_string())?);
    }
    Ok(out)
}

/// Parses command-line files, folders, or one music link cleanly.
pub fn target_from_words(words: &[String]) -> Result<Option<chilpa_chiltuipa_open::Target>, String> {
    if words.is_empty() {
        return Ok(None);
    }
    let home = crate::platform::home();
    if let [one] = words {
        if chilpa_chiltuipa_open::looks_like_link(one) {
            return chilpa_chiltuipa_open::parse(one, home.as_deref()).map(Some).map_err(|why| why.to_string());
        }
    }
    let shown = |why: chilpa_chiltuipa_open::OpenError| {
        let seen: Vec<String> = words
            .iter()
            .map(|w| if chilpa_chiltuipa_open::looks_like_link(w) { "(a link)".to_string() } else { w.escape_debug().to_string() })
            .collect();
        format!("{why}: {}", chilpa_chiltuipa_open::plain(&seen.join(" "), 200))
    };
    chilpa_chiltuipa_open::check_paths(words).map(|paths| Some(chilpa_chiltuipa_open::Target::Paths(paths))).map_err(shown)
}

#[cfg(unix)]
fn run_headless(args: &[OsString]) -> i32 {
    if !crate::player::AVAILABLE {
        return fail(&crate::player::unavailable(), 1);
    }
    let parsed = match parse_headless(args) {
        Ok(p) => p,
        Err(why) => return fail(&why, 2),
    };
    if parsed.stop {
        let paths = match crate::player::start::paths() {
            Ok(p) => p,
            Err(why) => return fail(&why, 1),
        };
        let (build, _) = crate::player::identity();
        let (text, code) = match crate::player::start::stop(&paths, &build, Duration::from_secs(5)) {
            crate::player::start::Stopped::Nobody => (crate::player::start::nothing_playing(), 0),
            crate::player::start::Stopped::Gone => (crate::lang::t("The music has stopped."), 0),
            crate::player::start::Stopped::Terminated | crate::player::start::Stopped::Killed => {
                (crate::lang::t("The music has stopped (the player did not answer and was ended)."), 0)
            }
            crate::player::start::Stopped::Still => (crate::lang::t("chiltuipa: the player did not end within 5 seconds."), 1),
            crate::player::start::Stopped::Failed(why) => (crate::lang::t_args("chiltuipa: {}", &[&why]), 1),
        };
        let _ = write_line(&clean_line(&text));
        return code;
    }
    let open_target = match target_from_words(&parsed.files) {
        Ok(t) => t,
        Err(why) => return fail(&why, 2),
    };
    if matches!(open_target, Some(chilpa_chiltuipa_open::Target::Link(_))) {
        return fail(&crate::lang::t("headless cannot open links; give a file, folder, --play, --swarm or --radio."), 2);
    }
    let (player, started_player) = match connect_or_start_player() {
        Ok(pair) => pair,
        Err(why) => return fail(&why, 1),
    };
    let mut app = headless_app(player);
    let mut output_label = None;
    if let Some(out_query) = parsed.output.as_deref() {
        match resolve_output_on(&mut app, out_query) {
            Ok(label) => output_label = Some(label),
            Err(why) => leave_err(app, &why, started_player, 1),
        }
    }
    let baseline = PlaybackBaseline::capture(&app);
    let mut fallback: Option<String> = None;
    if let Some(words) = parsed.play.as_deref() {
        use crate::app::play_words::{understand, wait_for_servers, Outcome};
        wait_for_servers(&mut app.api, |msg| eprintln!("{}", clean_line(msg)));
        match understand(&mut app.api, words) {
            Outcome::Nothing(why) => leave_err(app, &why, started_player, 1),
            Outcome::Ask(options) => {
                let choices: Vec<String> = options.into_iter().map(|o| o.label).collect();
                let msg = crate::lang::t_args("More than one match for \"{}\": {}.", &[&plain(words, 40), &choices.join(", ")]);
                leave_err(app, &msg, started_player, 1);
            }
            outcome => {
                app.play_begin(outcome);
                pump_while(&mut app, SETTLE, |a| a.swarm_fresh() || a.mix_busy() || a.remote_waiting() > 0);
                if let Err(why) = confirm_started(&mut app, &baseline, true) {
                    leave_err(app, &why, started_player, 1);
                }
                let _ = app.leave_with_music();
                fallback = Some(words.to_string());
            }
        }
    } else if let Some(words) = parsed.swarm.as_deref() {
        if let Err(why) = app.swarm_words(words) {
            leave_err(app, &why, started_player, 1);
        }
        pump_while(&mut app, SETTLE, |a| a.swarm_fresh() || a.mix_busy() || a.remote_waiting() > 0);
        if let Err(why) = confirm_started(&mut app, &baseline, true) {
            leave_err(app, &why, started_player, 1);
        }
        let _ = app.leave_with_music();
        fallback = Some(words.to_string());
    } else if let Some(url) = parsed.radio.as_deref() {
        if let Err(why) = app.radio_play_address(url, None) {
            leave_err(app, &why, started_player, 1);
        }
        if let Err(why) = confirm_radio_started(&mut app, &baseline, url) {
            leave_err(app, &why, started_player, 1);
        }
        fallback = Some(crate::radio::hide_addresses(url));
    } else if let Some(target) = open_target {
        app.open_given(&target);
        pump_while(&mut app, SETTLE, |a| a.opening_busy() || a.remote_waiting() > 0);
        if let Err(why) = confirm_started(&mut app, &baseline, false) {
            leave_err(app, &why, started_player, 1);
        }
    } else if output_label.is_none() {
        let playing = app.remote_playing();
        let line = if playing {
            let output = app.chosen_output_label();
            describe_playing(&app, None, &output)
        } else {
            crate::player::start::stays()
        };
        finish_app(app, None, &line);
    } else {
        let out = output_label.unwrap_or_default();
        let line = if app.remote_playing() {
            describe_playing(&app, None, &out)
        } else {
            crate::lang::t_args("Using {}.", &[&plain(&out, 60)])
        };
        finish_app(app, None, &line);
    }
    pump_while(&mut app, Duration::from_secs(2), |a| a.remote_waiting() > 0);
    let output = output_label.unwrap_or_else(|| app.chosen_output_label());
    let line = describe_playing(&app, fallback.as_deref(), &output);
    finish_app(app, fallback.as_deref(), &line)
}

#[cfg(not(unix))]
fn run_headless(_args: &[OsString]) -> i32 {
    fail(&crate::player::unavailable(), 1)
}
/// Removes `--headless` before `--`, keeping any later argument of that name as a file.
pub fn without_headless(args: &[OsString]) -> Vec<OsString> {
    let mut kept = Vec::with_capacity(args.len());
    let mut after_sep = false;
    for arg in args {
        if !after_sep && arg == "--" {
            after_sep = true;
        }
        if !after_sep && arg == "--headless" {
            continue;
        }
        kept.push(arg.clone());
    }
    kept
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use chilpa_chiltuipa_remote::state::ItemId;

    fn baseline() -> PlaybackBaseline {
        PlaybackBaseline {
            seq: 1,
            mode: Mode::Stopped,
            current: None,
            queue_len: 0,
            failed: 0,
            notice: String::new(),
            trouble: String::new(),
            station_said: String::new(),
        }
    }

    fn model(seq: u64, mode: Mode, current: Option<u64>) -> Model {
        Model {
            run: 1,
            seq,
            now_playing: None,
            transport: chilpa_chiltuipa_remote::state::Transport { mode, position_ms: 0, rate_milli: 1000 },
            volume: 100,
            shuffle: false,
            stop_after: false,
            repeat: Repeat::Off,
            library_rev: 0,
            queue: Default::default(),
            current: current.map(ItemId),
            sound: Default::default(),
            server_setup: Default::default(),
            servers: Default::default(),
        }
    }

    #[test]
    fn start_verdict_waits_for_playing_and_ignores_background_mix_reread_once_playing() {
        let base = baseline();

        // Command replied (waiting == 0) and updated current, but audio thread is not Playing yet.
        let queued = model(2, Mode::Stopped, Some(10));
        let state = StartState {
            model: Some(&queued),
            failed: 0,
            waiting: 0,
            play_running: true,
            swarm_fresh: false,
            mix_busy: false,
            opening_busy: false,
            require_theme: true,
        };
        assert_eq!(start_verdict(state, &base), StartVerdict::Wait);

        // Once Playing, a library_changed-triggered background mix re-read does not falsely fail startup.
        let playing = model(3, Mode::Playing, Some(10));
        let state = StartState {
            model: Some(&playing),
            failed: 0,
            waiting: 0,
            play_running: true,
            swarm_fresh: false,
            mix_busy: true,
            opening_busy: false,
            require_theme: true,
        };
        assert_eq!(start_verdict(state, &base), StartVerdict::Started);

        // While the first Song Swarm list has not been queued yet, keep waiting even if Playing.
        let state = StartState {
            model: Some(&playing),
            failed: 0,
            waiting: 0,
            play_running: true,
            swarm_fresh: true,
            mix_busy: false,
            opening_busy: false,
            require_theme: true,
        };
        assert_eq!(start_verdict(state, &base), StartVerdict::Wait);

        // Nothing sent and nothing changed: fail immediately without waiting.
        let idle = model(1, Mode::Stopped, None);
        let state = StartState {
            model: Some(&idle),
            failed: 0,
            waiting: 0,
            play_running: false,
            swarm_fresh: false,
            mix_busy: false,
            opening_busy: false,
            require_theme: false,
        };
        assert_eq!(start_verdict(state, &base), StartVerdict::Fail);

        // Refused command or sound trouble fails immediately.
        let state = StartState {
            model: Some(&playing),
            failed: 1,
            waiting: 0,
            play_running: true,
            swarm_fresh: false,
            mix_busy: false,
            opening_busy: false,
            require_theme: true,
        };
        assert_eq!(start_verdict(state, &base), StartVerdict::Fail);

        let mut troubled = queued.clone();
        troubled.sound.trouble = "device gone".into();
        let state = StartState {
            model: Some(&troubled),
            failed: 0,
            waiting: 0,
            play_running: true,
            swarm_fresh: false,
            mix_busy: false,
            opening_busy: false,
            require_theme: true,
        };
        assert_eq!(start_verdict(state, &base), StartVerdict::Fail);

        // Skipping an unavailable track puts text in sound.trouble while playback still starts.
        let mut skipped = playing.clone();
        skipped.sound.trouble = "Skipped 1 unavailable track".into();
        let state = StartState {
            model: Some(&skipped),
            failed: 0,
            waiting: 0,
            play_running: false,
            swarm_fresh: false,
            mix_busy: false,
            opening_busy: false,
            require_theme: false,
        };
        assert_eq!(start_verdict(state, &base), StartVerdict::Started);
    }
}
