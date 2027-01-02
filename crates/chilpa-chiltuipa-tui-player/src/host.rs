//! The player host: one process that owns sound and queue, with windows as clients on the Unix
//! socket of `chilpa-chiltuipa-remote`.
//!
//! # One loop
//!
//! A single command loop thread owns the engine and the state model. Windows' frames reach it
//! through one bounded channel (one reader thread per client puts them there), so commands are
//! taken in the order they arrive. For each command the loop
//!
//! 1. asks the engine how it looks now and tells the windows the difference (the engine moves on
//!    by itself, so the model may be a moment old),
//! 2. checks the ids the command names against the model: an entry that is gone, or a `Next` for
//!    an entry that is no longer current, answers `Stale` and does nothing. Two windows that both
//!    press Next on the same entry move on once, because the second finds the entry no longer current,
//! 3. calls the engine, observes again, and sends the changes to every subscribed client, and then
//!    the answer to the one who asked, so its own copy has the changes when `Done` arrives.
//!
//! # Sleeping
//!
//! The loop waits on the channel with a timeout and never polls: the engine is asked every
//! 250 ms while something plays and at most once a second otherwise, and the quiet-period timer
//! (`idle`) tells how long it may sleep at most. Accepting connections is a thread of its own
//! that waits in `poll` on the socket and a wake pipe; at the end the loop saves first and then writes to the pipe, so a socket path that is gone (a logout clears the runtime directory) cannot hold the end up. An accept error never ends the host: it is logged once and tried again after a growing pause (100 ms to 5 s).
//!
//! # Limits
//!
//! 16 clients (a 17th is told `Refused` and closed), 200 commands a second for each client
//! (`RateLimited` beyond), and a client that sends something that is not a message is closed
//! while the host goes on. A client that does not read is the writer's problem (`chilpa-chiltuipa-remote`'s
//! `writer`): it gets a fresh snapshot or is cut off, and never slows another.
//!
//! # Track references
//!
//! `Enqueue` and `PlayTracks` take references: a number is a library id; `path:` and a path (not
//! empty, at most [`MAX_PATH`] bytes, no NUL) is an entry that is not in the library, which
//! the engine gives a number to ([`Engine::intern`]) and keeps the text of ([`Engine::text`]). A
//! path the engine cannot use is `NotFound`. Every window of this host is on the local Unix socket,
//! which is where `path:` is honoured.
//!
//! # Not yet
//!
//! `Query`, `Cover` and `AddLocal` answer `unsupported`; `SetOutput` is the engine's. Topics are accepted and
//! ignored: a subscribed client gets everything.

use std::collections::HashMap;
use std::io;
use chilpa_chiltuipa_remote::local::Stream as UnixStream;
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chilpa_chiltuipa_remote::convert::{self, SnapshotMessages};
use chilpa_chiltuipa_remote::observe::{Observed, ObservedText};
use chilpa_chiltuipa_remote::state::{ItemId, Mode, Model, Op, Snapshot, State, INTERNED_FROM, MAX_ENQUEUE, MAX_POSITION_MS};
use chilpa_chiltuipa_remote::local::{Listener, TransportError};
use chilpa_chiltuipa_remote::writer::{ClientWriter, SnapshotFn};
use chilpa_chiltuipa_remote::{write_frame, ClientKind, Cmd, CmdResult, Code, Message, RefuseReason, Row, CURRENT, MAX_SLEEP_MINUTES};

use crate::clients::{Client, Clients, Event, Gone, Phase};
use crate::engine::{Engine, EngineError, EnqueueAt, IntoEngine, PlayerCmd, QueueCmd};
use crate::idle::Quiet;

/// Most windows at once.
pub const MAX_CLIENTS: usize = 16;
/// Most commands a second from one window.
pub const COMMANDS_PER_SECOND: u32 = 200;
/// How often the engine is asked while something plays.
pub const POLL_PLAYING: Duration = Duration::from_millis(250);
/// How often the engine is asked at most otherwise.
pub const POLL_IDLE: Duration = Duration::from_secs(1);
/// More entries moved, or more changes in one look at the engine, than this are sent as a snapshot.
const MANY: usize = chilpa_chiltuipa_remote::observe::MANY;
/// Frames waiting for the command loop.
const INBOX: usize = 1024;
/// Most similar artists returned in one `Page` reply, and longest name in bytes.
const MAX_SIMILAR_ARTISTS: usize = 64;
const MAX_SIMILAR_NAME_BYTES: usize = 512;

/// How the host is set up.
#[derive(Clone, Debug)]
pub struct Config {
    /// The version of the program, for `Welcome` and `Refused`.
    pub build: String,
    /// The protocol version the player speaks (`CURRENT`; tests of the version rule set another).
    pub protocol: chilpa_chiltuipa_remote::Version,
    /// A number that is different for each run of the player (`Welcome.player_run`).
    pub player_run: u64,
    /// The version of Chilpa's library the player works with, told in `Welcome` (None: not said).
    pub library: Option<u32>,
    /// The host ends after this long with no window and nothing playing; zero is never.
    pub quiet: Duration,
    pub max_clients: usize,
    pub commands_per_second: u32,
    pub poll_playing: Duration,
    pub poll_idle: Duration,
    /// How long a connection may be silent before it says `Hello` (tests shorten it).
    pub hello_within: Duration,
    /// Set by a watcher of logind when the login is over; the loop looks at it with the socket path. `None` (the default and every test): never an end for this reason.
    pub login_ended: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl Config {
    pub fn new(build: impl Into<String>, player_run: u64) -> Config {
        Config {
            build: build.into(),
            protocol: CURRENT,
            player_run,
            library: None,
            quiet: Duration::ZERO,
            max_clients: MAX_CLIENTS,
            commands_per_second: COMMANDS_PER_SECOND,
            poll_playing: POLL_PLAYING,
            poll_idle: POLL_IDLE,
            hello_within: crate::clients::HELLO_TIMEOUT,
            login_ended: None,
        }
    }
}

/// Why the host ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// A window sent `Shutdown`, or [`HostHandle::shutdown`] was called.
    Requested,
    /// The quiet period ran out.
    Quiet,
    /// The socket path is gone (a logout clears the runtime directory): nobody can reach the player any more.
    SocketGone,
    /// The user has no session left that is not closing and does not linger (logind said so; see `Config::login_ended`): nobody is there to hear the music, so it saves and ends, as at a stop.
    LoginEnded,
    /// The loop panicked (a bug): the engine was asked to save, the windows were told, the socket is gone.
    LoopFailed,
    /// The factory could not make the engine (it returned an error or panicked); nothing was played.
    EngineFailed,
}

