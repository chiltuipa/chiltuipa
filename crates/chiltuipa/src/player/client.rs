//! The window as a client of the player process ([#38](https://github.com/chiltuipa/chiltuipa/issues/38)).
//!
//! [`RemotePlayer`] says `Hello`, subscribes, keeps a copy of the player's state (a snapshot, then
//! the changes) and sends commands. The window's thread never waits for the socket after
//! [`RemotePlayer::connect`]: one thread reads and applies, one writes from a bounded queue, and
//! everything the window asks for is a short look at what they left (`model`, `rev`, `position`,
//! `waiting`, `answers`, `state`). A cut line, a `Shutdown` or a frame that cannot be read is
//! [`State::Lost`], never a panic. Dropping it closes the stream and joins both threads within a
//! second without waiting for either.

// Windows has no player process: only what a window needs to say that is compiled there.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]
use std::collections::{HashMap, HashSet, VecDeque};
#[cfg(any(unix, windows))]
use chilpa_chiltuipa_remote::local::Stream as UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chilpa_chiltuipa_remote::convert::update_from_wire;
use chilpa_chiltuipa_remote::frame::{encode_frame, read_frame, MAX_FRAME, MAX_LIST, MAX_STRING};
use chilpa_chiltuipa_remote::mirror::Mirror;
use chilpa_chiltuipa_remote::state::{Mode, Model};
#[cfg(any(unix, windows))]
use chilpa_chiltuipa_remote::local::{connect_retry, Policy, SocketPaths, TransportError};
use chilpa_chiltuipa_remote::{ClientKind, Cmd, CmdResult, Code, Message, RefuseReason, Topic};

/// Frames waiting for the writer thread; more is refused.
pub const OUTBOX: usize = 64;
/// Answers kept for the window to read; older ones are dropped.
const ANSWERS_KEPT: usize = 64;
/// Room kept in a frame for the envelope around the track list.
const FRAME_SLACK: usize = 1024;
/// How long [`RemotePlayer`] waits for its threads when it is dropped.
const JOIN: Duration = Duration::from_secs(1);
/// How often a connected window asks the player whether it is alive.
pub const PING_EVERY: Duration = Duration::from_secs(2);
/// A ping that stands unanswered this long, counted in time the window itself ran, is "The player does not answer".
pub const SILENT_AFTER: Duration = Duration::from_secs(5);
/// A step of the pinger that comes later than this after the one before means the window itself was not running (Ctrl+Z, sleep).
const OWN_GAP: Duration = Duration::from_secs(1);
/// How often the pinger looks at the clock.
const PINGER_STEP: Duration = Duration::from_millis(250);

/// What a window knows of the player's pulse: since when a ping has stood unanswered, counted only in time the window ran.
/// A pure state machine so that it can be tried with the clock given.
#[derive(Debug, Clone)]
pub struct Watch {
    /// When the oldest ping that has no `Pong` yet was sent.
    asked: Option<Instant>,
    last_step: Instant,
    last_ping: Option<Instant>,
    n: u64,
}

impl Watch {
    pub fn new(now: Instant) -> Watch {
        Watch { asked: None, last_step: now, last_ping: None, n: 0 }
    }

    /// One look at the clock: the number of a ping to send now, if it is time, and whether the player is silent (a ping
    /// has stood unanswered for [`SILENT_AFTER`]). After a gap of the window's own (a step far later than the one before)
    /// the count starts again and a ping goes first, so a player is never blamed for time the window slept through.
    pub fn step(&mut self, now: Instant) -> (Option<u64>, bool) {
        if now.saturating_duration_since(self.last_step) > OWN_GAP {
            self.asked = None;
            self.last_ping = None;
        }
        self.last_step = now;
        let ping = if self.last_ping.is_none_or(|t| now.saturating_duration_since(t) >= PING_EVERY) {
            self.last_ping = Some(now);
            self.asked.get_or_insert(now);
            self.n += 1;
            Some(self.n)
        } else {
            None
        };
        (ping, self.asked.is_some_and(|t| now.saturating_duration_since(t) >= SILENT_AFTER))
    }

    /// A `Pong` came (any number: the command loop answers in order).
    pub fn pong(&mut self) {
        self.asked = None;
    }
}

/// Why the player is not there (any more).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// No socket, or one that nobody listens on.
    NoPlayer,
    /// The socket could not be used (not ours, wrong folder, path too long).
    #[cfg(unix)]
    Transport(TransportError),
    /// The player turned this window away; it says which version and build it is.
    Refused { reason: RefuseReason, protocol: chilpa_chiltuipa_remote::Version, build: String },
    /// The player said `Shutdown` (`save`: it saved the queue first).
    Shutdown { save: bool },
    /// The player works with another version of Chilpa's library than this window (or does not say which): the window does not
    /// open the library beside it.
    Library { player: Option<u32>, build: String },
    /// The line was cut.
    Closed,
    /// The player sent something that is not the protocol.
    Garbled,
    /// No complete snapshot within the time given.
    Slow,
}

