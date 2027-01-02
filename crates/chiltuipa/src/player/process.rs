//! `chiltuipa player`: the music without a window ([#38](https://github.com/chiltuipa/chiltuipa/issues/38)).
//!
//! One process per profile: it holds the profile lock, plays on Chilpa's facade and serves windows on
//! a socket through the host of `chilpa-chiltuipa-tui-player`. Nothing starts it by itself yet.
//!
//! Exit codes: 0 after a stop or the quiet period, 1 for any fault (the text is on stdout until the
//! start has succeeded), 2 for a wrong option, 3 when somebody else holds the profile.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chilpa_api::Chilpa;
use chilpa_chiltuipa_remote::observe::{Observed, ObservedText};
use chilpa_chiltuipa_remote::local::{Listener, Policy, SocketPaths};
use chilpa_chiltuipa_tui_player::{Config, EndReason, Engine, EngineError, Host, HostError, PlayerCmd, QueueCmd};
use serde_json::Value;

use super::FacadeEngine;
use crate::app::Playing;
use crate::media::{self, Media};
use crate::overlay;

/// The profile name of the socket; the window asks for the same one.
pub const PROFILE: &str = "default";
/// Another player holds the profile lock: a window can tell this from any other fault.
pub const EXIT_HELD: i32 = 3;
/// With no window and nothing playing the player ends itself after this long.
const QUIET: Duration = Duration::from_secs(30 * 60);
/// Past this after the end began, the process leaves whatever hangs (the whole end is bound by 5 s).
/// Cutting the save short is no danger to the queue: Chilpa writes it to a new file and renames that over the
/// old one (chilpa-api, listen/storage.rs `write_snapshot`), so the file on disk is always a whole queue,
/// the old or the new one. A cut leaves at most a stray `listenlist.tmp`.
const HARD_LIMIT: Duration = Duration::from_millis(4500);
/// How long the engine may take to be made before the start counts as failed.
const READY_WITHIN: Duration = Duration::from_secs(120);
/// How long the player waits for background plugin startup before signalling ready.
/// Kept well below the window's 15 s start limit (`Limits::DEFAULT.total` in `player/start.rs`)
/// so a hung plugin cannot block startup or library playback.
const PLUGINS_WAIT: Duration = Duration::from_secs(4);
/// How often the media controls are looked at.
const MEDIA_EVERY: Duration = Duration::from_millis(250);
/// The facade writes the queue down when a track starts and every ten seconds while it plays, but not
/// after every change (nothing playing, for one): after a change of the queue the player writes it
/// down itself once this long has passed without another.
const SAVE_AFTER: Duration = Duration::from_secs(2);

static STOP: AtomicBool = AtomicBool::new(false);

/// A stop from the session or the tray: the same flag SIGTERM sets.
pub fn request_stop() {
    STOP.store(true, Ordering::Relaxed);
}

/// The help, in the words of the catalogue (Chilpa's own rule: no English text in a program that is translated).
fn help() -> String {
    format!(
        "{}\n\n  {}\n\n{}",
        crate::lang::t("chiltuipa player: the music without a window (experimental)."),
        crate::lang::t("--log FILE      where the messages go (default: player.log beside the window's)"),
        crate::lang::t("It ends on SIGTERM or SIGINT, after saving the queue."),
    )
}

struct Options {
    log: Option<std::path::PathBuf>,
}

fn options() -> Result<Options, String> {
    let mut log = None;
    let mut args = std::env::args_os().skip(2);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--log") => log = Some(args.next().ok_or_else(|| crate::lang::t("--log needs a value"))?.into()),
            Some("--upgrade-library") => return Err(crate::lang::t("the player never upgrades the library; run `chiltuipa --upgrade-library`")),
            Some("--help" | "-h") => { println!("{}", help()); std::process::exit(0) }
            _ => return Err(format!("{}\n\n{}", crate::lang::t_args("unknown option {}", &[&arg.to_string_lossy()]), help())),
        }
    }
    Ok(Options { log })
}