/// How it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostEnd {
    pub reason: EndReason,
    /// The engine was asked to save and said it could not.
    pub save_failed: bool,
}

/// Why the host could not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostError {
    /// A thread could not be started (the error kind only).
    Thread(io::ErrorKind),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Thread(k) => write!(f, "could not start a thread: {k}"),
        }
    }
}

impl std::error::Error for HostError {}

type Published = Arc<Mutex<Arc<Snapshot>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A running host.
pub struct Host {
    handle: HostHandle,
    thread: JoinHandle<HostEnd>,
}

/// A way to ask the host something from another thread; cheap to clone.
#[derive(Clone)]
pub struct HostHandle {
    tx: SyncSender<Event>,
    published: Published,
}

impl HostHandle {
    /// Asks the host to end (saving through the engine if `save`). Does nothing if it has ended.
    pub fn shutdown(&self, save: bool) {
        let _ = self.tx.send(Event::Stop { save });
    }

    /// A copy of the state windows see, as of the last change.
    pub fn model(&self) -> Model {
        lock(&self.published).model().clone()
    }
}

impl Host {
    /// Starts the host on a bound socket. The caller holds the profile lock (it was needed to
    /// bind) for as long as the host runs.
    pub fn start<F, R>(listener: Listener, factory: F, config: Config) -> Result<Host, HostError>
    where
        F: FnOnce() -> R + Send + 'static,
        R: IntoEngine,
    {
        let pipe = chilpa_chiltuipa_remote::local::Waker::new().map_err(|e| HostError::Thread(e.kind()))?;
        Host::start_with(SocketSource { listener, pipe: Arc::new(pipe) }, factory, config)
    }

    /// Starts the host on any source of connections (a test injects faults through it).
    /// The engine is made by `factory` on the loop thread. If that fails (an error or a panic) the host
    /// ends with [`EndReason::EngineFailed`] and the socket goes.
    pub fn start_with<A, F, R>(source: A, factory: F, config: Config) -> Result<Host, HostError>
    where
        A: AcceptSource,
        F: FnOnce() -> R + Send + 'static,
        R: IntoEngine,
    {
        let (tx, rx) = sync_channel(INBOX);
        let state = State::new(config.player_run);
        let published: Published = Arc::new(Mutex::new(Arc::new(state.snapshot())));
        let waker = source.waker();
        let accept_waker = source.waker();
        let socket = source.socket_path();
        let accept_tx = tx.clone();
        let stopping = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let accept_stop = Arc::clone(&stopping);
        let accept_stopping = Arc::clone(&stopping);
        let accept = std::thread::Builder::new()
            .name("player-accept".into())
            .spawn(move || accept_loop(source, &accept_tx, &accept_stop))
            .map_err(|e| HostError::Thread(e.kind()))?;
        // The loop thread takes the handle from here; if it cannot be started, the accept thread is stopped here.
        let accept = Arc::new(Mutex::new(Some(accept)));
        let loop_accept = Arc::clone(&accept);
        let (loop_tx, loop_published) = (tx.clone(), Arc::clone(&published));
        let thread = std::thread::Builder::new()
            .name("player-loop".into())
            .spawn(move || {
                // The engine is made here, on the thread that uses it for good.
                let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| factory().into_engine()));
                let Some(accept) = lock(&loop_accept).take() else { return HostEnd { reason: EndReason::LoopFailed, save_failed: false } };
                let Ok(Ok(engine)) = made else {
                    let end = HostEnd { reason: EndReason::EngineFailed, save_failed: false };
                    return finish(accept, &stopping, &*waker, Vec::new(), end, false);
                };
                let core = Core {
                    engine,
                    state,
                    clients: Clients::new(config.max_clients),
                    published: loop_published,
                    quiet: Quiet::new(config.quiet),
                    cfg: config,
                    rx,
                    tx: loop_tx,
                    last_sync: Instant::now(),
                    socket,
                    socket_seen: Instant::now(),
                    fast_until: None,
                    texts: HashMap::new(),
                    setup_owner: None,
                    cast_open: false,
                };
                core.run(accept, &stopping, &*waker)
            })
            .map_err(|e| {
                // Nobody will end the accept thread otherwise: wake it, and wait for it (bounded).
                if let Some(accept) = lock(&accept).take() {
                    stop_accept(accept, &accept_stopping, &*accept_waker);
                }
                HostError::Thread(e.kind())
            })?;
        Ok(Host { handle: HostHandle { tx, published }, thread })
    }

    /// Whether the host has ended (the socket is gone or going).
    pub fn has_ended(&self) -> bool {
        self.thread.is_finished()
    }

    pub fn handle(&self) -> HostHandle {
        self.handle.clone()
    }

    /// Waits until the host has ended and the socket is gone.
    pub fn wait(self) -> HostEnd {
        self.thread.join().unwrap_or(HostEnd { reason: EndReason::LoopFailed, save_failed: true })
    }
}