impl Why {
    /// The text, in the language of the window.
    pub fn text(&self) -> String {
        match self {
            Why::NoPlayer => chilpa_i18n::t("The player is not running"),
            #[cfg(unix)]
            Why::Transport(_) => chilpa_i18n::t("The player's socket cannot be used"),
            Why::Refused { .. } => chilpa_i18n::t("The player does not accept this window"),
            Why::Shutdown { .. } => chilpa_i18n::t("The player has stopped"),
            Why::Closed => chilpa_i18n::t("The connection to the player was lost"),
            Why::Library { .. } => chilpa_i18n::t("The player works with another version of the library"),
            Why::Garbled => chilpa_i18n::t("The player sent something this window does not understand"),
            Why::Slow => chilpa_i18n::t("The player does not answer"),
        }
    }
}

/// Whether the player is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Connected,
    Lost(Why),
}

/// Why a command was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Too many commands are waiting; nothing was sent.
    Full,
    /// The player is gone.
    Lost,
    /// The command breaks a limit of the protocol; nothing was sent.
    Invalid,
}

impl Refused {
    pub fn text(&self) -> String {
        match self {
            Refused::Full => chilpa_i18n::t("Too many commands are waiting for the player"),
            Refused::Lost => chilpa_i18n::t("The player has stopped"),
            Refused::Invalid => chilpa_i18n::t("The player cannot take that"),
        }
    }
}

/// One failed command, as the window shows it: a short sentence (`msgid`), then the player's
/// arguments with control characters taken out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: Code,
    pub args: Vec<String>,
}

/// The sentence of a code, in the language of the window. An unknown code has one too.
pub fn code_text(code: Code) -> String {
    match code {
        Code::Unsupported => chilpa_i18n::t("The player cannot do that yet"),
        Code::BadRequest => chilpa_i18n::t("The player did not accept that"),
        Code::NotFound => chilpa_i18n::t("The player does not have that"),
        Code::Busy => chilpa_i18n::t("The player is busy, try again"),
        Code::RateLimited => chilpa_i18n::t("Too many commands at once, try again"),
        Code::Internal => chilpa_i18n::t("The player could not do that"),
        Code::Other => chilpa_i18n::t("The player answered with something this version does not know"),
    }
}

/// What [`RemotePlayer::play`] could not do as asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Played {
    /// Entries before the start that did not fit in the queue and were left out.
    pub dropped_before: usize,
    /// References that are longer than the protocol allows and were left out.
    pub too_long: usize,
}

impl Played {
    /// One line for the window, if something was left out; 
    pub fn note(&self) -> Option<String> {
        if self.dropped_before == 0 && self.too_long == 0 {
            return None;
        }
        let n = self.dropped_before + self.too_long;
        Some(chilpa_i18n::t("{} tracks could not be sent to the player").replace("{}", &n.to_string()))
    }
}

struct Inner {
    model: Arc<Model>,
    /// When the position of the model was true.
    anchor: Instant,
    state: State,
    pending: HashSet<u64>,
    answers: VecDeque<Failure>,
    page_reqs: HashSet<u64>,
    pages: HashMap<u64, (bool, Vec<String>)>,
    page_answers: HashMap<u64, std::result::Result<(bool, Vec<String>), Code>>,
}

struct WipedFrame(Vec<u8>);

impl Drop for WipedFrame {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

struct Outbox {
    frames: VecDeque<(WipedFrame, Option<u64>)>,
    closed: bool,
}

struct Shared {
    inner: Mutex<Inner>,
    rev: AtomicU64,
    rev_lock: Mutex<()>,
    rev_wake: Condvar,
    out: Mutex<Outbox>,
    wake: Condvar,
    next_req: AtomicU64,
    stop: AtomicBool,
    /// The player has not answered a `Ping` for [`SILENT_AFTER`] of the window's own time (not a lost connection).
    silent: AtomicBool,
    watch: Mutex<Watch>,
    /// Result of an in-flight `EndIfIdle` check: `(req, Option<should_end>)`.
    leave: Mutex<Option<(u64, Option<bool>)>>,
    leave_wake: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn bump(&self) {
        let _guard = lock(&self.rev_lock);
        self.rev.fetch_add(1, Ordering::Release);
        self.rev_wake.notify_all();
    }

    /// The first loss counts; later ones change nothing.
    fn lose(&self, why: Why) {
        let ended = matches!(why, Why::Shutdown { .. });
        {
            let mut g = lock(&self.inner);
            if matches!(g.state, State::Lost(_)) {
                return;
            }
            g.state = State::Lost(why);
            g.pending.clear();
            g.page_reqs.clear();
            g.pages.clear();
            g.page_answers.clear();
        }
        {
            let mut lv = lock(&self.leave);
            if let Some((_, ref mut done @ None)) = *lv {
                *done = Some(ended);
                self.leave_wake.notify_all();
            }
        }
        self.bump();
        self.close_out();
    }

