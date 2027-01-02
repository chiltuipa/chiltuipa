//! Starting and stopping the player from a window. No terminal code here, so that it can be tested
//! with real processes: [`start`] connects, or starts `chiltuipa player` and connects to it;
//! [`stop`] ends it.

use super::client::{RemotePlayer, Why};
use crate::startup_wait::Meanwhile;
use chilpa_chiltuipa_remote::local::{connect, Policy, SocketPaths, Stream as UnixStream, TransportError};
use chilpa_chiltuipa_remote::RefuseReason;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The limits of a start; [`Limits::DEFAULT`] is what the program uses.
#[derive(Clone, Copy)]
pub struct Limits {
    /// All the retries together.
    pub total: Duration,
    /// How long a held profile may stay held, with nobody answering, before it is a one-process window.
    pub held: Duration,
    /// Called once the player has welcomed this window, before any thread of the window's own runs (see
    /// [`RemotePlayer::connect_with`]); the window makes its own profile there.
    pub before_threads: fn() -> Result<(), String>,
    /// The version of Chilpa's library this window works with; a player that says another one, or none, is left alone
    /// (`Outcome::Library`) and the window's library is not opened. `None`: no check (the player's own start).
    pub library: Option<u32>,
    /// How long a player that was there may take the connection without a Welcome before it counts as silent.
    pub silent: Duration,
}

fn nothing() -> Result<(), String> {
    Ok(())
}

impl Limits {
    pub const DEFAULT: Limits = Limits { total: Duration::from_secs(15), held: Duration::from_secs(6), before_threads: nothing, library: None, silent: Duration::from_secs(5) };
}

/// How a start ended.
pub enum Outcome {
    /// Connected to a player, ours or one that was already there.
    Player(RemotePlayer),
    /// The profile is held, but nobody answers: a window of one process (or a hung player).
    Held,
    /// The player's own words (the library gate), to be shown as they are.
    Text(String),
    /// A player of another protocol version holds the socket.
    Refused(Refusal),
    /// A player that works with another version of the library holds the socket, or one that does not say.
    Library(OtherLibrary),
    /// A player that was there before this window took the connection and said nothing for 5 seconds: stopped, or its command
    /// loop is stuck. The window asks whether to end it (`silent_words`).
    Silent,
    /// The listener left while the player was starting; it was told to end.
    Left,
    /// Anything else, as a sentence.
    Failed(String),
}

/// What a player of another major version said when it turned this window away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub reason: RefuseReason,
    /// The protocol version the player speaks.
    pub protocol: chilpa_chiltuipa_remote::Version,
    /// The build of the player.
    pub build: String,
}

/// A player that works with another library version than this window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherLibrary {
    /// The library version the player said; `None`: it said none (a player from before it was said).
    pub player: Option<u32>,
    pub build: String,
}

/// The most of a child's words that are kept.
const TEXT_MAX: u64 = 4096;
/// One attempt to connect: short, so that a child that ended is noticed.
const ATTEMPT: Duration = Duration::from_millis(300);
/// How often a player that has not said it is ready is asked all the same. It keeps the unanswered connections of its
/// start and counts them as windows, of which it takes sixteen.
const ASK_AGAIN: Duration = Duration::from_secs(3);

/// Connects to the player of `paths`; nobody there: starts `exe player` and connects to it.
pub fn start(paths: &SocketPaths, exe: &Path, env: &[(&str, &Path)], build: &str, limits: Limits) -> Outcome {
    start_while(paths, exe, env, build, limits, None)
}