/// Where new connections come from. The socket is the real one; a test puts its own in.
pub trait AcceptSource: Send + 'static {
    /// Waits for the next connection. `Ok(None)` means the waker was used: stop.
    fn accept(&mut self) -> Result<Option<UnixStream>, TransportError>;
    /// A function that makes a waiting or later [`AcceptSource::accept`] return `Ok(None)`. It
    /// may be called from any thread, never blocks and must not need the socket path (the file
    /// may be gone: a logout clears the runtime directory).
    fn waker(&self) -> Waker;
    /// The path of the socket, when there is one: a host whose socket path is gone cannot be reached and ends.
    fn socket_path(&self) -> Option<std::path::PathBuf> {
        None
    }
}

/// What [`AcceptSource::waker`] gives.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

struct SocketSource {
    listener: Listener,
    pipe: Arc<chilpa_chiltuipa_remote::local::Waker>,
}

impl AcceptSource for SocketSource {
    fn accept(&mut self) -> Result<Option<UnixStream>, TransportError> {
        self.listener.accept_or_wake(&self.pipe)
    }

    fn waker(&self) -> Waker {
        let pipe = Arc::clone(&self.pipe);
        Arc::new(move || pipe.wake())
    }

    fn socket_path(&self) -> Option<std::path::PathBuf> {
        // A named pipe is not a file: looking for it with metadata would end the host at once.
        #[cfg(windows)]
        {
            None
        }
        #[cfg(not(windows))]
        {
            Some(self.listener.paths().socket().to_path_buf())
        }
    }
}

/// How often the host looks whether its socket path is still there.
const SOCKET_LOOK: Duration = Duration::from_secs(2);

/// How long after a command that starts playing the engine is asked every `poll_playing`.
const START_WATCH: Duration = Duration::from_secs(3);

/// First pause after an accept error, and the longest.
const ACCEPT_BACKOFF_MIN: Duration = Duration::from_millis(100);
const ACCEPT_BACKOFF_MAX: Duration = Duration::from_secs(5);
/// How long the end waits for the accept thread (it is woken, so this is only a bound).
const ACCEPT_JOIN: Duration = Duration::from_secs(2);
/// How long the end takes at most to say goodbye to all windows, and the least each one gets.
const FAREWELL: Duration = Duration::from_secs(1);
const FAREWELL_LEAST: Duration = Duration::from_millis(50);
/// A stop does not come over a window's socket, so it can overtake what a window has just sent. The end takes
/// commands until none has come for this long, and for this long at most.
const LAST_QUIET: Duration = Duration::from_millis(100);
const LAST_MOST: Duration = Duration::from_millis(500);

/// Accepts until woken. No error ends it or the host: a stranger or an interrupted call is
/// ignored, anything else (no free descriptors, no memory, a broken socket) is logged once,
/// then it waits 100 ms, doubling to 5 s, and tries again, so the music plays on and new
/// windows come back as soon as the cause is gone. Ends (and so removes the socket) when
/// it returns.
fn accept_loop<A: AcceptSource>(mut source: A, tx: &SyncSender<Event>, stopping: &std::sync::atomic::AtomicBool) {
    use std::sync::atomic::Ordering;
    let mut pause = ACCEPT_BACKOFF_MIN;
    let mut logged = false;
    while !stopping.load(Ordering::Acquire) {
        match source.accept() {
            Ok(Some(stream)) => {
                pause = ACCEPT_BACKOFF_MIN;
                if stopping.load(Ordering::Acquire) || tx.send(Event::Accepted(stream)).is_err() {
                    return;
                }
            }
            Ok(None) => return,
            // A stranger was closed on; carry on.
            Err(TransportError::WrongPeer) => {}
            Err(TransportError::Io(io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted)) => {}
            Err(e) => {
                if !logged {
                    logged = true;
                    eprintln!("player: accepting a window failed ({e}); the music goes on, trying again");
                }
                // In short slices, so that the end does not wait for a long pause.
                let until = Instant::now() + pause;
                while Instant::now() < until && !stopping.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(20).min(until.saturating_duration_since(Instant::now())));
                }
                pause = (pause * 2).min(ACCEPT_BACKOFF_MAX);
            }
        }
    }
}

/// Wakes the accept thread and waits for it, up to [`ACCEPT_JOIN`]; it takes the socket with it.
fn stop_accept(accept: JoinHandle<()>, stopping: &std::sync::atomic::AtomicBool, wake: &(dyn Fn() + Send + Sync)) {
    stopping.store(true, std::sync::atomic::Ordering::Release);
    wake();
    let until = Instant::now() + ACCEPT_JOIN;
    while !accept.is_finished() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    if accept.is_finished() {
        let _ = accept.join();
    }
}

/// The end, after the engine saved. No new window from here: the accept thread is woken (not
/// through the socket path, which may be gone), ends and takes the socket with it; the wait has a
/// bound. Then every window is told and closed.
fn finish(
    accept: JoinHandle<()>,
    stopping: &std::sync::atomic::AtomicBool,
    wake: &(dyn Fn() + Send + Sync),
    clients: Vec<Client>,
    end: HostEnd,
    save: bool,
) -> HostEnd {
    stop_accept(accept, stopping, wake);
    // One bound for all windows together, so sixteen that do not read cannot add up; each
    // still gets a moment, or the first one stuck would cost the others their farewell.
    let until = Instant::now() + FAREWELL;
    for c in clients {
        if let Phase::Welcomed { writer, .. } = c.phase {
            let _ = writer.send(Message::Shutdown { save });
            writer.finish_within(until.saturating_duration_since(Instant::now()).max(FAREWELL_LEAST));
        }
        let _ = c.stream.shutdown(std::net::Shutdown::Both);
    }
    end
}

