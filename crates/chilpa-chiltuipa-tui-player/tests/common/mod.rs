//! A fake engine and a window, for the tests of the host over real sockets in a temporary folder.
#![allow(dead_code)]

use std::fs;
use chilpa_chiltuipa_remote::local::Stream as UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chilpa_chiltuipa_remote::convert::update_from_wire;
use chilpa_chiltuipa_remote::mirror::Mirror;
use chilpa_chiltuipa_remote::observe::{Observed, ObservedItem, ObservedText};
use chilpa_chiltuipa_remote::state::Mode;
use chilpa_chiltuipa_remote::local::{connect_retry, HoldsProfileLock, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_remote::*;
use std::result::Result;
use chilpa_chiltuipa_tui_player::{Config, Engine, EngineError, EnqueueAt, Host, PlayerCmd, QueueCmd};

pub struct Fake {
    pub queue: Vec<(u64, u64)>,
    pub cur: Option<usize>,
    pub mode: Mode,
    pub pos: u64,
    pub vol: u8,
    pub shuffle: bool,
    pub stop_after: bool,
    pub repeat: chilpa_chiltuipa_remote::state::Repeat,
    pub next_key: u64,
    pub nexts: u32,
    pub saved: u32,
    /// The volume at the last save.
    pub vol_saved: Option<u8>,
    pub observes: u32,
    pub advance_every: Option<u32>,
    /// After `Play`, `observe` says stopped this many times before it says playing.
    pub play_lag: u32,
    pub lag: u32,
    /// Paths given a number by `intern`, the number being `1 << 63` and the place.
    pub paths: Vec<String>,
    pub ticks: u32,
    /// How long the track is (ms).
    pub dur: u64,
    pub muted: bool,
    pub sleeps: Vec<u32>,
    pub sets: Vec<(String, String)>,
    pub outputs: Vec<String>,
    pub cast_watches: Vec<bool>,
    pub cast_connects: Vec<(String, String)>,
    pub saved_as: Vec<String>,
    /// Panic in this call: "observe", "player", "queue" or "tick".
    pub panic_in: Option<&'static str>,
    /// `save` panics too.
    pub save_panics: bool,
    /// When true the position moves with the clock while playing, as a real engine's does.
    pub run_clock: bool,
    pub clock: Option<(Instant, u64)>,
    /// A command of the player blocks this long (a stuck engine); the lock is not held meanwhile.
    pub block_player: Option<Duration>,
    pub server_setup: chilpa_chiltuipa_remote::state::ServerSetup,
    pub setup_cancels: u32,
    /// True while the engine is busy (such as connecting a station) even when `mode` is `Stopped`.
    pub busy: bool,
    /// The address of the station that is the source; empty when none is.
    pub station: String,
}

#[derive(Clone)]
pub struct FakeEngine(pub Arc<Mutex<Fake>>);

impl FakeEngine {
    pub fn new(tracks: u64, mode: Mode) -> FakeEngine {
        let queue = (0..tracks).map(|i| (100 + i, i + 1)).collect();
        FakeEngine(Arc::new(Mutex::new(Fake {
            queue,
            cur: (tracks > 0).then_some(0),
            mode,
            pos: 0,
            vol: 70,
            shuffle: false,
            stop_after: false,
            repeat: chilpa_chiltuipa_remote::state::Repeat::Off,
            next_key: tracks + 1,
            nexts: 0,
            saved: 0,
            vol_saved: None,
            observes: 0,
            advance_every: None,
            play_lag: 0,
            lag: 0,
            paths: Vec::new(),
            ticks: 0,
            dur: 1000,
            muted: false,
            sleeps: Vec::new(),
            sets: Vec::new(),
            outputs: Vec::new(),
            cast_watches: Vec::new(),
            cast_connects: Vec::new(),
            saved_as: Vec::new(),
            panic_in: None,
            save_panics: false,
            run_clock: false,
            clock: None,
            block_player: None,
            server_setup: Default::default(),
            setup_cancels: 0,
            busy: false,
            station: String::new(),
        })))
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut Fake) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }
}

impl Fake {
    fn advance(&mut self) {
        self.cur = match self.cur {
            Some(c) if c + 1 < self.queue.len() => Some(c + 1),
            _ => {
                self.mode = Mode::Stopped;
                None
            }
        };
        self.pos = 0;
    }
}

