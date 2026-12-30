//! Starting while a music folder does not answer (#326).
//!
//! When the restored session names a track on a network share that stopped
//! answering, `Chilpa::new()` may block inside its session restore before the
//! main window is ever drawn. Running startup on a helper thread lets the
//! terminal show a clear waiting screen within two seconds naming what waits,
//! and lets Ctrl+Q, Ctrl+C, `:q` or a stop signal end the program immediately
//! even while the read stays blocked.

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How long startup waits quietly before showing the waiting screen.
/// Short enough that the first screen arrives well within two seconds even
/// when a folder hangs, and long enough that a normal start never flashes it.
pub const FIRST_SCREEN_AFTER: Duration = Duration::from_millis(800);

/// How often the waiting loop checks for a finished startup, a signal or a key.
const POLL_EVERY: Duration = Duration::from_millis(50);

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

/// Names the folder startup is most likely waiting on by reading the local
/// session file (`listenlist.json` or `queue.json`), without ever touching the
/// track path or folder itself.
pub fn waiting_target(data_dir: Option<&Path>) -> Option<String> {
    let dir = data_dir?.join("chilpa");
    let raw = read_active_path(&dir.join("listenlist.json")).or_else(|| read_queue_path(&dir.join("queue.json")))?;
    folder_label(&raw)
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
/// Remote URLs are ignored so a stream is never mislabelled as a music folder.
pub fn folder_label(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.contains("://") {
        return None;
    }
    let p = Path::new(raw);
    let shown = p.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(p).to_string_lossy();
    let cleaned = chilpa_chiltuipa_open::plain(&shown, MAX_SHOWN);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// One-line summary of what startup is waiting for.
pub fn waiting_message(target: Option<&str>) -> String {
    match target.filter(|s| !s.is_empty()) {
        Some(name) => chilpa_i18n::t_args("Waiting for {} to answer...", &[name]),
        None => chilpa_i18n::t("Waiting for a music folder to answer..."),
    }
}

/// Plain text lines drawn on the waiting screen (screen-reader friendly).
pub fn waiting_lines(target: Option<&str>, command: &str) -> Vec<String> {
    let mut lines = vec![
        "chiltuipa".into(),
        String::new(),
        waiting_message(target),
        chilpa_i18n::t("The music folder is not answering yet."),
        chilpa_i18n::t("Press Ctrl+Q or type :q and Enter to quit."),
    ];
    if !command.is_empty() {
        lines.push(String::new());
        lines.push(command.to_string());
    }
    lines
}

/// Writes the waiting screen to `out`.
pub fn draw_waiting(out: &mut impl Write, target: Option<&str>, command: &str) -> std::io::Result<()> {
    let lines = waiting_lines(target, command);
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
/// repeatedly calls `on_draw` when the command line changes, polls `next_event`
/// for keys, and returns `None` if the user quits or `leave` is set. A panic of `work` goes on here, so that the
/// program does not end as if all were well.
pub fn wait_for_startup<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    target: Option<String>,
    after: Duration,
    leave: &AtomicBool,
    on_show: impl FnOnce(&str),
    mut on_draw: impl FnMut(Option<&str>, &str),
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
    let message = waiting_message(target.as_deref());
    on_show(&message);
    let mut input = QuitInput::default();
    let mut shown_cmd = String::new();
    on_draw(target.as_deref(), input.line());
    loop {
        if leave.load(Ordering::Relaxed) {
            return None;
        }
        match rx.try_recv() {
            Ok(value) => return Some(value),
            Err(mpsc::TryRecvError::Disconnected) => start_failed(worker),
            Err(mpsc::TryRecvError::Empty) => {}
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
                        on_draw(target.as_deref(), &shown_cmd);
                    }
                }
                Event::Resize(_, _) => {
                    on_draw(target.as_deref(), input.line());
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