struct Core<E> {
    engine: E,
    state: State,
    clients: Clients,
    published: Published,
    quiet: Quiet,
    cfg: Config,
    rx: Receiver<Event>,
    tx: SyncSender<Event>,
    last_sync: Instant,
    /// After a command that starts playing the engine is asked every `poll_playing` until this
    /// time, also while it still says stopped (a track takes a moment to start).
    fast_until: Option<Instant>,
    /// The text of the entries that are not library tracks, by track number, so the engine is asked once.
    texts: HashMap<u64, ObservedText>,
    /// The socket path, looked at every few seconds: when it is gone nobody can reach the player.
    socket: Option<std::path::PathBuf>,
    socket_seen: Instant,
    /// Client id that currently has an open music-server setup on this player.
    setup_owner: Option<u64>,
    /// Whether any connected client currently has `:outputs` / `:output NAME` speaker discovery open.
    cast_open: bool,
}

impl<E: Engine> Core<E> {
    /// The loop, run so that a panic of the engine (or of this code) ends the host in order: the engine is asked
    /// to save (that too is caught), no new window is accepted, every window is told `Shutdown`, and the socket
    /// goes, with [`EndReason::LoopFailed`].
    fn run(mut self, accept: JoinHandle<()>, stopping: &std::sync::atomic::AtomicBool, wake: &(dyn Fn() + Send + Sync)) -> HostEnd {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let (mut reason, save) = catch_unwind(AssertUnwindSafe(|| self.main_loop())).unwrap_or((EndReason::LoopFailed, true));
        // Save first: nothing below may keep the player from writing the queue down.
        let mut saved = catch_unwind(AssertUnwindSafe(|| !save || self.engine.save().is_ok())).unwrap_or(false);
        // Only then what the windows had sent before the end, and saved again if there was something.
        if save && reason == EndReason::Requested {
            let mut any = false;
            if catch_unwind(AssertUnwindSafe(|| self.take_last(&mut any))).is_err() {
                // As in the loop itself: a command the engine fails in is not a clean end.
                reason = EndReason::LoopFailed;
            }
            if any {
                saved = catch_unwind(AssertUnwindSafe(|| self.engine.save().is_ok())).unwrap_or(false);
            }
        }
        let clients = self.clients.drain();
        // The engine is dropped on this thread: a panic in its drop must not stop the end either.
        let end = HostEnd { reason, save_failed: !saved };
        let told = save && saved;
        let end = finish(accept, stopping, wake, clients, end, told);
        let _ = catch_unwind(AssertUnwindSafe(move || drop(self)));
        end
    }

    fn main_loop(&mut self) -> (EndReason, bool) {
        self.sync();
        let (reason, save) = loop {
            let now = Instant::now();
            self.engine.tick();
            let mut wait = self.next_poll().saturating_duration_since(now);
            if let Some(d) = self.quiet.deadline() {
                wait = wait.min(d.saturating_duration_since(now));
            }
            match self.rx.recv_timeout(wait) {
                Ok(ev) => {
                    if let Some(end) = self.handle(ev) {
                        break end;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break (EndReason::Requested, true),
            }
            let now = Instant::now();
            if now >= self.next_poll() {
                self.sync();
            }
            let busy = self.clients.windows() > 0 || self.playing() || self.engine.busy();
            if self.quiet.update(now, busy) {
                break (EndReason::Quiet, true);
            }
            if self.socket_seen.elapsed() >= SOCKET_LOOK {
                self.socket_seen = Instant::now();
                if self.socket.as_ref().is_some_and(|p| std::fs::symlink_metadata(p).is_err()) {
                    break (EndReason::SocketGone, true);
                }
                if self.cfg.login_ended.as_ref().is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
                    break (EndReason::LoginEnded, true);
                }
            }
        };
        (reason, save)
    }

    /// Does the commands that were on their way when the end was asked for. `any` is set before the first one,
    /// so that it holds also when the engine fails in a command.
    fn take_last(&mut self, any: &mut bool) {
        let until = Instant::now() + LAST_MOST;
        while !self.clients.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match self.rx.recv_timeout(left.min(LAST_QUIET)) {
                // No new window from here.
                Ok(Event::Accepted(_)) => {}
                Ok(ev) => {
                    *any |= matches!(&ev, Event::Frame(_, msg, _) if matches!(**msg, Message::Command { .. }));
                    // Already ending: another wish to end changes nothing.
                    let _ = self.handle(ev);
                }
                Err(_) => break,
            }
        }
    }

    /// Puts the text of the queue's entries that are not library tracks into `observed`: the engine is
    /// asked once for each, and what is no longer in the queue is forgotten.
    fn fill_texts(&mut self, observed: &mut Observed) {
        // Texts only matter for entries that are new to the model; if the queue is the same tracks in the
        // same places nothing can be new, and the usual observation costs nothing here.
        let model = self.state.model();
        if observed.queue.len() == model.queue.len() && observed.queue.iter().zip(model.queue.iter()).all(|(o, m)| o.track == m.track) {
            return;
        }
        for it in &observed.queue {
            if it.track >= INTERNED_FROM && !self.texts.contains_key(&it.track) {
                if let Some(t) = self.engine.text(it.track) {
                    self.texts.insert(it.track, t);
                }
            }
        }
        if self.texts.len() > observed.queue.len() + 64 {
            let keep: std::collections::HashSet<u64> = observed.queue.iter().map(|i| i.track).collect();
            self.texts.retain(|k, _| keep.contains(k));
        }
        observed.texts.clone_from(&self.texts);
    }

    fn playing(&self) -> bool {
        self.state.model().transport.mode == Mode::Playing
    }

    fn next_poll(&self) -> Instant {
        let fast = self.playing() || self.cast_open || self.fast_until.is_some_and(|t| self.last_sync < t);
        self.last_sync + if fast { self.cfg.poll_playing } else { self.cfg.poll_idle }
    }