    fn close_out(&self) {
        let mut o = lock(&self.out);
        o.closed = true;
        o.frames.clear();
        self.wake.notify_all();
    }
}

/// The player, seen from a window.
#[cfg(unix)]
pub struct RemotePlayer {
    shared: Arc<Shared>,
    stream: UnixStream,
    threads: Vec<JoinHandle<()>>,
    /// The player's own build, from `Welcome`.
    build: String,
}

#[cfg(unix)]
impl RemotePlayer {
    /// Connects to the player of this profile, says `Hello` and takes the first complete snapshot,
    /// all within `wait`. The one call that may block.
    pub fn connect(paths: &SocketPaths, build: &str, wait: Duration) -> Result<RemotePlayer, Why> {
        RemotePlayer::connect_with(paths, build, wait, || Ok(()))
    }

    /// [`RemotePlayer::connect`], with `before_threads` called once the player has welcomed this window and the first
    /// snapshot is in, and before the reader and the writer thread exist: the one moment to change the process's
    /// environment while no other thread of ours runs. An error closes the connection (`Why::Closed`).
    pub fn connect_with(paths: &SocketPaths, build: &str, wait: Duration, before_threads: fn() -> Result<(), String>) -> Result<RemotePlayer, Why> {
        RemotePlayer::connect_checked(paths, build, wait, before_threads, None)
    }

    /// [`RemotePlayer::connect_with`], and with `library` the version of Chilpa's library this window works with: a player that
    /// says another one, or none, is left (`Why::Library`) before the snapshot is read and before `before_threads`.
    pub fn connect_checked(paths: &SocketPaths, build: &str, wait: Duration, before_threads: fn() -> Result<(), String>, library: Option<u32>) -> Result<RemotePlayer, Why> {
        RemotePlayer::connect_as(paths, build, wait, ClientKind::Window, before_threads, library)
    }