/// Says why the start failed and leaves; stdout is still the caller's here.
fn fail(code: i32, text: &str) -> ! {
    println!("{text}");
    std::process::exit(code)
}

/// A number that differs for each run: the time and the process.
fn run_number() -> u64 {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    (nanos ^ u64::from(std::process::id()).rotate_left(40)).max(1)
}

/// How long the engine may take to be made: 120 s; a test shortens it, and only in a development run.
fn ready_within() -> Duration {
    match dev_ms("CHILTUIPA_PLAYER_READY_MS") {
        Some(ms) => Duration::from_millis(ms),
        None => READY_WITHIN,
    }
}

/// A number of milliseconds from the environment, honoured only in a development run (CHILPA_DEV=1).
fn dev_ms(name: &str) -> Option<u64> {
    let dev = std::env::var_os("CHILPA_DEV").is_some_and(|v| v == "1");
    std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok()).filter(|_| dev)
}

/// The quiet period: 30 minutes; a test shortens it, and only in a development run.
fn quiet() -> Duration {
    let dev = std::env::var_os("CHILPA_DEV").is_some_and(|v| v == "1");
    match std::env::var("CHILTUIPA_PLAYER_QUIET_MS").ok().and_then(|v| v.parse::<u64>().ok()) {
        Some(ms) if dev => Duration::from_millis(ms),
        _ => QUIET,
    }
}

/// How often logind is asked whether the user is still there (a development run may shorten it for a test).
fn login_look() -> Duration {
    dev_ms("CHILTUIPA_LOGIN_LOOK_MS").map_or(Duration::from_secs(10), Duration::from_millis)
}

/// The player ends with its user's login (nothing there to hear it) unless the user lingers; with no logind, no system
/// bus or any error nothing happens (see `chilpa_chiltuipa_media::when_login_ends`).
fn watch_login(config: &mut Config) {
    let Some(uid) = chilpa_chiltuipa_media::my_uid() else { return };
    let flag = std::sync::Arc::new(AtomicBool::new(false));
    config.login_ended = Some(flag.clone());
    chilpa_chiltuipa_media::when_login_ends(uid, login_look(), || true, move || flag.store(true, Ordering::Relaxed));
}

/// Gives freed heap pages back to the system (glibc only).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn trim_heap() -> bool {
    // SAFETY: malloc_trim(0) takes no pointers, is safe to call from any thread on glibc,
    // and returns non-zero when it released free pages back to the operating system.
    unsafe { libc::malloc_trim(0) != 0 }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn trim_heap() -> bool {
    false
}

