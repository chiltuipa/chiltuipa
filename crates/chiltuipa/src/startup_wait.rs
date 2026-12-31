//! Starting while something does not answer: a music folder (#326), or a library that another program uses (#469).
//!
//! `Chilpa::new()` may block inside its session restore before the main window is ever drawn: on a restored track of
//! a network share that stopped answering, and on the library, which Chilpa opens only with SQLite's write lock.
//! So the facade is made, and the library opened, on a helper thread. The terminal shows within a second what the
//! start waits for, and Ctrl+Q, Ctrl+C, `:q` or a stop signal end the program at once while the wait goes on.
//!
//! The window itself needs the open library: each of its pages asks the facade, and a facade without its library
//! tries to open it again on every question, five seconds each time. That is why the wait is here and not there.

use crate::library_user::{held, refused_for_now, User};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long startup waits quietly before showing the waiting screen.
/// Short enough that the first screen arrives well within two seconds even
/// when a folder hangs, and long enough that a normal start never flashes it.
pub const FIRST_SCREEN_AFTER: Duration = Duration::from_millis(800);

/// How often the waiting loop checks for a finished startup, a signal or a key.
const POLL_EVERY: Duration = Duration::from_millis(50);

/// How often the waiting loop asks again what the start waits for.
const REASON_EVERY: Duration = Duration::from_millis(250);

/// How long the library counts as in use after its lock was last seen held: a scan lets go of it for a moment
/// between two batches, and the sentence on the screen must not flicker with that.
const STILL_IN_USE: Duration = Duration::from_secs(1);

/// How long the start waits for a held library before it asks Chilpa to open it all the same. A lock that is held
/// that long belongs to a program that lets go only for moments, and Chilpa's own waiting may catch one.
const LIBRARY_PATIENCE: Duration = Duration::from_secs(30);

/// How long it waits for a free moment between two tries to open the library.
const BETWEEN_TRIES: Duration = Duration::from_secs(5);

/// How often the lock is looked at while waiting for it. Looking is one system call.
const LOOK_EVERY: Duration = Duration::from_millis(5);

/// Maximum size of a session file read only to name what startup waits on.
const MAX_SESSION_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum length of the folder name shown on the waiting screen.
const MAX_SHOWN: usize = 120;

/// What a key pressed on the waiting screen means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitAction {
    Continue,
    Quit,
}

/// Tracks a `:q` command typed on the waiting screen.
#[derive(Clone, Debug, Default)]
pub struct QuitInput {
    command: Option<String>,
}

impl QuitInput {
    /// Text to show on the command line of the waiting screen.
    pub fn line(&self) -> &str {
        self.command.as_deref().unwrap_or("")
    }

    /// Interprets one key event. Ctrl+Q, Ctrl+C and `:q` / `:qa` / `:q!` quit.
    pub fn handle_key(&mut self, key: KeyEvent) -> WaitAction {
        if key.kind == KeyEventKind::Release {
            return WaitAction::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('q' | 'Q' | 'c' | 'C')) {
            return WaitAction::Quit;
        }
        if let Some(buf) = self.command.as_mut() {
            match key.code {
                KeyCode::Esc => {
                    self.command = None;
                }
                KeyCode::Backspace => {
                    buf.pop();
                    if buf.is_empty() {
                        self.command = None;
                    }
                }
                KeyCode::Enter => {
                    let typed = buf.trim();
                    let quit = matches!(typed, ":q" | ":qa" | ":q!" | ":qa!");
                    self.command = None;
                    if quit {
                        return WaitAction::Quit;
                    }
                }
                KeyCode::Char(c) if !c.is_control() && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) && buf.len() < 16 => {
                    buf.push(c);
                }
                _ => {}
            }
            return WaitAction::Continue;
        }
        if key.code == KeyCode::Char(':') && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            self.command = Some(":".into());
        }
        WaitAction::Continue
    }
}