    /// Connects to the player as `kind` (`ClientKind::Window` or `ClientKind::Cli`).
    pub fn connect_as(paths: &SocketPaths, build: &str, wait: Duration, kind: ClientKind, before_threads: fn() -> Result<(), String>, library: Option<u32>) -> Result<RemotePlayer, Why> {
        let end = Instant::now() + wait;
        let mut stream = connect_retry(paths, Policy::current(), wait, || {}).map_err(|e| match e {
            TransportError::NoPlayer => Why::NoPlayer,
            e => Why::Transport(e),
        })?;
        let left = || end.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        stream.set_write_timeout(Some(left())).map_err(|_| Why::Closed)?;
        let hello = Message::Hello { protocol: super::identity().1, build: build.to_owned(), client: kind };
        send_now(&mut stream, &hello)?;
        let (run, player_build) = loop {
            match next(&mut stream, left(), end)? {
                Message::Welcome { library: theirs, build, .. } if library.is_some() && theirs != library => {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    return Err(Why::Library { player: theirs, build });
                }
                Message::Welcome { player_run, build, .. } => break (player_run, build),
                Message::Refused { reason, player_protocol, player_build } => return Err(Why::Refused { reason, protocol: player_protocol, build: player_build }),
                Message::Shutdown { save } => return Err(Why::Shutdown { save }),
                _ => {}
            }
        };
        let subscribe = Message::Subscribe { topics: vec![Topic::Playback, Topic::Queue, Topic::Library] };
        send_now(&mut stream, &subscribe)?;
        let mut mirror = Mirror::new();
        while mirror.needs_snapshot() || mirror.is_loading() {
            match next(&mut stream, left(), end)? {
                Message::Shutdown { save } => return Err(Why::Shutdown { save }),
                m => {
                    if let Some(u) = update_from_wire(&m, run).map_err(|_| Why::Garbled)? {
                        // A change before the first snapshot is the player's order; skip it.
                        let _ = mirror.apply(u);
                    }
                }
            }
        }
        let model = mirror.model().map(|m| Arc::new(m.clone())).ok_or(Why::Garbled)?;
        if before_threads().is_err() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            return Err(Why::Closed);
        }
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                model,
                anchor: Instant::now(),
                state: State::Connected,
                pending: HashSet::new(),
                answers: VecDeque::new(),
                page_reqs: HashSet::new(),
                pages: HashMap::new(),
                page_answers: HashMap::new(),
            }),
            rev: AtomicU64::new(1),
            rev_lock: Mutex::new(()),
            rev_wake: Condvar::new(),
            out: Mutex::new(Outbox { frames: VecDeque::new(), closed: false }),
            wake: Condvar::new(),
            next_req: AtomicU64::new(1),
            stop: AtomicBool::new(false),
            silent: AtomicBool::new(false),
            watch: Mutex::new(Watch::new(Instant::now())),
            leave: Mutex::new(None),
            leave_wake: Condvar::new(),
        });
        stream.set_read_timeout(None).map_err(|_| Why::Closed)?;
        stream.set_write_timeout(Some(Duration::from_secs(10))).map_err(|_| Why::Closed)?;
        let read_half = stream.try_clone().map_err(|_| Why::Closed)?;
        let write_half = stream.try_clone().map_err(|_| Why::Closed)?;
        let reader = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new().name("player-read".into()).spawn(move || read_loop(read_half, mirror, run, shared))
        };
        let writer = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new().name("player-write".into()).spawn(move || write_loop(write_half, shared))
        };
        match (reader, writer) {
            (Ok(r), Ok(w)) => {
                let mut threads = vec![r, w];
                let ping_shared = Arc::clone(&shared);
                threads.extend(std::thread::Builder::new().name("player-ping".into()).spawn(move || ping_loop(ping_shared)));
                Ok(RemotePlayer { shared, stream, threads, build: player_build })
            }
            (r, w) => {
                shared.stop.store(true, Ordering::Release);
                shared.close_out();
                let _ = stream.shutdown(std::net::Shutdown::Both);
                for h in [r, w].into_iter().flatten() {
                    let _ = h.join();
                }
                Err(Why::Closed)
            }
        }
    }

    /// The build of the player this window is connected to (it may not be this window's own).
    pub fn build(&self) -> &str {
        &self.build
    }

    /// The player's state as the last complete snapshot and the changes after it.
    pub fn model(&self) -> Arc<Model> {
        Arc::clone(&lock(&self.shared.inner).model)
    }

    /// Goes up whenever the model, the answers or the state changed. One atomic read.
    pub fn rev(&self) -> u64 {
        self.shared.rev.load(Ordering::Acquire)
    }

    /// Where the music is now, in milliseconds: the anchor plus the time since it came, at the
    /// player's rate, while playing; never past the length of the track.
    pub fn position(&self) -> u64 {
        let g = lock(&self.shared.inner);
        let m = &g.model;
        let t = m.transport;
        let mut at = t.position_ms;
        if t.mode == Mode::Playing && matches!(g.state, State::Connected) {
            let ms = u64::try_from(g.anchor.elapsed().as_millis()).unwrap_or(u64::MAX);
            at = at.saturating_add(ms.saturating_mul(u64::from(t.rate_milli)) / 1000);
        }
        match &m.now_playing {
            Some(n) if n.duration_ms > 0 => at.min(n.duration_ms),
            _ => at,
        }
    }

    /// The connection is up but the player has not answered a ping for 5 seconds of the window's own time: its command
    /// loop is stuck, or the whole process is stopped. A later `Pong` makes this false again by itself.
    pub fn silent(&self) -> bool {
        self.shared.silent.load(Ordering::Acquire)
    }

    pub fn state(&self) -> State {
        lock(&self.shared.inner).state.clone()
    }

    /// How many commands have no answer yet: the window ticks fast while this is above zero.
    pub fn waiting(&self) -> usize {
        lock(&self.shared.inner).pending.len()
    }

    /// The failures that came since the last call, oldest first. A `Stale` answer is not one (the
    /// newer state is already on screen). Each is a code and arguments; see [`Self::sentences`].
    pub fn answers(&self) -> Vec<Failure> {
        let mut g = lock(&self.shared.inner);
        g.answers.drain(..).collect()
    }

    /// [`Self::answers`] as short sentences; 
    pub fn sentences(&self) -> Vec<String> {
        self.answers().into_iter().map(|f| code_text(f.code)).collect()
    }

    /// Sends one command. Refused at once, with nothing sent, when the queue of frames is full,
    /// the player is gone or the command breaks a limit.
    pub fn send(&self, cmd: Cmd) -> Result<(), Refused> {
        self.send_all(vec![cmd])
    }

    /// Several commands of one user action: all queued in this order, or none.
    pub fn send_all(&self, cmds: Vec<Cmd>) -> Result<(), Refused> {
        self.send_batch(cmds, false).map(|_| ())
    }

    /// Sends one or more commands of one user action, returning the first request id on success.
    pub fn send_tracked(&self, cmds: Vec<Cmd>) -> Result<u64, Refused> {
        self.send_batch(cmds, false)
    }

    /// Sends one query command whose answer arrives as a `Message::Page` + `Message::Done`.
    /// Returns the request id used to poll [`Self::take_page`].
    pub fn send_query(&self, cmd: Cmd) -> Result<u64, Refused> {
        self.send_batch(vec![cmd], true)
    }

    /// Takes the completed page answer for `req` (`Ok((loading, rows))` or `Err(code)`).
    pub fn take_page(&self, req: u64) -> Option<std::result::Result<(bool, Vec<String>), Code>> {
        lock(&self.shared.inner).page_answers.remove(&req)
    }

    fn send_batch(&self, cmds: Vec<Cmd>, is_page: bool) -> Result<u64, Refused> {
        let mut frames = Vec::with_capacity(cmds.len());
        let first = self.shared.next_req.fetch_add(cmds.len() as u64, Ordering::Relaxed);
        for (i, cmd) in cmds.into_iter().enumerate() {
            let req = first + i as u64;
            let bytes = encode_frame(&Message::Command { req, cmd }).map_err(|_| Refused::Invalid)?;
            frames.push((WipedFrame(bytes), Some(req)));
        }
        let mut inner = lock(&self.shared.inner);
        if matches!(inner.state, State::Lost(_)) {
            return Err(Refused::Lost);
        }
        let mut out = lock(&self.shared.out);
        if out.closed {
            return Err(Refused::Lost);
        }
        if out.frames.len() + frames.len() > OUTBOX {
            return Err(Refused::Full);
        }
        for (_, req) in &frames {
            if let Some(r) = *req {
                inner.pending.insert(r);
                if is_page {
                    inner.page_reqs.insert(r);
                }
            }
        }
        out.frames.extend(frames);
        self.shared.wake.notify_all();
        drop(out);
        drop(inner);
        self.shared.bump();
        Ok(first)
    }

    /// Whether the player has not yet answered the given command request id.
    pub fn req_pending(&self, req: u64) -> bool {
        lock(&self.shared.inner).pending.contains(&req)
    }

    /// Blocks without polling until `rev` differs from `seen`, the connection is lost, or `timeout` expires.
    pub fn wait_change(&self, seen: u64, timeout: Option<Duration>) -> u64 {
        let mut guard = lock(&self.shared.rev_lock);
        let deadline = timeout.map(|d| Instant::now() + d);
        loop {
            let now_rev = self.shared.rev.load(Ordering::Acquire);
            if now_rev != seen || matches!(lock(&self.shared.inner).state, State::Lost(_)) {
                return now_rev;
            }
            match deadline {
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return now_rev;
                    }
                    let (g, to) = self.shared.rev_wake.wait_timeout(guard, left).unwrap_or_else(|e| e.into_inner());
                    guard = g;
                    if to.timed_out() {
                        return self.shared.rev.load(Ordering::Acquire);
                    }
                }
                None => {
                    guard = self.shared.rev_wake.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
            }
        }
    }

    /// Sends commands and waits for the player to answer all of them, returning the first failure sentence if any.
    pub fn send_and_wait(&self, cmds: Vec<Cmd>, timeout: Duration) -> Result<(), String> {
        let count = cmds.len() as u64;
        if count == 0 {
            return Ok(());
        }
        let first = self.send_tracked(cmds).map_err(|e| e.text())?;
        let deadline = Instant::now() + timeout;
        let mut rev = self.rev();
        loop {
            let still_waiting = {
                let inner = lock(&self.shared.inner);
                if let State::Lost(why) = &inner.state {
                    return Err(why.text());
                }
                (first..first + count).any(|id| inner.pending.contains(&id))
            };
            if !still_waiting {
                if let Some(sentence) = self.sentences().into_iter().next() {
                    return Err(sentence);
                }
                return Ok(());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(chilpa_i18n::t("The player does not answer"));
            }
            rev = self.wait_change(rev, Some(left));
        }
    }

    /// Asks the player to end (`save`: write the queue first). Nothing is promised: the caller waits
    /// for the socket to go. Not sent when the player is gone.
    pub fn shutdown(&self, save: bool) {
        let Ok(bytes) = encode_frame(&Message::Shutdown { save }) else { return };
        let mut out = lock(&self.shared.out);
        if !out.closed {
            out.frames.push_back((WipedFrame(bytes), None));
            self.shared.wake.notify_all();
        }
    }

    /// Asks the player to save and end only if nothing is playing and no other window is open.
    /// Returns `true` when the player confirmed it is ending, `false` when music is playing,
    /// another window is open, or the player does not support the check (an older build).
    pub fn leave_if_idle(&self) -> bool {
        let req = self.shared.next_req.fetch_add(1, Ordering::Relaxed);
        let Ok(bytes) = encode_frame(&Message::Command { req, cmd: Cmd::EndIfIdle }) else {
            return false;
        };
        {
            let mut lv = lock(&self.shared.leave);
            *lv = Some((req, None));
        }
        {
            let inner = lock(&self.shared.inner);
            if matches!(inner.state, State::Lost(_)) {
                return false;
            }
            let mut out = lock(&self.shared.out);
            if out.closed {
                return false;
            }
            out.frames.push_back((WipedFrame(bytes), Some(req)));
            self.shared.wake.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut lv = lock(&self.shared.leave);
        loop {
            match *lv {
                Some((id, Some(ended))) if id == req => return ended,
                Some((id, None)) if id == req => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return false;
                    }
                    let (guard, timeout) = self.shared.leave_wake.wait_timeout(lv, left).unwrap_or_else(|e| e.into_inner());
                    lv = guard;
                    if timeout.timed_out() {
                        if let Some((id, Some(ended))) = *lv {
                            if id == req {
                                return ended;
                            }
                        }
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }

    /// Replaces the queue with `refs` and starts at `start` (a library id as digits, or
    /// `path:` and a path). What does not fit one command (5,000 tracks, 1 MiB) goes as the part
    /// that starts at `start` in `PlayTracks`, then `Enqueue` at the end in parts, all queued in
    /// order or none. Entries before `start` that fit nowhere are counted in the result.
    pub fn play(&self, refs: &[String], start: usize) -> Result<Played, Refused> {
        let (cmds, played) = plan_play(refs, start);
        if cmds.is_empty() {
            return Err(Refused::Invalid);
        }
        self.send_all(cmds)?;
        Ok(played)
    }
}

#[cfg(unix)]
impl Drop for RemotePlayer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.close_out();
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        let end = Instant::now() + JOIN;
        for h in self.threads.drain(..) {
            while !h.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(2));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}

#[cfg(unix)]
fn send_now(stream: &mut UnixStream, msg: &Message) -> Result<(), Why> {
    chilpa_chiltuipa_remote::write_frame(stream, msg).map_err(|_| Why::Closed)
}

/// The next message within the time left; a timeout is `Slow`, an end of the stream `Closed`.
#[cfg(unix)]
fn next(stream: &mut UnixStream, left: Duration, end: Instant) -> Result<Message, Why> {
    if Instant::now() >= end {
        return Err(Why::Slow);
    }
    stream.set_read_timeout(Some(left)).map_err(|_| Why::Closed)?;
    match read_frame(stream) {
        Ok(Some(m)) => Ok(m),
        Ok(None) => Err(Why::Closed),
        Err(chilpa_chiltuipa_remote::Error::Io(std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)) => Err(Why::Slow),
        Err(chilpa_chiltuipa_remote::Error::Io(_)) | Err(chilpa_chiltuipa_remote::Error::Truncated) => Err(Why::Closed),
        Err(_) => Err(Why::Garbled),
    }
}

#[cfg(unix)]
fn ask_snapshot(shared: &Shared) -> bool {
    let Ok(bytes) = encode_frame(&Message::Subscribe { topics: vec![Topic::Playback, Topic::Queue, Topic::Library] }) else {
        return false;
    };
    let mut o = lock(&shared.out);
    if o.closed || o.frames.len() >= OUTBOX + 4 {
        return false;
    }
    o.frames.push_back((WipedFrame(bytes), None));
    shared.wake.notify_all();
    true
}

#[cfg(unix)]
fn read_loop(mut stream: UnixStream, mut mirror: Mirror, run: u64, shared: Arc<Shared>) {
    // True once a new snapshot is asked for and has not begun yet.
    let mut asked = false;
    loop {
        let msg = match read_frame(&mut stream) {
            Ok(Some(m)) => m,
            Ok(None) => return shared.lose(Why::Closed),
            Err(chilpa_chiltuipa_remote::Error::Io(_)) | Err(chilpa_chiltuipa_remote::Error::Truncated) => return shared.lose(Why::Closed),
            Err(_) => return shared.lose(Why::Garbled),
        };
        match msg {
            Message::Pong { .. } => {
                lock(&shared.watch).pong();
                if shared.silent.swap(false, Ordering::AcqRel) {
                    shared.bump();
                }
            }
            Message::Shutdown { save } => return shared.lose(Why::Shutdown { save }),
            Message::Refused { reason, player_protocol, player_build } => return shared.lose(Why::Refused { reason, protocol: player_protocol, build: player_build }),
            Message::Page { req, total, rows, .. } => {
                let mut g = lock(&shared.inner);
                if g.pending.contains(&req) && g.page_reqs.contains(&req) {
                    let labels = rows.into_iter().map(|r| r.label).collect();
                    g.pages.insert(req, (total != 0, labels));
                }
            }
            Message::Done { req, result } => {
                {
                    let mut lv = lock(&shared.leave);
                    if let Some((id, ref mut done @ None)) = *lv {
                        if id == req {
                            *done = Some(result == CmdResult::Ok);
                            shared.leave_wake.notify_all();
                            continue;
                        }
                    }
                }
                let mut g = lock(&shared.inner);
                if g.pending.remove(&req) {
                    if g.page_reqs.remove(&req) {
                        let page = g.pages.remove(&req);
                        let ans = match result {
                            CmdResult::Ok => Ok(page.unwrap_or((false, Vec::new()))),
                            CmdResult::Err { code, .. } => Err(code),
                            CmdResult::Stale => Ok((false, Vec::new())),
                            CmdResult::Unknown => Err(Code::Other),
                        };
                        if g.page_answers.len() >= ANSWERS_KEPT {
                            g.page_answers.clear();
                        }
                        g.page_answers.insert(req, ans);
                        drop(g);
                        shared.bump();
                        continue;
                    }
                    if let CmdResult::Err { code, args } = result {
                        let args = args.iter().map(|a| a.chars().filter(|c| !c.is_control()).collect()).collect();
                        if g.answers.len() >= ANSWERS_KEPT {
                            g.answers.pop_front();
                        }
                        g.answers.push_back(Failure { code, args });
                    } else if matches!(result, CmdResult::Unknown) {
                        if g.answers.len() >= ANSWERS_KEPT {
                            g.answers.pop_front();
                        }
                        g.answers.push_back(Failure { code: Code::Other, args: Vec::new() });
                    }
                    drop(g);
                    shared.bump();
                }
            }
            m => {
                let update = match update_from_wire(&m, run) {
                    Ok(Some(u)) => u,
                    Ok(None) => continue,
                    Err(_) => {
                        // A value the model cannot hold: the copy is not to be trusted any more.
                        if !asked {
                            asked = ask_snapshot(&shared);
                        }
                        continue;
                    }
                };
                let re_anchor = matches!(&update, chilpa_chiltuipa_remote::mirror::Update::End)
                    || matches!(&update, chilpa_chiltuipa_remote::mirror::Update::Change(e) if matches!(e.change, chilpa_chiltuipa_remote::state::Change::Transport(_)));
                let begins = matches!(&update, chilpa_chiltuipa_remote::mirror::Update::Begin(_));
                match mirror.apply(update) {
                    Ok(()) => {
                        if begins {
                            asked = false;
                        }
                        if !mirror.is_loading() && !mirror.needs_snapshot() {
                            let Some(model) = mirror.model().map(|m| Arc::new(m.clone())) else { continue };
                            let mut g = lock(&shared.inner);
                            g.model = model;
                            if re_anchor {
                                g.anchor = Instant::now();
                            }
                            drop(g);
                            shared.bump();
                        }
                    }
                    Err(_) => {
                        // A gap, a repeat or a change that does not fit: ask once for a new
                        // snapshot as the protocol says, and go on drawing the last good one.
                        if !asked {
                            asked = ask_snapshot(&shared);
                        }
                    }
                }
            }
        }
    }
}

/// Asks the player every 2 seconds and says when it has been silent for 5 seconds of the window's own time.
#[cfg(unix)]
fn ping_loop(shared: Arc<Shared>) {
    while !shared.stop.load(Ordering::Acquire) {
        std::thread::sleep(PINGER_STEP);
        if matches!(lock(&shared.inner).state, State::Lost(_)) {
            return;
        }
        let (ping, silent) = lock(&shared.watch).step(Instant::now());
        if let Some(n) = ping {
            if let Ok(bytes) = encode_frame(&Message::Ping { n }) {
                let mut o = lock(&shared.out);
                // Never more than a few waiting: a player that does not read gets no heap of them.
                if !o.closed && o.frames.len() < OUTBOX + 4 {
                    o.frames.push_back((WipedFrame(bytes), None));
                    shared.wake.notify_all();
                }
            }
        }
        if shared.silent.swap(silent, Ordering::AcqRel) != silent {
            shared.bump();
        }
    }
}

#[cfg(unix)]
fn write_loop(mut stream: UnixStream, shared: Arc<Shared>) {
    use std::io::Write;
    loop {
        let frame = {
            let mut o = lock(&shared.out);
            loop {
                if o.closed {
                    return;
                }
                if let Some(f) = o.frames.pop_front() {
                    break f;
                }
                o = shared.wake.wait(o).unwrap_or_else(|e| e.into_inner());
            }
        };
        let write = stream.write_all(&frame.0 .0);
        drop(frame);
        if write.is_err() {
            if !shared.stop.load(Ordering::Acquire) {
                shared.lose(Why::Closed);
            }
            let _ = stream.shutdown(std::net::Shutdown::Both);
            return;
        }
    }
}

/// Where there is no player process (Windows), no window has one, and this cannot be made: it stands in the types of
/// the window and says so by never existing.
#[cfg(not(unix))]
pub struct RemotePlayer(std::convert::Infallible);

#[cfg(not(unix))]
impl RemotePlayer {
    pub fn build(&self) -> &str {
        match self.0 {}
    }
    pub fn model(&self) -> Arc<Model> {
        match self.0 {}
    }
    pub fn rev(&self) -> u64 {
        match self.0 {}
    }
    pub fn position(&self) -> u64 {
        match self.0 {}
    }
    pub fn silent(&self) -> bool {
        match self.0 {}
    }
    pub fn state(&self) -> State {
        match self.0 {}
    }
    pub fn waiting(&self) -> usize {
        match self.0 {}
    }
    pub fn answers(&self) -> Vec<Failure> {
        match self.0 {}
    }
    pub fn sentences(&self) -> Vec<String> {
        match self.0 {}
    }
    pub fn send(&self, _: Cmd) -> Result<(), Refused> {
        match self.0 {}
    }
    pub fn send_all(&self, _: Vec<Cmd>) -> Result<(), Refused> {
        match self.0 {}
    }
    pub fn send_query(&self, _: Cmd) -> Result<u64, Refused> {
        match self.0 {}
    }
    pub fn take_page(&self, _: u64) -> Option<std::result::Result<(bool, Vec<String>), Code>> {
        match self.0 {}
    }
    pub fn send_tracked(&self, _: Vec<Cmd>) -> Result<u64, Refused> {
        match self.0 {}
    }
    pub fn req_pending(&self, _: u64) -> bool {
        match self.0 {}
    }
    pub fn wait_change(&self, _: u64, _: Option<Duration>) -> u64 {
        match self.0 {}
    }
    pub fn send_and_wait(&self, _: Vec<Cmd>, _: Duration) -> Result<(), String> {
        match self.0 {}
    }
    pub fn shutdown(&self, _: bool) {
        match self.0 {}
    }
    pub fn leave_if_idle(&self) -> bool {
        match self.0 {}
    }
    pub fn play(&self, _: &[String], _: usize) -> Result<Played, Refused> {
        match self.0 {}
    }
}

/// The commands of one `play`, and what was left out.
pub fn plan_play(refs: &[String], start: usize) -> (Vec<Cmd>, Played) {
    let mut played = Played::default();
    // References over the protocol's string limit would close the connection: left out.
    let wanted = start.min(refs.len().saturating_sub(1));
    // Where the wanted one stands among the ones that are kept: those before it, counted as they pass.
    let mut start = 0;
    let mut kept: Vec<&String> = Vec::with_capacity(refs.len());
    for (i, r) in refs.iter().enumerate() {
        if r.len() > MAX_STRING || r.is_empty() {
            played.too_long += 1;
            // The track at `wanted` itself may be gone: the next one takes its place.
        } else {
            if i < wanted {
                start += 1;
            }
            kept.push(r);
        }
    }
    if kept.is_empty() {
        return (Vec::new(), played);
    }
    let start = start.min(kept.len() - 1);
    let budget = MAX_FRAME - FRAME_SLACK;
    let size = |r: &String| serde_json::to_string(r).map_or(MAX_STRING, |s| s.len()) + 1;
    // The part from `start` on: as many as fit.
    let (mut count, mut bytes) = (0usize, 0usize);
    while start + count < kept.len() && count < MAX_LIST && bytes + size(kept[start + count]) <= budget {
        bytes += size(kept[start + count]);
        count += 1;
    }
    // Room left: entries before `start`, the nearest first.
    let mut before = 0usize;
    if start + count == kept.len() {
        while before < start && count + before < MAX_LIST && bytes + size(kept[start - before - 1]) <= budget {
            bytes += size(kept[start - before - 1]);
            before += 1;
        }
    }
    played.dropped_before = start - before;
    let first: Vec<String> = kept[start - before..start + count].iter().map(|s| (*s).clone()).collect();
    let mut cmds = vec![Cmd::PlayTracks { tracks: first, start: before as u64 }];
    let mut at = start + count;
    while at < kept.len() {
        let (mut n, mut b) = (0usize, 0usize);
        while at + n < kept.len() && n < MAX_LIST && b + size(kept[at + n]) <= budget {
            b += size(kept[at + n]);
            n += 1;
        }
        cmds.push(Cmd::Enqueue { tracks: kept[at..at + n].iter().map(|s| (*s).clone()).collect(), at: chilpa_chiltuipa_remote::At::Later });
        at += n;
    }
    (cmds, played)
}

/// The most frames one `add` may use; more tracks than fit are refused, nothing sent.
pub const MAX_ADD_FRAMES: usize = 64;

/// The commands of one add of `refs` at `at`, in the order the user sees them. `Next` puts each
/// part right after the entry that plays, so the parts go last to first; `Later` goes first to
/// last. None when it needs more than [`MAX_ADD_FRAMES`] frames. References the protocol cannot
/// carry are left out and counted.
pub fn plan_add(refs: &[String], at: chilpa_chiltuipa_remote::At) -> Option<(Vec<Cmd>, usize)> {
    let budget = MAX_FRAME - FRAME_SLACK;
    let size = |r: &String| serde_json::to_string(r).map_or(MAX_STRING, |s| s.len()) + 1;
    let (mut parts, mut left_out): (Vec<Vec<String>>, usize) = (Vec::new(), 0);
    let (mut part, mut bytes) = (Vec::<String>::new(), 0usize);
    for r in refs {
        if r.len() > MAX_STRING || r.is_empty() {
            left_out += 1;
            continue;
        }
        if part.len() >= MAX_LIST || bytes + size(r) > budget {
            parts.push(std::mem::take(&mut part));
            bytes = 0;
        }
        bytes += size(r);
        part.push(r.clone());
    }
    if !part.is_empty() {
        parts.push(part);
    }
    if parts.len() > MAX_ADD_FRAMES {
        return None;
    }
    if matches!(at, chilpa_chiltuipa_remote::At::Next) {
        parts.reverse();
    }
    let cmds = parts.into_iter().map(|tracks| Cmd::Enqueue { tracks, at: at.clone() }).collect();
    Some((cmds, left_out))
}

/// The places of a page's track rows whose library rows are read to send `paths`: a play reads
/// `start` and at most [`MAX_LIST`] after it, one path the row under the cursor, several paths
/// the first [`MAX_LIST`]. The rest are sent by `path:` and need no row.
pub fn lookup_window(total: usize, cursor: usize, paths: usize, play_start: Option<usize>) -> std::ops::Range<usize> {
    let (from, n) = match (play_start, paths) {
        (Some(start), _) => (start, MAX_LIST + 1),
        (None, 1) => (cursor, 1),
        (None, _) => (0, MAX_LIST),
    };
    let from = from.min(total);
    from..from.saturating_add(n).min(total)
}