impl Engine for FakeEngine {
    fn found(&mut self, _act: &str, _rows: Vec<chilpa_chiltuipa_remote::FoundCard>) -> Result<(), EngineError> {
        Err(EngineError::Unsupported)
    }
    fn observe(&mut self) -> Observed {
        let mut f = self.0.lock().unwrap();
        f.observes += 1;
        if f.panic_in == Some("observe") {
            drop(f);
            panic!("the fake engine fails in observe");
        }
        if f.run_clock && f.mode == Mode::Playing {
            let pos = f.pos;
            let (at, base) = *f.clock.get_or_insert((Instant::now(), pos));
            f.pos = base + u64::try_from(at.elapsed().as_millis()).unwrap_or(0);
        } else {
            f.clock = None;
        }
        let lagging = f.lag > 0;
        f.lag = f.lag.saturating_sub(1);
        if let Some(n) = f.advance_every {
            if f.mode == Mode::Playing && f.observes.is_multiple_of(n) {
                f.advance();
            }
        }
        let mut seen = Observed {
            queue: f.queue.iter().map(|(track, key)| ObservedItem { track: *track, key: Some(*key) }).collect(),
            current: f.cur,
            mode: if lagging { Mode::Stopped } else { f.mode },
            position_ms: f.pos,
            rate_milli: 1000,
            volume: f.vol,
            shuffle: f.shuffle,
            stop_after: f.stop_after,
            repeat: f.repeat,
            now_playing: f.cur.map(|i| ObservedText { title: format!("track {}", f.queue[i].0), artist: "a".into(), album: "b".into(), duration_ms: f.dur }),
            texts: Default::default(),
            sound: Default::default(),
            server_setup: f.server_setup.clone(),
            servers: Default::default(),
        };
        seen.sound.station = f.station.as_str().into();
        seen
    }