/// [`start`], with something to do while the player this start made is not ready: `meanwhile` is called again and
/// again, takes a moment each time, and says how to go on.
pub fn start_while(paths: &SocketPaths, exe: &Path, env: &[(&str, &Path)], build: &str, limits: Limits, mut meanwhile: Option<&mut dyn FnMut() -> Meanwhile>) -> Outcome {
    let mut begun = Instant::now();
    let mut asked = begun;
    // Nobody there: the first try is short, because what comes next is to start a player.
    let mut patience = if player_runs(paths) { Duration::from_secs(2) } else { ATTEMPT };
    let mut child: Option<Child> = None;
    let mut held_since: Option<Instant> = None;
    // Every attempt so far was a connection without a Welcome (the kernel takes the connection for a stopped player).
    let mut only_silence = true;
    loop {
        let mut left = false;
        if let (Some(look), Some(player)) = (meanwhile.as_mut(), child.as_mut()) {
            while !left && asked.elapsed() < ASK_AGAIN && !is_ready(player) && matches!(player.try_wait(), Ok(None)) {
                match look() {
                    Meanwhile::Go => {}
                    Meanwhile::InUse => (begun, asked) = (Instant::now(), Instant::now()),
                    Meanwhile::Leave => {
                        tell_to_end(player);
                        left = true;
                    }
                }
            }
        }
        if left {
            return finish(child, Outcome::Left);
        }
        asked = Instant::now();
        match RemotePlayer::connect_checked(paths, build, std::mem::replace(&mut patience, Duration::from_secs(2)), limits.before_threads, limits.library) {
            Ok(player) => {
                reap(child);
                return Outcome::Player(player);
            }
            Err(Why::Refused { reason, protocol, build }) => return finish(child, Outcome::Refused(Refusal { reason, protocol, build })),
            Err(Why::Library { player, build }) => return finish(child, Outcome::Library(OtherLibrary { player, build })),
            // A player that was running before this start and takes the connection but never says Welcome: not one this start is
            // waiting for (that one is allowed its time), so the user is asked. 5 seconds, as for a window that is open.
            Err(Why::Slow) if child.is_none() && only_silence && begun.elapsed() >= limits.silent => return Outcome::Silent,
            // Nobody yet, a slow start, or an old player that is just ending: go on.
            Err(Why::Slow) => {}
            Err(Why::NoPlayer | Why::Closed | Why::Shutdown { .. }) => only_silence = false,
            Err(other) => return finish(child, Outcome::Failed(other.text())),
        }
        if begun.elapsed() >= limits.total {
            // A start that nobody watches does not wait for the library, but says why.
            let user = crate::overlay::existing_library().and_then(|library| crate::library_user::held(&library));
            return finish(child, Outcome::Failed(user.map_or_else(|| "The player did not start in time".into(), |held| held.user().words())));
        }
        match child.as_mut().map(Child::try_wait) {
            None => match spawn(exe, env) {
                Ok(c) => child = Some(c),
                Err(why) => return Outcome::Failed(format!("The player could not be started: {why}")),
            },
            Some(Ok(None)) => std::thread::sleep(Duration::from_millis(50)),
            Some(Ok(Some(status))) => {
                let done = child.take();
                match status.code() {
                    // Somebody holds the profile. A player answers at the top of the loop; an old one
                    // that is just ending frees it soon; one that does not is a window of one process.
                    Some(super::process::EXIT_HELD) => {
                        if held_since.get_or_insert_with(Instant::now).elapsed() >= limits.held {
                            return Outcome::Held;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Some(1) => return Outcome::Text(words(done)),
                    _ => return Outcome::Failed(format!("The player ended at once ({status})")),
                }
            }
            Some(Err(why)) => return finish(child, Outcome::Failed(why.to_string())),
        }
    }
}

/// Whether a player that was started says it is ready: it lets go of the output it was given (`quiet_stdio`).
fn is_ready(player: &Child) -> bool {
    use std::os::fd::AsRawFd;
    let Some(out) = player.stdout.as_ref() else { return true };
    let mut look = libc::pollfd { fd: out.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd, and no waiting.
    unsafe { libc::poll(&mut look, 1, 0) > 0 && look.revents & libc::POLLHUP != 0 }
}

/// The stop a player answers in order. Only for a child that has not been waited for.
fn tell_to_end(player: &Child) {
    // SAFETY: the number is that of a child of ours that is not reaped, so nobody else has it.
    unsafe {
        libc::kill(player.id() as libc::pid_t, libc::SIGTERM);
    }
}

fn spawn(exe: &Path, env: &[(&str, &Path)]) -> std::io::Result<Child> {
    let mut command = Command::new(exe);
    command.arg("player").stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    // A window has settings of its own in XDG_CONFIG_HOME; the player takes the real ones.
    if let Some(real) = crate::overlay::real_config_base() {
        command.env("XDG_CONFIG_HOME", real);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS: no console. CREATE_NEW_PROCESS_GROUP. CREATE_BREAKAWAY_FROM_JOB:
        // Windows Terminal puts a tab in a job that would otherwise end the player with the window.
        const FLAGS: u32 = 0x0000_0008 | 0x0000_0200 | 0x0100_0000;
        command.creation_flags(FLAGS);
    }
    command.spawn()
}

/// What a child that ended said, bounded and without control characters (but newlines).
fn words(child: Option<Child>) -> String {
    let mut text = String::new();
    if let Some(mut out) = child.and_then(|mut c| c.stdout.take()) {
        let mut bytes = Vec::new();
        let _ = out.by_ref().take(TEXT_MAX).read_to_end(&mut bytes);
        text = String::from_utf8_lossy(&bytes).chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    }
    text.trim_end().to_string()
}

fn finish(child: Option<Child>, outcome: Outcome) -> Outcome {
    reap(child);
    outcome
}

/// A child still running is waited for by a thread of its own, so that it never stays a zombie.
fn reap(child: Option<Child>) {
    if let Some(mut c) = child {
        if !matches!(c.try_wait(), Ok(Some(_))) {
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        }
    }
}

/// What `stop` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    /// There was no player.
    Nobody,
    /// It saved and is gone.
    Gone,
    /// It was asked to and is still there after the time given.
    Still,
    /// It did not answer `Shutdown` in half of the time and was ended by SIGTERM to the process that holds its socket.
    Terminated,
    /// It did not answer to `Shutdown` or SIGTERM and was ended with SIGKILL (a stopped or stuck player: what it had saved is on disk).
    /// The socket is somebody else's or no process could be found.
    Failed(String),
    Killed,
}

/// The process on the other end of the socket (SO_PEERCRED), after the uid check. Linux only: the
/// other systems have other calls for it (and no `ucred`), so there it is an error and `stop` has
/// only the socket to go by.
#[cfg(target_os = "linux")]
pub fn peer_pid(paths: &SocketPaths) -> Result<i32, String> {
    let stream = connect(paths, Policy::current()).map_err(|e| format!("{e:?}"))?;
    if chilpa_chiltuipa_remote::unix::peer_uid(&stream).map_err(|e| e.to_string())? != unsafe { libc::geteuid() } {
        return Err("the socket belongs to another user".into());
    }
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: a valid socket and a buffer of the size given.
    let r = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if r != 0 || cred.pid <= 0 {
        return Err("the process behind the socket is not known".into());
    }
    Ok(cred.pid)
}

/// The process behind the socket is not known on this system.
#[cfg(not(target_os = "linux"))]
pub fn peer_pid(_paths: &SocketPaths) -> Result<i32, String> {
    Err("the process behind the socket cannot be found on this system".into())
}

/// The process on the other end of a connection, held by a pidfd: once it has ended, a signal goes nowhere, so a number that is
/// used again by another process is never hit. Never by name; only a process of this user.
pub struct Peer {
    #[cfg(target_os = "linux")]
    fd: std::os::fd::OwnedFd,
    pid: i32,
}

#[cfg(target_os = "linux")]
impl Peer {
    /// The process behind `stream`, if it is of the user `own_uid`.
    pub fn of_as(stream: &UnixStream, own_uid: u32) -> Result<Peer, String> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        if chilpa_chiltuipa_remote::unix::peer_uid(stream).map_err(|e| e.to_string())? != own_uid {
            return Err("the socket belongs to another user".into());
        }
        let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: a valid socket and a buffer of the size given.
        let r = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
        if r != 0 || cred.pid <= 0 {
            return Err("the process behind the socket is not known".into());
        }
        // SO_PEERPIDFD (Linux 6.5): the kernel hands over the process itself, so nothing can come in between.
        const SO_PEERPIDFD: libc::c_int = 77;
        let mut fd: libc::c_int = -1;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: a valid socket and an int to write into.
        let got = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, SO_PEERPIDFD, (&mut fd as *mut libc::c_int).cast(), &mut len) };
        if got == 0 && fd >= 0 {
            // SAFETY: the kernel gave this descriptor to us alone.
            return Ok(Peer { fd: unsafe { OwnedFd::from_raw_fd(fd) }, pid: cred.pid });
        }
        Peer::of_pid(cred.pid)
    }

    /// The process `pid`, held from now on; an error when it has ended already.
    pub fn of_pid(pid: i32) -> Result<Peer, String> {
        use std::os::fd::FromRawFd;
        // SAFETY: pidfd_open takes a number and flags and returns a descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd < 0 {
            return Err("the process behind the socket has ended".into());
        }
        // SAFETY: a descriptor that was just opened and is ours alone.
        Ok(Peer { fd: unsafe { std::os::fd::OwnedFd::from_raw_fd(fd as i32) }, pid })
    }

    /// Sends `signal` to the process itself. False when it has ended (nothing was signalled).
    pub fn signal(&self, signal: i32) -> bool {
        use std::os::fd::AsRawFd;
        // SAFETY: a pidfd of ours, a signal number, no siginfo, no flags.
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, self.fd.as_raw_fd(), signal, std::ptr::null::<libc::c_void>(), 0) == 0 }
    }

    /// Waits until the process has ended; false when it is still there after `wait`.
    pub fn wait_gone(&self, wait: Duration) -> bool {
        use std::os::fd::AsRawFd;
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let mut p = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            let n = unsafe { libc::poll(&mut p, 1, left.as_millis().min(i32::MAX as u128) as i32) };
            if n > 0 {
                return true;
            }
            if left.is_zero() {
                return false;
            }
        }
    }

    pub fn pid(&self) -> i32 {
        self.pid
    }
}