/// What the start waits for, as far as it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// Nothing is known to hold it up.
    Starting,
    /// The music folder of the restored song, which was asked and has not answered.
    Folder(String),
    /// The library, which another program is writing to.
    Library(User),
}

/// Finds out what a start waits for, from the outside: it is asked while the start itself is stuck.
pub struct Reasons {
    library: Option<PathBuf>,
    /// The folder of the restored song, and whether the system has answered about that song.
    folder: Option<(String, Arc<AtomicBool>)>,
    /// Chilpa said that the library is locked and has not opened it since.
    refused: Arc<AtomicBool>,
    user: Option<User>,
    seen: Option<Instant>,
}

impl Reasons {
    /// `data_dir` is the base of the data folders. The restored song is asked about on a thread of its own, which
    /// may never come back.
    pub fn new(data_dir: Option<&Path>, library: Option<PathBuf>, refused: Arc<AtomicBool>) -> Reasons {
        let folder = data_dir.and_then(restored_path).and_then(|raw| {
            let label = folder_label(&raw)?;
            let answered = Arc::new(AtomicBool::new(false));
            let tell = answered.clone();
            std::thread::Builder::new().name("chiltuipa-folder".into()).spawn(move || {
                let _ = std::fs::metadata(&raw);
                tell.store(true, Ordering::Relaxed);
            }).ok()?;
            Some((label, answered))
        });
        Reasons { library, folder, refused, user: None, seen: None }
    }

    pub fn now(&mut self) -> Waiting {
        let holder = self.library.as_deref().and_then(held);
        if holder.is_some() || self.refused.load(Ordering::Relaxed) {
            self.seen = Some(Instant::now());
            // Looked up once for each time the library is in use: it reads the list of running programs.
            if self.user.is_none() {
                self.user = Some(holder.map_or_else(|| User::of(None, crate::platform::programs().as_deref()), |held| held.user()));
            }
        } else if self.seen.is_some_and(|at| at.elapsed() >= STILL_IN_USE) {
            (self.seen, self.user) = (None, None);
        }
        if let Some(user) = self.user {
            return Waiting::Library(user);
        }
        match &self.folder {
            Some((label, answered)) if !answered.load(Ordering::Relaxed) => Waiting::Folder(label.clone()),
            _ => Waiting::Starting,
        }
    }
}