    /// Looks at the engine and tells everybody what changed.
    fn sync(&mut self) {
        let now = Instant::now();
        self.last_sync = now;
        let mut observed = self.engine.observe();
        self.fill_texts(&mut observed);
        let changes = self.state.observe_or_whole(&observed, now, MANY);
        if matches!(self.state.model().server_setup.step.as_str(), "" | "idle" | "done") {
            self.setup_owner = None;
        }
        let (mut events, mut whole) = (changes.events, changes.whole);
        let rev = self.engine.library_rev();
        let library = self.state.apply(Op::LibraryChanged { rev }).events;
        whole |= events.len() + library.len() > MANY;
        events.extend(library);
        if events.is_empty() && !whole {
            return;
        }
        // The copy a snapshot is cut from is updated first, so a snapshot built after a dropped
        // queue holds what the dropped frames said.
        *lock(&self.published) = Arc::new(self.state.snapshot());
        // A change that cannot be put on the wire is never skipped (that would leave a gap in
        // `seq`): every window gets a fresh snapshot, cut from the copy updated above, instead.
        // A change too large for events (a shuffled queue) is told as one fresh snapshot.
        let msgs = if whole { None } else { events_to_wire(&events, self.state.model()) };
        let mut dead = Vec::new();
        for (id, c) in self.clients.iter() {
            if !c.subscribed() {
                continue;
            }
            let failed = match (&msgs, &c.phase) {
                (Some(msgs), _) => msgs.iter().any(|m| c.send(m.clone()).is_err()),
                (None, Phase::Welcomed { writer, .. }) => writer.request_snapshot().is_err(),
                (None, Phase::Pending) => false,
            };
            if failed {
                dead.push(*id);
            }
        }
        for id in dead {
            self.drop_client(id);
        }
    }

    fn drop_client(&mut self, id: u64) {
        self.clients.remove(id);
        if self.setup_owner == Some(id) {
            self.setup_owner = None;
            let _ = self.engine.player(PlayerCmd::ServerSetup(chilpa_chiltuipa_remote::ServerSetupCmd::Cancel));
            self.sync();
        }
        self.sync_cast_watch();
    }

    /// Updates the engine's speaker-discovery watch whenever the set of clients wanting it flips.
    fn sync_cast_watch(&mut self) {
        let now_open = self.clients.any_cast_open();
        if now_open != self.cast_open {
            self.cast_open = now_open;
            let _ = self.engine.player(PlayerCmd::CastWatch(now_open));
        }
    }

    /// Returns the way out if this event ends the host.
    fn handle(&mut self, ev: Event) -> Option<(EndReason, bool)> {
        match ev {
            Event::Accepted(stream) => self.accept(stream),
            Event::Gone(id, why) => {
                let _: Gone = why;
                self.drop_client(id);
            }
            Event::Frame(id, msg, bytes) => {
                self.clients.taken(bytes);
                return self.frame(id, *msg);
            }
            Event::Stop { save } => return Some((EndReason::Requested, save)),
        }
        None
    }

    fn accept(&mut self, stream: UnixStream) {
        if let Err(stream) = self.clients.add(stream, self.cfg.commands_per_second, self.cfg.hello_within, self.tx.clone()) {
            // Full, or too many that have not said Hello: not a fault of the window's build.
            self.refuse(stream, RefuseReason::Busy);
        }
    }

    /// Says `Refused` to a connection that has no writer yet, and closes it. A fresh socket has
    /// room for one small frame, so this does not wait on the peer.
    fn refuse(&self, mut stream: UnixStream, reason: RefuseReason) {
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        let msg = Message::Refused { reason, player_protocol: self.cfg.protocol, player_build: self.cfg.build.clone() };
        let _ = write_frame(&mut stream, &msg);
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }

    fn frame(&mut self, id: u64, msg: Message) -> Option<(EndReason, bool)> {
        let welcomed = matches!(self.clients.get_mut(id)?.phase, Phase::Welcomed { .. });
        match (welcomed, msg) {
            (false, Message::Hello { protocol, client, .. }) => self.hello(id, protocol, client),
            (true, Message::Subscribe { .. }) => {
                // Never a reason to cut a window off: one that asks again after a burst of keys needs its snapshot. The
                // queue of the writer is bounded (a full one drops the snapshots it holds and asks for one fresh), so asking over
                // and over cannot grow memory; only a peer of the same user can do it.
                if let Some(Client { phase: Phase::Welcomed { writer, subscribed, .. }, .. }) = self.clients.get_mut(id) {
                    *subscribed = true;
                    if writer.request_snapshot().is_err() {
                        self.drop_client(id);
                    }
                }
            }
            (true, Message::Command { req, cmd }) => {
                let allowed = self.clients.get_mut(id).is_some_and(|c| c.limit.allow(Instant::now()));
                let mut end = false;
                let result = if !allowed {
                    CmdResult::Err { code: Code::RateLimited, args: Vec::new() }
                } else if matches!(cmd, Cmd::EndIfIdle) {
                    self.sync();
                    end = !self.playing() && !self.engine.busy() && self.clients.other_windows(id) == 0;
                    if end { CmdResult::Ok } else { CmdResult::Err { code: Code::Busy, args: Vec::new() } }
                } else if let Cmd::SimilarArtists { artist } = cmd {
                    self.similar_artists_reply(id, req, &artist)?
                } else if let Cmd::CastWatch { open } = &cmd {
                    if let Some(Client { phase: Phase::Welcomed { cast_open, .. }, .. }) = self.clients.get_mut(id) {
                        *cast_open = *open;
                    }
                    self.sync_cast_watch();
                    self.sync();
                    CmdResult::Ok
                } else {
                    self.command(id, cmd)
                };
                if let Some(c) = self.clients.get_mut(id) {
                    if c.send(Message::Done { req, result }).is_err() {
                        self.drop_client(id);
                    }
                }
                if end {
                    return Some((EndReason::Requested, true));
                }
            }
            // The answer comes from here, the command loop, in its order: a loop stuck in the engine says nothing, whatever the
            // reader and writer threads do. Not a command (no rate limit) and not activity: the quiet period is not touched.
            (true, Message::Ping { n }) => {
                if self.clients.get_mut(id).is_some_and(|c| c.send(Message::Pong { n }).is_err()) {
                    self.drop_client(id);
                }
            }
            // From a window that has said `Hello` or not: the player always saves (`save` is kept for old readers).
            (_, Message::Shutdown { .. }) => return Some((EndReason::Requested, true)),
            // A message of a newer version: ignored.
            (_, Message::Unknown) => {}
            // Anything else is not what a window says at this point.
            _ => self.drop_client(id),
        }
        None
    }