#[cfg(not(target_os = "linux"))]
impl Peer {
    pub fn of_as(_: &UnixStream, _: u32) -> Result<Peer, String> {
        Err("the process behind the socket cannot be found on this system".into())
    }
    pub fn of_pid(_: i32) -> Result<Peer, String> {
        Err("the process behind the socket cannot be found on this system".into())
    }
    pub fn signal(&self, _: i32) -> bool {
        false
    }
    pub fn wait_gone(&self, _: Duration) -> bool {
        false
    }
    pub fn pid(&self) -> i32 {
        self.pid
    }
}

/// How long the player gets after `Shutdown` before it is sent SIGTERM and SIGCONT, and after those before SIGKILL.
const TERM_AFTER: Duration = Duration::from_secs(2);
const KILL_AFTER: Duration = Duration::from_secs(5);

/// Ends the player and waits for it up to `wait`. It is sent `Shutdown` as the first message of a
/// connection, with no `Hello`: every version of the protocol takes that, so any version of this
/// window can end any version of the player, and the player always saves. Still there after 2 seconds (a quarter of
/// `wait` when that is less): SIGTERM, which it also answers by saving, and SIGCONT, so that a stopped one wakes up and
/// can save; still there 5 seconds after that (or at `wait`): SIGKILL. The process is the one behind the socket (the
/// kernel's word, same user, held by a pidfd); never one found by name.
pub fn stop(paths: &SocketPaths, _build: &str, wait: Duration) -> Stopped {
    let mut stream = match connect(paths, Policy::current()) {
        Ok(stream) => stream,
        Err(TransportError::NoPlayer) => return Stopped::Nobody,
        Err(other) => return Stopped::Failed(format!("{other:?}")),
    };
    // Found before anything is sent: the process that answers on the socket now is the one that is ended.
    #[cfg(unix)]
    let peer = Peer::of_as(&stream, unsafe { libc::geteuid() });
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let sent = chilpa_chiltuipa_remote::write_frame(&mut stream, &chilpa_chiltuipa_remote::Message::Shutdown { save: true }).is_ok();
    drop(stream);
    let term_at = TERM_AFTER.min(wait / 4);
    if sent && wait_gone(paths, term_at) {
        return Stopped::Gone;
    }
    #[cfg(unix)]
    match peer {
        Ok(peer) => {
            if !peer.signal(libc::SIGTERM) {
                return if wait_gone(paths, Duration::from_secs(1)) { Stopped::Gone } else { Stopped::Failed("it could not be ended".into()) };
            }
            // A stopped process takes the pending SIGTERM only when it goes on.
            peer.signal(libc::SIGCONT);
            let kill_at = (term_at + KILL_AFTER).min(wait).max(term_at);
            if peer.wait_gone(kill_at - term_at) {
                return Stopped::Terminated;
            }
            peer.signal(libc::SIGKILL);
            if peer.wait_gone(Duration::from_secs(2)) { Stopped::Killed } else { Stopped::Still }
        }
        // Gone while we looked: it was just slow.
        Err(_) if !player_runs(paths) => Stopped::Gone,
        Err(why) => if sent { Stopped::Still } else { Stopped::Failed(why) },
    }
    #[cfg(not(unix))]
    if wait_gone(paths, wait.saturating_sub(term_at)) { Stopped::Gone } else { Stopped::Still }
}