/// Runs the player; never returns.
pub fn main() -> ! {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    chilpa_api::heap_arenas::cap();
    let options = options().unwrap_or_else(|why| {
        eprintln!("{}", crate::lang::t_args("chiltuipa player: {}", &[&why.to_string()]));
        std::process::exit(2)
    });
    detach_and_listen();
    let own_folder = options.log.is_none();
    let Some(log) = options.log.or_else(|| crate::log::default_from_env().map(|p| p.with_file_name("player.log"))) else {
        fail(1, crate::lang::t("chiltuipa player: no private folder for the log; name one with --log FILE").as_str());
    };
    let refused = |why: std::io::Error| -> ! {
        fail(1, &crate::lang::t_args("chiltuipa player: {} cannot be written: {}", &[&log.to_string_lossy().escape_debug().to_string(), &why.to_string()]))
    };
    let log_file = crate::log::open(&log, own_folder).unwrap_or_else(|why| refused(why));
    let lock = overlay::enter().unwrap_or_else(|why| fail(if overlay::is_already_running(&why) { EXIT_HELD } else { 1 }, &why));
    // After the lock: it starts a thread, and overlay::enter has finished changing XDG_CONFIG_HOME.
    if let Err(why) = crate::log::redirect_without_addresses(log_file) {
        refused(why);
    }
    if let Err(text) = overlay::check_library(false) {
        fail(1, &text);
    }
    let paths = SocketPaths::from_env(PROFILE).unwrap_or_else(|why| fail(1, &crate::lang::t_args("chiltuipa player: no socket: {}", &[&why.to_string()])));
    // The listener has a clone; this one is kept until the facade has been dropped, which writes the queue.
    let listener = Listener::bind(&paths, Policy::current(), lock.clone()).unwrap_or_else(|why| fail(1, &crate::lang::t_args("chiltuipa player: the socket cannot be made: {}", &[&why.to_string()])));
    // Counted as a start only from here: a socket that cannot be made says nothing about the library.
    chilpa_api::startup_chain::arm();
    let mut config = Config::new(super::identity().0, run_number());
    config.protocol = super::identity().1;
    config.quiet = quiet();
    config.library = super::library_version();
    watch_login(&mut config);
    let (ready_tx, ready) = channel::<()>();
    let library = overlay::existing_library();
    let refused = std::sync::Arc::new(AtomicBool::new(false));
    let (its_library, its_refused) = (library.clone(), refused.clone());
    let host = Host::start(listener, move || {
        // On the loop thread for good: Chilpa's facade is not made to move.
        // A test makes the start hang here, as a library on a dead disk does.
        if let Some(ms) = dev_ms("CHILTUIPA_PLAYER_STALL_MS") {
            std::thread::sleep(Duration::from_millis(ms));
        }
        // The library may be in use by another program: it is waited for here, until a stop (#469).
        let Some((mut api, over)) = crate::startup_wait::facade_with_library_until(its_library.as_deref(), &its_refused, &STOP) else {
            return Err(EngineError::Failed);
        };
        // Not start_services: it starts Chilpa's own media controls under Chilpa's name.
        api.start_plugins();
        // Wait briefly so normal startup finishes loading plugins and installs openers before
        // the first streaming song arrives, while a hung plugin cannot exceed the window's
        // 15 s start limit (#299). Any plugin still loading finishes in the background.
        // With no plugin nothing is waited for: Chilpa's start of the plugins also writes to the library,
        // which can take as long as a scan holds it (#210).
        if plugins_installed(&Chilpa::plugins_dir()) {
            wait_for_plugins(&mut api, PLUGINS_WAIT);
        }
        api.start_scrobbling();
        api.start_servers();
        let engine = ProcessEngine::new(FacadeEngine::new(api).error_is_over(over));
        trim_heap();
        let _ = ready_tx.send(());
        Ok(engine)
    }, config).unwrap_or_else(|why| fail(1, &crate::lang::t_args("chiltuipa player: {}", &[&why.to_string()])));
    let mut waiting = Instant::now() + ready_within();
    let mut engine_ready = false;
    loop {
        // The time another program keeps the library is not the engine's.
        if refused.load(Ordering::Relaxed) || library.as_deref().and_then(crate::library_user::held).is_some() {
            waiting = Instant::now() + ready_within();
        }
        match ready.recv_timeout(Duration::from_millis(50)) {
            Ok(()) => {
                engine_ready = true;
                break;
            }
            Err(RecvTimeoutError::Timeout) if !host.has_ended() && !STOP.load(Ordering::Relaxed) && Instant::now() < waiting => {}
            // The engine could not be made (the sender went), the end was asked for, or it took too long.
            Err(_) => break,
        }
    }
    if !engine_ready && !STOP.load(Ordering::Relaxed) {
        // The loop thread may be stuck inside the engine's making: waiting for it has no end, so the
        // hard limit runs first, as it does for every other end.
        hard_limit();
        host.handle().shutdown(false);
        let _ = host.wait();
        settle_settings();
        fail(1, &crate::lang::t("chiltuipa player: the engine could not be started (see player.log)"));
    }
    if !engine_ready {
        // Told to end before it was ready: no crash, and no fault.
        crate::startup_wait::ended_by_the_listener();
    }
    if engine_ready {
        chilpa_api::startup_chain::mark_healthy();
        // The start has succeeded: from here nothing reads the caller's terminal or writes to it.
        quiet_stdio();
        #[cfg(target_os = "macos")]
        super::macos::show_sign();
        #[cfg(windows)]
        super::windows::show_tray();
    }
    to_the_end(host, lock)
}