    fn hello(&mut self, id: u64, theirs: chilpa_chiltuipa_remote::Version, kind: ClientKind) {
        match self.cfg.protocol.negotiate(theirs) {
            Err(_) => {
                if let Some(c) = self.clients.get_mut(id) {
                    if let Ok(s) = c.stream.try_clone() {
                        self.refuse(s, RefuseReason::Protocol);
                    }
                }
                self.drop_client(id);
            }
            Ok(version) => {
                let published = Arc::clone(&self.published);
                let snapshot: Arc<SnapshotFn> = Arc::new(move || {
                    let snap = lock(&published).clone();
                    Box::new(SnapshotMessages::new(snap))
                });
                let welcome = Message::Welcome { protocol: version, build: self.cfg.build.clone(), player_run: self.cfg.player_run, library: self.cfg.library };
                let Some(c) = self.clients.get_mut(id) else { return };
                let writer = c.stream.try_clone().and_then(|s| ClientWriter::spawn(s, snapshot));
                match writer {
                    Ok(writer) if writer.send(welcome).is_ok() => c.phase = Phase::Welcomed { writer, subscribed: false, kind, cast_open: false },
                    // A window that was let in and cannot be written to is gone without a word: the log says so.
                    Ok(_) => {
                        eprintln!("chiltuipa player: a window was let go: its welcome could not be sent");
                        self.drop_client(id)
                    }
                    Err(why) => {
                        eprintln!("chiltuipa player: a window was let go: its writer could not be made: {why}");
                        self.drop_client(id)
                    }
                }
            }
        }
    }

    /// Does one command of a window and returns the answer.
    fn command(&mut self, client_id: u64, cmd: Cmd) -> CmdResult {
        // The engine moves on by itself: look first, so that the ids are checked against how
        // things are now and not a moment ago.
        self.sync();
        if matches!(&cmd, Cmd::ServerSetup { action } if !matches!(action, chilpa_chiltuipa_remote::ServerSetupCmd::Unknown))
            && self.setup_owner.is_some_and(|owner| owner != client_id)
        {
            return CmdResult::Err { code: Code::Busy, args: Vec::new() };
        }
        let starts = matches!(cmd, Cmd::Play | Cmd::Toggle | Cmd::Next { .. } | Cmd::Previous { .. } | Cmd::PlayFrom { .. } | Cmd::Station { .. } | Cmd::ServerSetup { .. } | Cmd::CastConnect { .. }) || matches!(&cmd, Cmd::Found { act, .. } if act == "play");
        let setup_action = match &cmd {
            Cmd::ServerSetup { action: chilpa_chiltuipa_remote::ServerSetupCmd::Cancel } => Some(false),
            Cmd::ServerSetup { action: chilpa_chiltuipa_remote::ServerSetupCmd::Unknown } => None,
            Cmd::ServerSetup { .. } => Some(true),
            _ => None,
        };
        let result = self.run_command(cmd);
        if result == CmdResult::Ok {
            match setup_action {
                Some(true) => self.setup_owner = Some(client_id),
                Some(false) => self.setup_owner = None,
                None => {}
            }
            if starts {
                self.fast_until = Some(Instant::now() + START_WATCH);
            }
            self.sync();
        }
        result
    }