/// Waits up to `grace` for a player already asked to shut down to leave; if it is still there,
/// escalates through [`stop`] (Shutdown, SIGTERM with SIGCONT, SIGKILL) with the rest of `total`.
pub fn ensure_gone(paths: &SocketPaths, build: &str, grace: Duration, total: Duration) -> Stopped {
    let grace = grace.min(total);
    if wait_gone(paths, grace) {
        return Stopped::Gone;
    }
    stop(paths, build, total.saturating_sub(grace))
}

/// Waits until nobody answers on the socket; false when the player is still there after `wait`.
pub fn wait_gone(paths: &SocketPaths, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if connect(paths, Policy::current()).is_err() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Whether a player answers on the socket (it is not asked anything).
pub fn player_runs(paths: &SocketPaths) -> bool {
    connect(paths, Policy::current()).is_ok()
}

/// The profile of the player of this program.
pub fn paths() -> Result<SocketPaths, String> {
    SocketPaths::from_env(super::process::PROFILE).map_err(|why| crate::lang::t_args("chiltuipa: no socket: {}", &[&why.to_string()]))
}

/// The program that is started as a player: this one; a development run (CHILPA_DEV=1) may name another in CHILTUIPA_PLAYER_EXE for a test.
pub fn own_exe() -> Result<std::path::PathBuf, String> {
    if std::env::var_os("CHILPA_DEV").is_some_and(|v| v == "1") {
        if let Some(exe) = std::env::var_os("CHILTUIPA_PLAYER_EXE") {
            return Ok(exe.into());
        }
    }
    std::env::current_exe().map_err(|why| crate::lang::t_args("chiltuipa: {}", &[&why.to_string()]))
}

/// [`start`] with this program, as the window asks for it: the answer is a player or one sentence.
pub fn again() -> Result<RemotePlayer, String> {
    let exe = own_exe()?;
    match start(&paths()?, &exe, &[], &super::identity().0, Limits::DEFAULT) {
        Outcome::Player(p) => Ok(p),
        other => Err(sentence(other)),
    }
}

/// `:restart`: saves and ends the player that runs, starts this program's own. The new one has the queue and the place; whether it plays is the window's to say.
pub fn restart() -> Result<RemotePlayer, String> {
    let exe = own_exe()?;
    match replace(&paths()?, &exe, &[], &super::identity().0, Limits::DEFAULT) {
        Outcome::Player(p) => Ok(p),
        other => Err(sentence(other)),
    }
}

/// The text of an outcome that is not a player.
pub fn sentence(outcome: Outcome) -> String {
    match outcome {
        Outcome::Player(_) | Outcome::Left => String::new(),
        Outcome::Held => crate::overlay::already_running(),
        Outcome::Text(text) => text,
        // Full is no fault of a version: the player is fine and says so.
        Outcome::Refused(Refusal { reason: RefuseReason::Busy, .. }) => crate::lang::t("The player has no place for another window now; close one or try again in a moment"),
        Outcome::Refused(_) => refused(),
        Outcome::Silent => silent(),
        Outcome::Library(_) => crate::lang::t("A player that works with another version of the library is running. chiltuipa player --stop ends it."),
        Outcome::Failed(why) => crate::lang::t_args("chiltuipa: {}", &[&why.to_string()]),
    }
}

/// A player of another version holds the socket.
pub fn refused() -> String {
    crate::lang::t("A player of another version of chiltuipa is running. chiltuipa player --stop ends it.")
}
/// After the window has gone and music plays on.
pub fn plays_on() -> String {
    if chilpa_chiltuipa_media::ends_with_login() {
        return crate::lang::t("chiltuipa is still running in the background and ends when you log out. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.");
    }
    crate::lang::t("chiltuipa is still running in the background. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.")
}
/// After the window has gone and the music is paused.
pub fn paused_waits() -> String {
    if chilpa_chiltuipa_media::ends_with_login() {
        return crate::lang::t("chiltuipa is still running in the background, paused, and ends when you log out. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.");
    }
    crate::lang::t("chiltuipa is still running in the background, paused. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.")
}
/// The same when nothing plays at that moment.
pub fn stays() -> String {
    if chilpa_chiltuipa_media::ends_with_login() {
        return crate::lang::t("chiltuipa is still running in the background and ends when you log out. Nothing is playing. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.");
    }
    crate::lang::t("chiltuipa is still running in the background. Nothing is playing. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.")
}
/// The same when nothing plays and the player stays to read a music server to its end.
pub fn reads_on() -> String {
    if chilpa_chiltuipa_media::ends_with_login() {
        return crate::lang::t("chiltuipa is still reading your music server in the background. It ends by itself half an hour after that, or when you log out. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.");
    }
    crate::lang::t("chiltuipa is still reading your music server in the background. It ends by itself half an hour after that. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.")
}
/// The question for a player that does not answer, in the window and on the plain terminal.
pub fn silent() -> String {
    crate::lang::t("The player does not answer. End it and start it again? The queue and the place come back from the last save, and nothing plays by itself. [y/N]")
}
/// A window of the player does not choose the output at its start.
pub fn no_output() -> String {
    crate::lang::t("chiltuipa: --output cannot be used with music that plays in the background: the player has its own output.")
}
/// The first words of a window of the player.
pub fn connected() -> String {
    crate::lang::t("Connected to the player in the background; :q closes this window, :qa ends it")
}
pub fn nothing_playing() -> String {
    crate::lang::t("Nothing is playing in the background.")
}

fn plain_text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() && !crate::ui::is_format(*c)).collect()
}