/// Waits until nobody else holds the library's write lock, `most` at the longest and not after `leave` is set.
fn wait_until_free(library: &Path, most: Duration, leave: &AtomicBool) {
    let until = Instant::now() + most;
    while held(library).is_some() && Instant::now() < until && !leave.load(Ordering::Relaxed) {
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Makes the facade and opens its library, for as long as another program keeps it. For the helper thread of the
/// start, never for the window's. `refused` is true while Chilpa says that the library is locked. The text is what
/// Chilpa said about that and has not taken back: it is over by the time this returns.
///
/// The library is opened here, before any other thread of Chilpa's starts, and a new profile has its library made
/// here: two threads that both open a library that does not exist yet get in each other's way, and the one that
/// looks between two steps of its creation is refused ("this library has to be updated first").
pub fn facade_with_library(library: Option<&Path>, refused: &AtomicBool) -> (chilpa_api::Chilpa, String) {
    let made = facade_with_library_until(library, refused, &AtomicBool::new(false)).expect("nobody asks this start to stop");
    if let Some(ms) = stall() {
        std::thread::sleep(ms);
    }
    made
}

/// Starts the music servers before the window, for a start that needs their playlists. For the helper thread of the
/// start: Chilpa writes to the library for each server and waits five seconds for each refused write.
pub fn start_servers_when_free(api: &mut chilpa_api::Chilpa, library: Option<&Path>) {
    if let Some(library) = library.filter(|_| !api.servers().is_empty()) {
        wait_until_free(library, LIBRARY_PATIENCE, &AtomicBool::new(false));
    }
    let _keep = crate::services::Keeping::new();
    api.start_servers();
}

/// A pause between the opened library and the window, in which a test takes the lock; only in a development run.
fn stall() -> Option<Duration> {
    std::env::var_os("CHILPA_DEV").filter(|v| v == "1")?;
    std::env::var("CHILTUIPA_START_STALL_MS").ok()?.parse().ok().map(Duration::from_millis)
}

/// [`facade_with_library`], for the background player: `None` when `leave` was set before the library was open.
pub fn facade_with_library_until(library: Option<&Path>, refused: &AtomicBool, leave: &AtomicBool) -> Option<(chilpa_api::Chilpa, String)> {
    let begun = Instant::now();
    if let Some(library) = library {
        wait_until_free(library, LIBRARY_PATIENCE, leave);
    }
    if leave.load(Ordering::Relaxed) {
        return None;
    }
    let mut api = crate::services::new_facade();
    let mut over = String::new();
    // The worker that reads the pages is made only on an open library, and costs a thread that ends at once.
    while api.query_worker().is_none() {
        let why = api.now_playing().error.clone();
        if !refused_for_now(&why) {
            // An older library that waits for its upgrade, or a fault that no waiting repairs: the window says it.
            break;
        }
        over = why;
        refused.store(true, Ordering::Relaxed);
        if leave.load(Ordering::Relaxed) {
            // Never dropped: its end writes the queue down, and this one may not have restored it.
            std::mem::forget(api);
            return None;
        }
        match library {
            Some(library) if held(library).is_some() => wait_until_free(library, BETWEEN_TRIES, leave),
            _ => std::thread::sleep(REASON_EVERY),
        }
    }
    if over.is_empty() && refused_for_now(&api.now_playing().error) {
        // The session restore was refused, and the library opened right after it.
        over = api.now_playing().error.clone();
    }
    refused.store(false, Ordering::Relaxed);
    eprintln!("chiltuipa: Chilpa and its library ready after {} ms", begun.elapsed().as_millis());
    Some((api, over))
}

/// What the window says each time it is asked while the player it started is not ready yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meanwhile {
    Go,
    /// Another program uses the library: the player waits for it, and that time does not count.
    InUse,
    /// The listener wants to leave.
    Leave,
}

/// The waiting screen of a start that has no helper thread: a window that waits for its background player makes its
/// own profile first, and until then the process may have no other thread.
pub struct Waits {
    reasons: Reasons,
    started: Instant,
    input: QuitInput,
    /// What the screen says now; `None` before it is shown.
    drawn: Option<(Waiting, String)>,
    /// What it said, for the log, which is not open yet.
    pub said: Vec<String>,
}

impl Waits {
    pub fn new(started: Instant, library: Option<PathBuf>) -> Waits {
        // No data folder, so no thread that asks for a music folder: the player restores the queue, not the window.
        let reasons = Reasons::new(None, library, Arc::new(AtomicBool::new(false)));
        Waits { reasons, started, input: QuitInput::default(), drawn: None, said: Vec::new() }
    }

    /// One look, a twentieth of a second long. `show` takes the terminal, once, when the start has lasted
    /// [`FIRST_SCREEN_AFTER`].
    pub fn look(
        &mut self,
        leave: &AtomicBool,
        show: impl FnOnce(),
        out: &mut impl Write,
        next_event: impl FnOnce(Duration) -> Option<Event>,
    ) -> Meanwhile {
        let waiting = self.reasons.now();
        let meanwhile = if matches!(waiting, Waiting::Library(_)) { Meanwhile::InUse } else { Meanwhile::Go };
        if self.drawn.is_none() {
            let early = FIRST_SCREEN_AFTER.saturating_sub(self.started.elapsed());
            if !early.is_zero() {
                std::thread::sleep(early.min(POLL_EVERY));
                return meanwhile;
            }
            show();
        }
        if self.drawn.as_ref().is_none_or(|(before, line)| *before != waiting || line != self.input.line()) {
            match &self.drawn {
                None => self.said.push(format!("waiting screen after {} ms: {}", self.started.elapsed().as_millis(), waiting_message(&waiting))),
                Some((before, _)) if *before != waiting => self.said.push(waiting_message(&waiting)),
                Some(_) => {}
            }
            let _ = draw_waiting(out, &waiting, self.input.line());
            self.drawn = Some((waiting.clone(), self.input.line().to_string()));
        }
        match next_event(POLL_EVERY) {
            Some(Event::Key(key)) if self.input.handle_key(key) == WaitAction::Quit => return Meanwhile::Leave,
            Some(Event::Resize(_, _)) => {
                let _ = draw_waiting(out, &waiting, self.input.line());
            }
            _ => {}
        }
        if leave.load(Ordering::Relaxed) { Meanwhile::Leave } else { meanwhile }
    }
}

/// The listener ended a start that had not shown its window yet. That is not a crash: Chilpa counts the starts that
/// never reached the window and restores less after each, so this one is taken out of the count again.
pub fn ended_by_the_listener() {
    match chilpa_api::startup_chain::level() - 1 {
        0 => chilpa_api::startup_chain::mark_healthy(),
        before => {
            let _ = std::fs::write(chilpa_dirs::data().join("startup_probe"), before.to_string());
        }
    }
}

/// The song the session restore begins with, from the local session file (`listenlist.json` or `queue.json`),
/// without touching the song or its folder.
fn restored_path(data_dir: &Path) -> Option<String> {
    let dir = data_dir.join("chilpa");
    read_active_path(&dir.join("listenlist.json")).or_else(|| read_queue_path(&dir.join("queue.json")))
}

/// The folder of that song, when it is one on this computer or on a share.
pub fn waiting_target(data_dir: Option<&Path>) -> Option<String> {
    folder_label(&restored_path(data_dir?)?)
}

fn read_small_json(path: &Path) -> Option<serde_json::Value> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_SESSION_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn read_active_path(path: &Path) -> Option<String> {
    let doc = read_small_json(path)?;
    let active = doc.get("active")?.as_u64()?;
    let buffers = doc.get("buffers")?.as_array()?;
    let buf = buffers.iter().find(|b| b.get("id").and_then(|v| v.as_u64()) == Some(active))?;
    if buf.get("ran_out").and_then(|v| v.as_bool()) == Some(true) {
        return None;
    }
    let paths = buf.get("paths")?.as_array()?;
    let cursor = buf.get("cursor").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let idx = cursor.min(paths.len().checked_sub(1)?);
    paths.get(idx)?.as_str().map(str::to_string)
}

fn read_queue_path(path: &Path) -> Option<String> {
    let doc = read_small_json(path)?;
    let entries = doc.get("entries")?.as_array()?;
    entries.first()?.get("path")?.as_str().map(str::to_string)
}

/// Turns a restored track path into a safe, human-readable folder name.
/// Only a path of the file system has one: not a web address, nor a song of a plugin or a server (`remote:...`).
pub fn folder_label(raw: &str) -> Option<String> {
    let p = Path::new(raw);
    if raw.contains("://") || !p.has_root() {
        return None;
    }
    let shown = p.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(p).to_string_lossy();
    let cleaned = chilpa_chiltuipa_open::plain(&shown, MAX_SHOWN);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// One-line summary of what startup is waiting for.
pub fn waiting_message(waiting: &Waiting) -> String {
    match waiting {
        Waiting::Starting => chilpa_i18n::t("chiltuipa is still starting..."),
        Waiting::Folder(name) => chilpa_i18n::t_args("Waiting for {} to answer...", &[name]),
        Waiting::Library(user) => user.words(),
    }
}

/// Plain text lines drawn on the waiting screen (screen-reader friendly).
pub fn waiting_lines(waiting: &Waiting, command: &str) -> Vec<String> {
    let mut lines = vec!["chiltuipa".into(), String::new(), waiting_message(waiting)];
    match waiting {
        Waiting::Starting => {}
        Waiting::Folder(_) => lines.push(chilpa_i18n::t("The music folder is not answering yet.")),
        Waiting::Library(_) => lines.push(chilpa_i18n::t("The window opens as soon as the library is free.")),
    }
    lines.push(chilpa_i18n::t("Press Ctrl+Q or type :q and Enter to quit."));
    if !command.is_empty() {
        lines.push(String::new());
        lines.push(command.to_string());
    }
    lines
}

/// Writes the waiting screen to `out`.
pub fn draw_waiting(out: &mut impl Write, waiting: &Waiting, command: &str) -> std::io::Result<()> {
    let lines = waiting_lines(waiting, command);
    write!(out, "\x1b[2J\x1b[H")?;
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            write!(out, "\r\n")?;
        }
        write!(out, "{line}")?;
    }
    out.flush()
}