    fn run_command(&mut self, cmd: Cmd) -> CmdResult {
        let bad = || CmdResult::Err { code: Code::BadRequest, args: Vec::new() };
        let m = self.state.model();
        let index = |id: u64| m.index_of(ItemId(id));
        let current_is = |id: u64| m.current == Some(ItemId(id));
        let step_is = |id: u64| current_is(id) || (id == 0 && m.current.is_none() && (m.sound.live || !m.sound.station.is_empty()));
        let player = |e: &mut E, c: PlayerCmd| answer(e.player(c));
        match cmd {
            Cmd::Play => player(&mut self.engine, PlayerCmd::Play),
            Cmd::Pause => player(&mut self.engine, PlayerCmd::Pause),
            Cmd::Toggle => player(&mut self.engine, PlayerCmd::Toggle),
            Cmd::Stop => player(&mut self.engine, PlayerCmd::Stop),
            // A place nobody can mean is a bad request whoever asks.
            Cmd::Seek { to_ms, .. } if to_ms > MAX_POSITION_MS => bad(),
            Cmd::SeekBy { by_ms, .. } if by_ms.unsigned_abs() > MAX_POSITION_MS => bad(),
            Cmd::Next { from } if !step_is(from) => CmdResult::Stale,
            Cmd::Next { .. } => player(&mut self.engine, PlayerCmd::Next),
            Cmd::Previous { from } if !step_is(from) => CmdResult::Stale,
            Cmd::Previous { .. } => player(&mut self.engine, PlayerCmd::Previous),
            Cmd::Seek { item, .. } | Cmd::SeekBy { item, .. } if !current_is(item) => CmdResult::Stale,
            Cmd::Seek { to_ms, .. } => player(&mut self.engine, PlayerCmd::Seek { to_ms }),
            Cmd::SeekBy { by_ms, .. } => player(&mut self.engine, PlayerCmd::SeekBy { by_ms }),
            Cmd::SetVolume { volume } => match convert::volume_from_wire(volume) {
                Ok(v) => player(&mut self.engine, PlayerCmd::SetVolume(v)),
                Err(_) => bad(),
            },
            Cmd::Shuffle { on } => player(&mut self.engine, PlayerCmd::Shuffle(on)),
            Cmd::Repeat { mode: chilpa_chiltuipa_remote::RepeatMode::Unknown } => unsupported(),
            Cmd::Repeat { mode } => player(&mut self.engine, PlayerCmd::Repeat(mode)),
            Cmd::Enqueue { tracks, at } => {
                if tracks.is_empty() || tracks.len() > MAX_ENQUEUE {
                    return bad();
                }
                let tracks = match resolve(&mut self.engine, &tracks) {
                    Ok(t) => t,
                    Err(e) => return e,
                };
                let at = match at {
                    chilpa_chiltuipa_remote::At::Next => EnqueueAt::Next,
                    chilpa_chiltuipa_remote::At::Later => EnqueueAt::Later,
                    chilpa_chiltuipa_remote::At::After { id } => match index(id) {
                        Some(i) => EnqueueAt::After(i),
                        None => return CmdResult::Stale,
                    },
                    chilpa_chiltuipa_remote::At::Unknown => return unsupported(),
                };
                answer(self.engine.queue(QueueCmd::Enqueue { tracks, at }))
            }
            Cmd::PlayTracks { tracks, start } => {
                if tracks.is_empty() || tracks.len() > MAX_ENQUEUE || usize::try_from(start).map_or(true, |s| s >= tracks.len()) {
                    return bad();
                }
                let tracks = match resolve(&mut self.engine, &tracks) {
                    Ok(t) => t,
                    Err(e) => return e,
                };
                answer(self.engine.queue(QueueCmd::PlayTracks { tracks, start: start as usize }))
            }
            Cmd::Found { act, rows } => {
                if rows.is_empty() || rows.len() > chilpa_chiltuipa_remote::MAX_FOUND || !matches!(act.as_str(), "play" | "queue" | "next" | "later") || rows.iter().any(|r| r.source.is_empty() || r.id.is_empty() || !matches!(r.entity.as_str(), "" | "track" | "album" | "playlist" | "artist") || [&r.source, &r.id, &r.entity].iter().any(|t| t.chars().any(char::is_control))) {
                    return bad();
                }
                answer(self.engine.found(&act, rows))
            }
            Cmd::PlayFrom { id } => match index(id) {
                Some(i) => answer(self.engine.queue(QueueCmd::PlayIndex(i))),
                None => CmdResult::Stale,
            },
            Cmd::Remove { ids } => {
                // One map for all the ids, not a search of the queue for each.
                let places: HashMap<ItemId, usize> = m.queue.iter().enumerate().map(|(i, q)| (q.id, i)).collect();
                let mut at: Vec<usize> = ids.iter().filter_map(|id| places.get(&ItemId(*id)).copied()).collect();
                at.sort_unstable();
                at.dedup();
                if at.is_empty() {
                    return CmdResult::Stale;
                }
                answer(self.engine.queue(QueueCmd::Remove(at)))
            }
            Cmd::Move { id, after } => {
                if after == Some(id) {
                    return bad();
                }
                let (Some(from), after) = (index(id), after.map(index)) else { return CmdResult::Stale };
                if after == Some(None) {
                    return CmdResult::Stale;
                }
                answer(self.engine.queue(QueueCmd::Move { from, after: after.flatten() }))
            }
            Cmd::Clear => answer(self.engine.queue(QueueCmd::Clear)),
            Cmd::Mute { on } => player(&mut self.engine, PlayerCmd::Mute(on)),
            Cmd::Sleep { minutes } if minutes > MAX_SLEEP_MINUTES => bad(),
            Cmd::Sleep { minutes } => player(&mut self.engine, PlayerCmd::Sleep(minutes)),
            Cmd::StopAfter { on } => player(&mut self.engine, PlayerCmd::StopAfter(on)),
            Cmd::Set { key, .. } if key.is_empty() => bad(),
            Cmd::Set { key, value } => player(&mut self.engine, PlayerCmd::Set { key, value }),
            Cmd::SetOutput { id } if id.is_empty() => bad(),
            Cmd::SetOutput { id } => player(&mut self.engine, PlayerCmd::SetOutput(id)),
            Cmd::CastConnect { protocol, id } if protocol.is_empty() || id.is_empty() => bad(),
            Cmd::CastConnect { protocol, id } => player(&mut self.engine, PlayerCmd::CastConnect { protocol, id }),
            Cmd::CastWatch { .. } => CmdResult::Ok,
            Cmd::SaveQueue { name } if name.is_empty() => bad(),
            Cmd::SaveQueue { name } => answer(self.engine.queue(QueueCmd::SaveAs(name))),
            Cmd::Station { url, .. } if url.is_empty() || url.len() > MAX_PATH => bad(),
            Cmd::Station { url, name, public } => player(&mut self.engine, PlayerCmd::Station { url, name, public }),
            Cmd::SyncServer { id } => player(&mut self.engine, PlayerCmd::SyncServer(id)),
            Cmd::SetServerEnabled { id, on } => player(&mut self.engine, PlayerCmd::SetServerEnabled(id, on)),
            Cmd::RemoveServer { id } => player(&mut self.engine, PlayerCmd::RemoveServer(id)),
            Cmd::Rate { kind, stars, .. } if kind.is_empty() || !(0..=5).contains(&stars) => bad(),
            Cmd::Rate { kind, id, stars } => player(&mut self.engine, PlayerCmd::Rate { kind, id, stars }),
            Cmd::SetFavorite { kind, key, .. } if kind.is_empty() || key.is_empty() => bad(),
            Cmd::SetFavorite { kind, key, on } => player(&mut self.engine, PlayerCmd::SetFavorite { kind, key, on }),
            Cmd::ServerSetup { action: chilpa_chiltuipa_remote::ServerSetupCmd::Unknown } => unsupported(),
            Cmd::ServerSetup { action } => match &action {
                chilpa_chiltuipa_remote::ServerSetupCmd::Begin { provider } if provider.is_empty() => bad(),
                chilpa_chiltuipa_remote::ServerSetupCmd::Address { address } if address.is_empty() => bad(),
                chilpa_chiltuipa_remote::ServerSetupCmd::Pick { identity } if identity.is_empty() => bad(),
                _ => player(&mut self.engine, PlayerCmd::ServerSetup(action)),
            },
            Cmd::AddToPlaylist { playlist, tracks } => {
                if playlist <= 0 || tracks.is_empty() || tracks.len() > MAX_ENQUEUE || tracks.iter().any(|t| *t <= 0) {
                    return bad();
                }
                player(&mut self.engine, PlayerCmd::AddToPlaylist { playlist, tracks })
            }
            Cmd::DeletePlaylist { playlist } if playlist <= 0 => bad(),
            Cmd::DeletePlaylist { playlist } => player(&mut self.engine, PlayerCmd::DeletePlaylist(playlist)),
            // Handled in frame() where the client id and client list are visible.
            Cmd::EndIfIdle => CmdResult::Err { code: Code::Busy, args: Vec::new() },
            // Not in the first version.
            Cmd::Query { .. } | Cmd::Cover { .. } | Cmd::AddLocal { .. } | Cmd::SimilarArtists { .. } | Cmd::Unknown => unsupported(),
        }
    }