fn clock(ms: u64) -> String {
    let total = ms / 1000;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

/// Formats the running player's state one field per line, stripping control characters from every tag.
pub fn format_status(model: &chilpa_chiltuipa_remote::state::Model, position_ms: u64) -> String {
    use chilpa_chiltuipa_remote::state::Mode;
    let state = match model.transport.mode {
        Mode::Playing => crate::lang::t("Playing"),
        Mode::Paused => crate::lang::t("Paused"),
        Mode::Stopped => crate::lang::t("Stopped"),
    };
    let mut lines = vec![crate::lang::t_args("State: {}", &[&state])];
    let station = plain_text(&model.sound.station_name);
    let now = model.now_playing.as_ref();
    let title = now.map(|n| plain_text(&n.title)).unwrap_or_default();
    let artist = now.map(|n| plain_text(&n.artist)).unwrap_or_default();
    let album = now.map(|n| plain_text(&n.album)).unwrap_or_default();
    if model.sound.live && !station.is_empty() {
        lines.push(crate::lang::t_args("Station: {}", &[&station]));
        if !title.is_empty() && title != station {
            lines.push(crate::lang::t_args("Title: {}", &[&title]));
        }
    } else if !title.is_empty() {
        lines.push(crate::lang::t_args("Title: {}", &[&title]));
    }
    if !artist.is_empty() {
        lines.push(crate::lang::t_args("Artist: {}", &[&artist]));
    }
    if !album.is_empty() {
        lines.push(crate::lang::t_args("Album: {}", &[&album]));
    }
    if model.transport.mode != Mode::Stopped {
        let pos = clock(position_ms);
        let dur = now.map_or(0, |n| n.duration_ms);
        if model.sound.live || dur == 0 {
            lines.push(crate::lang::t_args("Position: {}", &[&pos]));
        } else {
            let total = clock(dur);
            lines.push(crate::lang::t_args("Position: {} / {}", &[&pos, &total]));
        }
    }
    if model.sound.muted {
        lines.push(crate::lang::t("Volume: Muted"));
    } else {
        lines.push(crate::lang::t_args("Volume: {}%", &[&model.volume.to_string()]));
    }
    lines.push(crate::lang::t_args("Queue: {}", &[&model.queue.len().to_string()]));
    lines.join("\n")
}

/// `chiltuipa player --status`: finds the running player without counting as a window and prints its state.
pub fn status(paths: &SocketPaths, build: &str) -> (String, i32) {
    match RemotePlayer::connect_as(paths, build, Duration::from_secs(3), chilpa_chiltuipa_remote::ClientKind::Cli, || Ok(()), None) {
        Ok(player) => {
            let text = format_status(&player.model(), player.position());
            (text, 0)
        }
        Err(Why::NoPlayer) => (nothing_playing(), 1),
        Err(other) => (other.text(), 1),
    }
}

/// What the plain terminal says before it asks about a player of another major version.
pub fn refusal_words(refusal: &Refusal, ours: &(String, chilpa_chiltuipa_remote::Version)) -> String {
    format!(
        "A player of another version of chiltuipa is running: version {} (protocol {}.{}); this program is version {} (protocol {}.{}).\n\
         They cannot talk to each other. Ending the player saves its queue and its place; the music stops, and the new player has them when you start it.\n\
         End it and start this one? [y/N] ",
        refusal.build, refusal.protocol.major, refusal.protocol.minor, ours.0, ours.1.major, ours.1.minor
    )
}

/// What the plain terminal says before it asks about a player that works with another version of the library.
pub fn library_words(other: &OtherLibrary, own: u32) -> String {
    let theirs = match other.player {
        Some(number) => crate::lang::t_args("works with library version {}", &[&number.to_string()]),
        None => crate::lang::t("does not say which library version it works with"),
    };
    crate::lang::t_args(
        "A player of build {} is running; it {}. This program works with version {}. Two programs of different library versions must not use one library, so the library is left alone while that player runs.\nEnding the player saves its queue and its place; the music stops, and the new player has them when you start it.\nEnd it and go on? [y/N] ",
        &[&other.build, &theirs, &own.to_string()],
    )
}

/// What `chiltuipa --upgrade-library` says when a player runs: the library is not upgraded under it.
pub fn upgrade_words() -> String {
    crate::lang::t("A player is running in the background and has the library open. The library is not upgraded beside it.\nEnding the player saves its queue and its place; the music stops.\nEnd it and go on? [y/N] ")
}

/// Reads the answer: only a line that begins with y or Y is yes. Nothing, an error or end of input is no.
pub fn confirm(input: &mut impl std::io::BufRead) -> bool {
    let mut line = String::new();
    input.read_line(&mut line).is_ok() && matches!(line.trim_start().chars().next(), Some('y' | 'Y'))
}

/// The answer was yes: the old player is ended (it saves) and this program's own is started.
pub fn replace(paths: &SocketPaths, exe: &Path, env: &[(&str, &Path)], build: &str, limits: Limits) -> Outcome {
    match stop(paths, build, Duration::from_secs(8)) {
        Stopped::Nobody | Stopped::Gone | Stopped::Terminated | Stopped::Killed => start(paths, exe, env, build, limits),
        Stopped::Still => Outcome::Failed("The player of the other version did not end in time".into()),
        Stopped::Failed(why) => Outcome::Failed(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_strips_control_characters_from_tags() {
        use chilpa_chiltuipa_remote::state::{Mode, NowPlaying, State, Transport};
        let mut model = State::new(1).model().clone();
        model.transport = Transport { mode: Mode::Playing, position_ms: 65_000, rate_milli: 1000 };
        model.volume = 75;
        model.now_playing = Some(NowPlaying {
            item: chilpa_chiltuipa_remote::state::ItemId(1),
            title: "Song\x1b]0;evil\x07".into(),
            artist: "Art\nist".into(),
            album: "Alb\r\u{202e}um".into(),
            duration_ms: 185_000,
        });
        let text = format_status(&model, 65_000);
        assert!(!text.chars().any(|c| c != '\n' && c.is_control()), "{text:?}");
        assert!(!text.contains('\u{202e}'), "{text:?}");
        assert!(text.contains("State: Playing"), "{text}");
        assert!(text.contains("Title: Song]0;evil"), "{text}");
        assert!(text.contains("Position: 1:05 / 3:05"), "{text}");
        assert!(text.contains("Volume: 75%"), "{text}");
    }

    #[test]
    fn a_player_that_is_full_says_so_and_does_not_blame_a_version() {
        let refusal = |reason| Outcome::Refused(Refusal { reason, protocol: chilpa_chiltuipa_remote::CURRENT, build: "x".into() });
        let full = sentence(refusal(RefuseReason::Busy));
        assert!(full.contains("no place") && !full.contains("--stop") && !full.contains("another version"), "{full}");
        assert_eq!(sentence(refusal(RefuseReason::Protocol)), refused(), "a version that does not fit still says that");
    }

    #[test]
    fn only_a_line_that_begins_with_y_is_yes() {
        for (text, yes) in [("y\n", true), ("Y\n", true), ("  yes\n", true), ("\n", false), ("n\n", false), ("no\n", false), ("", false), ("maybe\n", false)] {
            assert_eq!(confirm(&mut text.as_bytes()), yes, "{text:?}");
        }
        struct Broken;
        impl std::io::Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("no"))
            }
        }
        assert!(!confirm(&mut std::io::BufReader::new(Broken)), "an error is no");
    }

    #[test]
    fn the_question_names_both_versions_and_has_no_control_characters() {
        let refusal = Refusal { reason: RefuseReason::Protocol, protocol: chilpa_chiltuipa_remote::Version { major: 2, minor: 1 }, build: "9.0.0".into() };
        let words = refusal_words(&refusal, &("1.0.0".to_string(), chilpa_chiltuipa_remote::Version { major: 1, minor: 0 }));
        for part in ["9.0.0", "2.1", "1.0.0", "1.0", "[y/N]"] {
            assert!(words.contains(part), "{part} in {words}");
        }
        assert!(words.chars().all(|c| c == '\n' || !c.is_control()));
    }
}