/// Runs `work` on a helper thread. If it completes within `after`, returns
/// `Some(value)` without calling `on_show`. Otherwise calls `on_show` once,
/// calls `on_draw` when the command line or what is waited for (`reason`) changes, polls `next_event`
/// for keys, and returns `None` if the user quits or `leave` is set. A panic of `work` goes on here, so that the
/// program does not end as if all were well.
pub fn wait_for_startup<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    mut reason: impl FnMut() -> Waiting,
    after: Duration,
    leave: &AtomicBool,
    on_show: impl FnOnce(&str),
    mut on_draw: impl FnMut(&Waiting, &str),
    mut next_event: impl FnMut(Duration) -> Option<Event>,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    let worker = std::thread::Builder::new().name("chiltuipa-start".into()).spawn(move || {
        let _ = tx.send(work());
    });
    match rx.recv_timeout(after) {
        Ok(value) => return Some(value),
        Err(RecvTimeoutError::Disconnected) => start_failed(worker),
        Err(RecvTimeoutError::Timeout) => {}
    }
    let mut waiting = reason();
    let mut asked = Instant::now();
    on_show(&waiting_message(&waiting));
    let mut input = QuitInput::default();
    let mut shown_cmd = String::new();
    on_draw(&waiting, input.line());
    loop {
        if leave.load(Ordering::Relaxed) {
            return None;
        }
        match rx.try_recv() {
            Ok(value) => return Some(value),
            Err(mpsc::TryRecvError::Disconnected) => start_failed(worker),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if asked.elapsed() >= REASON_EVERY {
            let now = reason();
            asked = Instant::now();
            if now != waiting {
                waiting = now;
                on_draw(&waiting, input.line());
            }
        }
        let step = Instant::now() + POLL_EVERY;
        if let Some(ev) = next_event(POLL_EVERY) {
            match ev {
                Event::Key(key) => {
                    if input.handle_key(key) == WaitAction::Quit {
                        return None;
                    }
                    if input.line() != shown_cmd {
                        shown_cmd = input.line().to_string();
                        on_draw(&waiting, &shown_cmd);
                    }
                }
                Event::Resize(_, _) => {
                    on_draw(&waiting, input.line());
                }
                _ => {}
            }
        }
        let now = Instant::now();
        if now < step && leave.load(Ordering::Relaxed) {
            return None;
        }
    }
}

fn start_failed(worker: std::io::Result<std::thread::JoinHandle<()>>) -> ! {
    match worker.map(std::thread::JoinHandle::join) {
        Ok(Err(why)) => std::panic::resume_unwind(why),
        Ok(Ok(())) => panic!("the start ended without an answer"),
        Err(why) => panic!("the start could not begin: {why}"),
    }
}

/// Polls crossterm for one event within `wait`.
pub fn poll_event(wait: Duration) -> Option<Event> {
    if event::poll(wait).ok()? {
        event::read().ok()
    } else {
        None
    }
}