    /// Queries the engine's artist network and sends a bounded `Message::Page` before `Done`.
    /// Returns `None` if sending failed and the client was dropped.
    fn similar_artists_reply(&mut self, id: u64, req: u64, artist: &str) -> Option<CmdResult> {
        if artist.trim().is_empty() || artist.chars().any(char::is_control) {
            return Some(CmdResult::Err { code: Code::BadRequest, args: Vec::new() });
        }
        match self.engine.similar_artists(artist) {
            Ok((names, loading)) => {
                let rows: Vec<Row> = names
                    .into_iter()
                    .map(|n| cut_clean_text(&n, MAX_SIMILAR_NAME_BYTES))
                    .filter(|n| !n.is_empty())
                    .take(MAX_SIMILAR_ARTISTS)
                    .map(|label| Row { id: String::new(), label, detail: String::new() })
                    .collect();
                let page = Message::Page { req, offset: 0, total: u64::from(loading), rows };
                if let Some(c) = self.clients.get_mut(id) {
                    if c.send(page).is_err() {
                        self.drop_client(id);
                        return None;
                    }
                }
                Some(CmdResult::Ok)
            }
            Err(e) => Some(answer(Err(e))),
        }
    }
}

fn cut_clean_text(s: &str, max_bytes: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max_bytes));
    for c in s.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > max_bytes {
            break;
        }
        out.push(c);
    }
    out
}

/// Longest path a window may send as `path:...` (bytes).
pub const MAX_PATH: usize = 4096;

/// Turns the references of a window into track numbers: a number is a library id, `path:` and a path
/// is an entry the engine keeps by path. Anything else is a bad request; a path the engine cannot
/// use is not found.
fn resolve<E: Engine>(engine: &mut E, tracks: &[String]) -> Result<Vec<u64>, CmdResult> {
    let err = |code| CmdResult::Err { code, args: Vec::new() };
    tracks
        .iter()
        .map(|t| match t.strip_prefix("path:") {
            Some(p) if p.is_empty() || p.len() > MAX_PATH || p.contains('\0') => Err(err(Code::BadRequest)),
            Some(p) => engine.intern(p).ok_or_else(|| err(Code::NotFound)),
            None => t.parse::<u64>().map_err(|_| err(Code::BadRequest)),
        })
        .collect()
}

fn unsupported() -> CmdResult {
    CmdResult::Err { code: Code::Unsupported, args: Vec::new() }
}

fn answer(r: Result<(), EngineError>) -> CmdResult {
    match r {
        Ok(()) => CmdResult::Ok,
        Err(EngineError::Unsupported) => unsupported(),
        Err(EngineError::NotFound) => CmdResult::Err { code: Code::NotFound, args: Vec::new() },
        Err(EngineError::Failed) => CmdResult::Err { code: Code::Internal, args: Vec::new() },
    }
}


/// The messages for these events, or `None` if one cannot be put on the wire.
fn events_to_wire(events: &[chilpa_chiltuipa_remote::state::Event], model: &Model) -> Option<Vec<Message>> {
    events.iter().map(|e| convert::event_to_wire(e, model).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chilpa_chiltuipa_remote::state::{Change, Event, NowPlaying};

    #[test]
    fn a_change_that_cannot_go_on_the_wire_is_reported_not_skipped() {
        let model = State::new(1).model().clone();
        let good = Event { seq: 1, change: Change::Volume(5) };
        // Now playing an entry that is not in the queue.
        let bad = Event {
            seq: 2,
            change: Change::NowPlaying(Some(NowPlaying { item: ItemId(9), title: "t".into(), artist: "a".into(), album: "b".into(), duration_ms: 1 })),
        };
        assert!(events_to_wire(std::slice::from_ref(&good), &model).is_some());
        assert!(events_to_wire(&[good, bad], &model).is_none());
    }
}