/// Whether the folder of the plugins holds one, or one that an interrupted update left to be put back.
fn plugins_installed(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name.starts_with(".rollback-") || (!name.starts_with('.') && entry.path().join("manifest.json").is_file())
    }))
}

fn plugins_starting(api: &mut Chilpa) -> bool {
    let raw = api.sources_json();
    serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v.get("starting").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn wait_for_plugins(api: &mut Chilpa, limit: Duration) {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        api.poll();
        if !plugins_starting(api) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Leaves the process, whatever hangs, once the end has begun for this long.
/// When the end began: what is left of the hard limit is what the last settings may still use.
static END_BEGAN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
/// The most the last settings may wait for their writer.
const SETTLE_AT_MOST: Duration = Duration::from_secs(2);

/// Chilpa writes settings from a thread of its own: a value set just before the end waits here, for what is
/// left of the hard limit and 2 s at the most (the hard end itself does not wait).
pub fn settle_settings() {
    let left = END_BEGAN.get().map_or(SETTLE_AT_MOST, |t| HARD_LIMIT.saturating_sub(t.elapsed()));
    chilpa_api::settle_preferences(left.min(SETTLE_AT_MOST));
}

fn hard_limit() {
    let _ = END_BEGAN.set(Instant::now());
    std::thread::spawn(|| {
        std::thread::sleep(HARD_LIMIT);
        eprintln!("{}", crate::lang::t("chiltuipa player: did not end in time, leaving"));
        std::process::exit(1);
    });
}

/// Waits for the end of the host or a stop from outside, saves, and leaves with an exit code.
fn to_the_end(host: Host, lock: overlay::ProfileLock) -> ! {
    let handle = host.handle();
    while !host.has_ended() && !STOP.load(Ordering::Relaxed) {
        // Looked at four times a second: a stop from outside waits at most that long, and an idle player is not woken 20 times a second for it.
        std::thread::sleep(Duration::from_millis(250));
    }
    // The end begins: the hard limit first, then the save (before anything that can hang).
    hard_limit();
    if STOP.load(Ordering::Relaxed) {
        handle.shutdown(true);
    }
    #[cfg(target_os = "macos")]
    super::macos::hide_sign();
    #[cfg(windows)]
    super::windows::hide_tray();
    // The facade is gone (its Drop wrote the queue) and so is the listener: only now the lock is freed.
    let end = wait_then_release(host, lock);
    if end.reason == EndReason::LoginEnded {
        eprintln!("{}", crate::lang::t("chiltuipa player: the login is over, the queue is saved, ending"));
    }
    if end.reason == EndReason::EngineFailed && STOP.load(Ordering::Relaxed) {
        // Stopped while it waited for the library: nothing was opened, played or changed.
        std::process::exit(0);
    }
    if end.save_failed || matches!(end.reason, EndReason::LoopFailed | EndReason::EngineFailed) {
        eprintln!("{}", crate::lang::t_args("chiltuipa player: ended with a fault: {}", &[&format!("{end:?}")]));
        std::process::exit(1);
    }
    std::process::exit(0)
}

/// What a window needs to leave its music playing: made while it is still open, so that nothing is
/// given up before it is certain that the next window will find the player.
pub struct Ready {
    lock: overlay::ProfileLock,
    listener: Listener,
    log: std::path::PathBuf,
}

/// Opens the socket for the player this process is about to be. The error is a sentence for the window.
pub fn prepare(front: bool, lock: Option<overlay::ProfileLock>) -> Result<Ready, String> {
    let cannot = |why: String| crate::lang::t_args("The music cannot be left playing: {}", &[&why]);
    let (true, Some(lock)) = (front, lock) else {
        return Err(cannot(crate::lang::t("start chiltuipa with --keep-playing for that")));
    };
    let log = crate::log::default_from_env().map(|p| p.with_file_name("player.log")).ok_or_else(|| cannot(crate::lang::t("there is no private folder for its log")))?;
    let paths = SocketPaths::from_env(PROFILE).map_err(|why| cannot(why.to_string()))?;
    let listener = Listener::bind(&paths, Policy::current(), lock.clone()).map_err(|why| cannot(why.to_string()))?;
    Ok(Ready { lock, listener, log })
}

/// The window is gone and its terminal given back: this process goes on as the player, with the
/// facade it plays on, so the sound never stops, and the shell gets its prompt. `stopped` is the
/// window's own flag for a stop from outside.
pub fn go_on(
    ready: Ready,
    mut api: Chilpa,
    media: Option<Media>,
    radio: crate::station::RadioState,
    dj: crate::dj::Dj,
    front: super::front::Front,
    stopped: &AtomicBool,
) -> ! {
    detach_and_listen();
    if stopped.load(Ordering::Relaxed) {
        STOP.store(true, Ordering::Relaxed);
    }
    let playing = (api.now_playing().playing && !api.now_playing().paused) || radio.active.as_ref().is_some_and(|a| !a.stopped);
    let line = if playing {
        super::start::plays_on()
    } else if api.servers().iter().any(|s| s.enabled && s.syncing) {
        super::start::reads_on()
    } else {
        super::start::stays()
    };
    let mut config = Config::new(super::identity().0, run_number());
    config.protocol = super::identity().1;
    config.quiet = quiet();
    config.library = super::library_version();
    watch_login(&mut config);
    let host = Host::start(ready.listener, move || {
        let engine = ProcessEngine::with(FacadeEngine::new(api).with_radio(radio).with_dj(dj), media);
        trim_heap();
        engine
    }, config);
    // The line about the background is said only once the host runs. If it did not start, the terminal is still the
    // user's: the facade went with the closure (its Drop wrote the queue), and the words say so.
    let host = release_when_started(host, || front.release(&line)).unwrap_or_else(|why| {
        let cannot = crate::lang::t_args("The music cannot be left playing: {}", &[&why.to_string()]);
        fail(1, &format!("{cannot} {}", crate::lang::t("The queue is saved.")))
    });
    if let Err(why) = redirect_stderr(&ready.log, true) {
        eprintln!("{}", crate::lang::t_args("chiltuipa player: {} cannot be written: {}", &[&ready.log.to_string_lossy().escape_debug().to_string(), &why.to_string()]));
    }
    quiet_stdio();
    // The folder it was started in may be on a disk that is to be taken out.
    let _ = std::env::set_current_dir("/");
    to_the_end(host, ready.lock)
}

/// Says `release` (the line for the shell) only when the host started: a host that did not start says nothing.
fn release_when_started<H>(started: Result<H, HostError>, release: impl FnOnce()) -> Result<H, HostError> {
    if started.is_ok() {
        release();
    }
    started
}

/// Its own session (not a fault when we lead a group), a closed terminal does not matter,
/// and a stop from outside is a flag.
#[cfg(unix)]
fn detach_and_listen() {
    extern "C" fn leave(_: libc::c_int) {
        STOP.store(true, Ordering::Relaxed);
    }
    // SAFETY: setsid has no arguments; the handler only stores a flag; SIG_IGN is a valid disposition.
    unsafe {
        libc::setsid();
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        for signal in [libc::SIGTERM, libc::SIGINT] {
            libc::signal(signal, leave as *const () as libc::sighandler_t);
        }
    }
}

/// No console: a close of the session is a flag, as SIGTERM is on Unix.
#[cfg(windows)]
fn detach_and_listen() {
    crate::player::windows::watch_session(|| STOP.store(true, Ordering::Relaxed));
}

#[cfg(unix)]
fn redirect_stderr(path: &std::path::Path, own_folder: bool) -> std::io::Result<()> {
    crate::log::stderr_without_addresses(path, own_folder)
}

#[cfg(windows)]
fn redirect_stderr(path: &std::path::Path, _own_folder: bool) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let handle = file.as_raw_handle();
    // The handle must stay open for the life of the process.
    STDERR_LOG.set(file).map_err(|_| std::io::Error::other("stderr already redirected"))?;
    let ok = unsafe {
        windows_sys::Win32::System::Console::SetStdHandle(
            windows_sys::Win32::System::Console::STD_ERROR_HANDLE,
            handle as _,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
static STDERR_LOG: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

/// stdin and stdout go to /dev/null.
#[cfg(unix)]
fn quiet_stdio() {
    use std::os::fd::AsRawFd;
    if let Ok(null) = std::fs::OpenOptions::new().read(true).write(true).open("/dev/null") {
        // SAFETY: both descriptors are open; 0 and 1 are replaced, not closed.
        unsafe {
            libc::dup2(null.as_raw_fd(), 0);
            libc::dup2(null.as_raw_fd(), 1);
        }
    }
}

#[cfg(windows)]
fn quiet_stdio() {
    use std::os::windows::io::AsRawHandle;
    let Ok(null) = std::fs::OpenOptions::new().read(true).write(true).open("NUL") else { return };
    let handle = null.as_raw_handle();
    let _ = STDIO_NULL.set(null);
    unsafe {
        windows_sys::Win32::System::Console::SetStdHandle(windows_sys::Win32::System::Console::STD_INPUT_HANDLE, handle as _);
        windows_sys::Win32::System::Console::SetStdHandle(windows_sys::Win32::System::Console::STD_OUTPUT_HANDLE, handle as _);
    }
}

#[cfg(windows)]
static STDIO_NULL: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

/// What a command of the desktop's media controls (as `media::action` names it) asks the engine to do.
pub fn media_command(name: &str, args: &Value) -> Option<PlayerCmd> {
    let value = args["value"].as_f64().unwrap_or(0.0);
    Some(match name {
        "playback.play" => PlayerCmd::Play,
        "playback.pause" => PlayerCmd::Pause,
        "playback.toggle" => PlayerCmd::Toggle,
        "playback.next" => PlayerCmd::Next,
        "playback.prev" => PlayerCmd::Previous,
        "playback.seek" if args["relative"] == true => PlayerCmd::SeekBy { by_ms: (value * 1000.0) as i64 },
        "playback.seek" => PlayerCmd::Seek { to_ms: (value.max(0.0) * 1000.0) as u64 },
        "playback.volume" => PlayerCmd::SetVolume(value.clamp(0.0, 100.0) as u8),
        _ => return None,
    })
}

/// Waits until the host has ended (its engine, the facade, is dropped on its loop thread before that
/// returns, and that writes the queue), and only then frees the profile lock. A new player cannot
/// take the profile in between.
pub fn wait_then_release(host: Host, lock: overlay::ProfileLock) -> chilpa_chiltuipa_tui_player::HostEnd {
    let end = host.wait();
    settle_settings();
    drop(lock);
    end
}

/// The facade's engine with the desktop's media controls, which live on the loop thread: what they
/// ask goes through `player`, the one path every command takes.
pub struct ProcessEngine {
    inner: FacadeEngine,
    media: Option<Media>,
    last: Option<Instant>,
    /// When the queue was last changed and not yet written down.
    unsaved: Option<Instant>,
}

impl ProcessEngine {
    pub fn new(inner: FacadeEngine) -> Self {
        Self::with(inner, media::start())
    }

    /// The same with the media controls a window had already.
    pub fn with(inner: FacadeEngine, media: Option<Media>) -> Self {
        ProcessEngine { inner, media, last: None, unsaved: None }
    }

    fn sync_media(&mut self) {
        let Some(media) = self.media.as_mut() else { return };
        let now = Instant::now();
        if self.last.is_some_and(|t| now.duration_since(t) < MEDIA_EVERY) {
            return;
        }
        self.last = Some(now);
        let api = self.inner.api();
        let n = api.now_playing();
        let playing = Playing {
            path: n.path.clone(), title: n.title.clone(), artist: n.artist.clone(), album: n.album.clone(),
            artwork: n.artwork_path.clone(), playing: n.playing, paused: n.paused, live: n.live,
            seconds: n.seconds.floor(), total: n.total_seconds.floor(),
            ..Playing::default()
        };
        let volume = f64::from(api.player_volume().percent) / 100.0;
        let mut asked = Vec::new();
        media.sync_with(&playing, volume, now, &mut |name, args| asked.push((name.to_string(), args.clone())));
        for (name, args) in asked {
            if let Some(cmd) = media_command(&name, &args) {
                let _ = self.inner.player(cmd);
            }
        }
    }
}

impl Engine for ProcessEngine {
    fn observe(&mut self) -> Observed { self.inner.observe() }
    fn player(&mut self, cmd: PlayerCmd) -> Result<(), EngineError> {
        self.inner.asked_now();
        self.inner.player(cmd)
    }
    fn queue(&mut self, cmd: QueueCmd) -> Result<(), EngineError> {
        self.unsaved = Some(Instant::now());
        self.inner.asked_now();
        self.inner.queue(cmd)
    }
    fn found(&mut self, act: &str, rows: Vec<chilpa_chiltuipa_remote::FoundCard>) -> Result<(), EngineError> {
        self.unsaved = Some(Instant::now());
        self.inner.asked_now();
        self.inner.found(act, rows)
    }
    fn save(&mut self) -> Result<(), EngineError> { self.inner.save() }
    fn library_rev(&mut self) -> u64 { self.inner.library_rev() }
    fn intern(&mut self, path: &str) -> Option<u64> { self.inner.intern(path) }
    fn text(&mut self, track: u64) -> Option<ObservedText> { self.inner.text(track) }
    fn tick(&mut self) {
        self.inner.tick();
        if self.unsaved.is_some_and(|t| t.elapsed() >= SAVE_AFTER) {
            self.unsaved = None;
            let _ = self.inner.save();
        }
        self.sync_media();
    }
    fn similar_artists(&mut self, artist: &str) -> Result<(Vec<String>, bool), EngineError> {
        self.inner.similar_artists(artist)
    }
    fn busy(&mut self) -> bool { self.inner.busy() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_shell_is_told_the_music_plays_on_only_when_the_host_started() {
        let said = std::cell::Cell::new(0);
        let started: Result<u8, HostError> = Ok(7);
        assert_eq!(release_when_started(started, || said.set(said.get() + 1)), Ok(7));
        assert_eq!(said.get(), 1, "it runs: the line is said");
        let failed: Result<u8, HostError> = Err(HostError::Thread(std::io::ErrorKind::WouldBlock));
        assert!(release_when_started(failed, || said.set(said.get() + 1)).is_err());
        assert_eq!(said.get(), 1, "it did not start: nothing is said");
    }

    #[test]
    fn the_start_waits_for_plugins_only_when_one_is_installed() {
        let root = std::env::temp_dir().join(format!("ct-plugins-installed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(!plugins_installed(&root), "no folder at all");
        std::fs::create_dir_all(root.join(".repositories")).unwrap();
        std::fs::create_dir_all(root.join("empty")).unwrap();
        assert!(!plugins_installed(&root), "a folder without a manifest is no plugin");
        std::fs::create_dir_all(root.join(".rollback-demo")).unwrap();
        assert!(plugins_installed(&root), "one that is put back at the start");
        std::fs::remove_dir_all(root.join(".rollback-demo")).unwrap();
        std::fs::write(root.join("empty/manifest.json"), "{}").unwrap();
        assert!(plugins_installed(&root));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn trim_heap_runs_without_panicking() {
        let _ = trim_heap();
    }

    #[test]
    fn the_desktops_commands_become_engine_commands() {
        assert_eq!(media_command("playback.toggle", &json!({})), Some(PlayerCmd::Toggle));
        assert_eq!(media_command("playback.seek", &json!({"relative": true, "value": -2.5})), Some(PlayerCmd::SeekBy { by_ms: -2500 }));
        assert_eq!(media_command("playback.seek", &json!({"value": 12.0})), Some(PlayerCmd::Seek { to_ms: 12_000 }));
        assert_eq!(media_command("playback.volume", &json!({"value": 40.0})), Some(PlayerCmd::SetVolume(40)));
        assert_eq!(media_command("list.down", &json!({})), None);
    }
}