    fn player(&mut self, cmd: PlayerCmd) -> Result<(), EngineError> {
        let block = self.0.lock().unwrap().block_player;
        if let Some(d) = block {
            std::thread::sleep(d);
        }
        let mut f = self.0.lock().unwrap();
        if f.panic_in == Some("player") {
            drop(f);
            panic!("the fake engine fails in a command");
        }
        match cmd {
            PlayerCmd::Play => {
                f.mode = Mode::Playing;
                f.lag = f.play_lag;
            }
            PlayerCmd::Pause => f.mode = Mode::Paused,
            PlayerCmd::Toggle => f.mode = if f.mode == Mode::Playing { Mode::Paused } else { Mode::Playing },
            PlayerCmd::Stop => {
                f.mode = Mode::Stopped;
                f.pos = 0;
            }
            PlayerCmd::Next => {
                f.nexts += 1;
                f.advance();
            }
            PlayerCmd::Previous => f.pos = 0,
            PlayerCmd::Seek { to_ms } => f.pos = to_ms,
            PlayerCmd::SeekBy { by_ms } => f.pos = f.pos.saturating_add_signed(by_ms),
            PlayerCmd::SetVolume(v) => f.vol = v,
            PlayerCmd::Shuffle(on) => f.shuffle = on,
            PlayerCmd::Repeat(RepeatMode::All) => f.repeat = chilpa_chiltuipa_remote::state::Repeat::All,
            PlayerCmd::Repeat(RepeatMode::One) => f.repeat = chilpa_chiltuipa_remote::state::Repeat::One,
            PlayerCmd::Repeat(_) => f.repeat = chilpa_chiltuipa_remote::state::Repeat::Off,
            PlayerCmd::Mute(on) => f.muted = on,
            PlayerCmd::Sleep(m) => f.sleeps.push(m),
            PlayerCmd::StopAfter(on) => f.stop_after = on,
            PlayerCmd::Set { key, value } => {
                if key == "nope.nope" {
                    return Err(EngineError::NotFound);
                }
                f.sets.push((key, value));
            }
            PlayerCmd::SetOutput(id) => f.outputs.push(id),
            PlayerCmd::CastWatch(open) => f.cast_watches.push(open),
            PlayerCmd::CastConnect { protocol, id } => f.cast_connects.push((protocol, id)),
            PlayerCmd::Station { .. }
            | PlayerCmd::SyncServer(_)
            | PlayerCmd::SetServerEnabled(..)
            | PlayerCmd::RemoveServer(_)
            | PlayerCmd::Rate { .. }
            | PlayerCmd::SetFavorite { .. }
            | PlayerCmd::AddToPlaylist { .. }
            | PlayerCmd::DeletePlaylist(_) => return Err(EngineError::Unsupported),
            PlayerCmd::ServerSetup(action) => {
                use chilpa_chiltuipa_remote::ServerSetupCmd;
                match action {
                    ServerSetupCmd::Begin { .. } => {
                        f.server_setup.step = "address".into();
                    }
                    ServerSetupCmd::Finish { .. } => {
                        f.server_setup.step = "done".into();
                    }
                    ServerSetupCmd::Cancel => {
                        f.setup_cancels += 1;
                        f.server_setup = chilpa_chiltuipa_remote::state::ServerSetup { step: "idle".into(), ..Default::default() };
                    }
                    ServerSetupCmd::Unknown => return Err(EngineError::Unsupported),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn queue(&mut self, cmd: QueueCmd) -> Result<(), EngineError> {
        let mut f = self.0.lock().unwrap();
        match cmd {
            QueueCmd::Enqueue { tracks, at } => {
                let pos = match at {
                    EnqueueAt::Next => f.cur.map_or(0, |c| c + 1),
                    EnqueueAt::Later => f.queue.len(),
                    EnqueueAt::After(i) => i + 1,
                };
                for (k, t) in tracks.into_iter().enumerate() {
                    let key = f.next_key;
                    f.next_key += 1;
                    f.queue.insert(pos + k, (t, key));
                }
                if let Some(c) = f.cur {
                    if c >= pos {
                        f.cur = Some(c + 1);
                    }
                }
                // Enough for the tests: only the first insert shifts the current one.
            }
            QueueCmd::PlayTracks { tracks, start } => {
                f.queue.clear();
                for t in tracks {
                    let key = f.next_key;
                    f.next_key += 1;
                    f.queue.push((t, key));
                }
                f.cur = Some(start);
                f.mode = Mode::Playing;
                f.pos = 0;
            }
            QueueCmd::PlayIndex(i) => {
                f.cur = Some(i);
                f.mode = Mode::Playing;
                f.pos = 0;
            }
            QueueCmd::Remove(at) => {
                let cur_key = f.cur.map(|c| f.queue[c].1);
                let was = f.cur;
                for i in at.iter().rev() {
                    f.queue.remove(*i);
                }
                f.cur = match (cur_key, was) {
                    (Some(k), Some(c)) => match f.queue.iter().position(|q| q.1 == k) {
                        Some(i) => Some(i),
                        None => (c < f.queue.len()).then_some(c),
                    },
                    _ => None,
                };
            }
            QueueCmd::Move { from, after } => {
                let cur_key = f.cur.map(|c| f.queue[c].1);
                let anchor = after.map(|a| f.queue[a].1);
                let item = f.queue.remove(from);
                let to = anchor.map_or(0, |k| f.queue.iter().position(|q| q.1 == k).map_or(0, |i| i + 1));
                f.queue.insert(to, item);
                f.cur = cur_key.and_then(|k| f.queue.iter().position(|q| q.1 == k));
            }
            QueueCmd::Clear => {
                f.queue.clear();
                f.cur = None;
                f.mode = Mode::Stopped;
            }
            QueueCmd::SaveAs(name) => f.saved_as.push(name),
        }
        Ok(())
    }

    fn save(&mut self) -> Result<(), EngineError> {
        if self.0.lock().unwrap().save_panics {
            panic!("the fake engine fails in save");
        }
        let mut f = self.0.lock().unwrap();
        f.saved += 1;
        f.vol_saved = Some(f.vol);
        Ok(())
    }

    fn library_rev(&mut self) -> u64 {
        1
    }

    fn intern(&mut self, path: &str) -> Option<u64> {
        if path.starts_with("/nope") {
            return None;
        }
        let mut f = self.0.lock().unwrap();
        let at = f.paths.iter().position(|p| p == path).unwrap_or_else(|| {
            f.paths.push(path.to_owned());
            f.paths.len() - 1
        });
        Some((1 << 63) + at as u64)
    }

    fn text(&mut self, track: u64) -> Option<ObservedText> {
        let f = self.0.lock().unwrap();
        let path = f.paths.get(usize::try_from(track - (1 << 63)).ok()?)?;
        Some(ObservedText { title: format!("file {path}"), artist: String::new(), album: String::new(), duration_ms: 5 })
    }

    fn tick(&mut self) {
        let mut f = self.0.lock().unwrap();
        f.ticks += 1;
        if f.panic_in == Some("tick") {
            drop(f);
            panic!("the fake engine fails in tick");
        }
    }

    fn busy(&mut self) -> bool {
        self.0.lock().unwrap().busy
    }
}

/// A private directory standing in for `XDG_RUNTIME_DIR`, removed afterwards.
pub struct Runtime(pub PathBuf);

impl Runtime {
    pub fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("hp-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Runtime(p)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Lock;
impl HoldsProfileLock for Lock {}

pub struct Rig {
    pub host: Option<Host>,
    pub paths: SocketPaths,
    pub engine: FakeEngine,
    _runtime: Runtime,
}

impl Rig {
    pub fn start(engine: FakeEngine, tweak: impl FnOnce(&mut Config)) -> Rig {
        let runtime = Runtime::new();
        let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        let mut cfg = Config::new("test", 5);
        tweak(&mut cfg);
        let host = Host::start(listener, { let e = engine.clone(); move || e }, cfg).unwrap();
        Rig { host: Some(host), paths, engine, _runtime: runtime }
    }

    /// A host whose engine comes from this factory, run on the loop thread.
    pub fn start_factory<F, R>(factory: F) -> (Host, SocketPaths, Runtime)
    where
        F: FnOnce() -> R + Send + 'static,
        R: chilpa_chiltuipa_tui_player::IntoEngine,
    {
        let runtime = Runtime::new();
        let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        (Host::start(listener, factory, Config::new("test", 5)).unwrap(), paths, runtime)
    }

    pub fn handle(&self) -> chilpa_chiltuipa_tui_player::HostHandle {
        self.host.as_ref().unwrap().handle()
    }

    pub fn raw(&self) -> UnixStream {
        connect_retry(&self.paths, Policy::current(), Duration::from_secs(5), || {}).unwrap()
    }

    pub fn window(&self) -> Win {
        Win::join(self.raw())
    }
}

/// A window: a connection and the mirror it keeps.
pub struct Win {
    pub stream: UnixStream,
    pub mirror: Mirror,
    pub run: u64,
    req: u64,
}

pub fn hello(v: Version) -> Message {
    Message::Hello { protocol: v, build: "test".into(), client: ClientKind::Window }
}

pub fn recv(stream: &mut UnixStream, timeout: Duration) -> Option<Message> {
    // macOS refuses a time on a socket whose other end has closed; the read then ends at once.
    let _ = stream.set_read_timeout(Some(timeout));
    read_frame(stream).ok().flatten()
}

impl Win {
    /// Says `Hello` and `Subscribe` and waits for the snapshot.
    pub fn join(mut stream: UnixStream) -> Win {
        write_frame(&mut stream, &hello(CURRENT)).unwrap();
        let run = match recv(&mut stream, Duration::from_secs(5)) {
            Some(Message::Welcome { player_run, .. }) => player_run,
            other => panic!("no welcome: {other:?}"),
        };
        write_frame(&mut stream, &Message::Subscribe { topics: vec![Topic::Playback, Topic::Queue] }).unwrap();
        let mut w = Win { stream, mirror: Mirror::new(), run, req: 0 };
        while w.mirror.needs_snapshot() || w.mirror.is_loading() {
            let m = recv(&mut w.stream, Duration::from_secs(5)).expect("snapshot");
            w.apply(&m);
        }
        w
    }

    pub fn apply(&mut self, msg: &Message) {
        if let Some(u) = update_from_wire(msg, self.run).unwrap() {
            self.mirror.apply(u).unwrap();
        }
    }

    pub fn call(&mut self, cmd: Cmd) -> CmdResult {
        self.req += 1;
        let req = self.req;
        write_frame(&mut self.stream, &Message::Command { req, cmd }).unwrap();
        loop {
            let m = recv(&mut self.stream, Duration::from_secs(5)).expect("an answer");
            if let Message::Done { req: r, result } = &m {
                if *r == req {
                    return result.clone();
                }
            }
            self.apply(&m);
        }
    }

    pub fn current(&self) -> u64 {
        self.mirror.model().unwrap().current.unwrap().0
    }

    /// Reads until this window's copy has everything the host has.
    pub fn settle(&mut self, host: &chilpa_chiltuipa_tui_player::HostHandle) {
        let end = Instant::now() + Duration::from_secs(10);
        while self.mirror.model().map(|m| m.seq) != Some(host.model().seq) {
            assert!(Instant::now() < end, "never caught up");
            if let Some(m) = recv(&mut self.stream, Duration::from_millis(100)) {
                self.apply(&m);
            }
        }
    }
}

/// An injected source of connections: what it holds is handed out one by one (errors included),
/// then it waits until woken. No descriptors of the test process are used up.
pub struct ScriptSource {
    script: std::collections::VecDeque<Result<UnixStream, chilpa_chiltuipa_remote::local::TransportError>>,
    rx: std::sync::mpsc::Receiver<()>,
    tx: Mutex<std::sync::mpsc::Sender<()>>,
    pub asked: Arc<AtomicUsize>,
}

impl ScriptSource {
    pub fn new(script: Vec<Result<UnixStream, chilpa_chiltuipa_remote::local::TransportError>>) -> ScriptSource {
        let (tx, rx) = std::sync::mpsc::channel();
        ScriptSource { script: script.into(), rx, tx: Mutex::new(tx), asked: Arc::new(AtomicUsize::new(0)) }
    }
}

impl chilpa_chiltuipa_tui_player::AcceptSource for ScriptSource {
    fn accept(&mut self) -> Result<Option<UnixStream>, chilpa_chiltuipa_remote::local::TransportError> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        match self.script.pop_front() {
            Some(r) => r.map(Some),
            None => {
                let _ = self.rx.recv();
                Ok(None)
            }
        }
    }

    fn waker(&self) -> chilpa_chiltuipa_tui_player::host::Waker {
        let tx = self.tx.lock().unwrap().clone();
        let tx = Mutex::new(tx);
        Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        })
    }
}
