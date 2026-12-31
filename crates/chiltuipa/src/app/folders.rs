//! The folders page: the folders the library is made of, and the music in
//! them by folder. Chilpa's own catalog and scanner do all of it
//! (`library_folders`, `folder`, `start_scan`, `rescan`, `forget_folder`);
//! this keeps no list of its own and writes to no music folder.
//!
//! Invariants: it is one of the pages of `pagemouse.rs`, which say what an
//! open page takes; the cursor is always on a line, and stays on the same
//! folder or song when the library is read again; a folder leaves the library
//! only after a question that is answered by a fresh `y`, and only leaves it
//! (no file is deleted, and Chilpa keeps the ratings and plays of its songs
//! for the day the folder comes back); a scan runs in the facade's own
//! thread, so no key waits for it; what did not work is said in words.

use super::App;
use chilpa_api::{Chilpa, ScanPolicy, TrackRow};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// Human-readable label for a folder's rescan schedule.
fn policy_label(policy: ScanPolicy) -> String {
    match policy {
        ScanPolicy::Manual => chilpa_i18n::t("By hand"),
        ScanPolicy::Startup => chilpa_i18n::t("At start"),
        ScanPolicy::Every12Hours => chilpa_i18n::t("Every 12 hours"),
        ScanPolicy::Every24Hours => chilpa_i18n::t("Every 24 hours"),
        ScanPolicy::Weekly => chilpa_i18n::t("Weekly"),
    }
}

/// Next schedule when cycling with `s`.
fn next_policy(policy: ScanPolicy) -> ScanPolicy {
    match policy {
        ScanPolicy::Manual => ScanPolicy::Startup,
        ScanPolicy::Startup => ScanPolicy::Every12Hours,
        ScanPolicy::Every12Hours => ScanPolicy::Every24Hours,
        ScanPolicy::Every24Hours => ScanPolicy::Weekly,
        ScanPolicy::Weekly => ScanPolicy::Manual,
    }
}

/// One line of the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// A folder of the library, as it is shown, with what the facade knows of it.
    Root { path: String, shown: String, tracks: usize, reachable: bool, scanned: bool, policy: ScanPolicy },
    /// A folder inside one.
    Dir { path: String, name: String, tracks: usize },
    /// A song.
    Song(Box<TrackRow>),
}

impl Line {
    /// What the line says; the same text is drawn and read out.
    pub fn text(&self, api: &Chilpa) -> String {
        let count = |n: &usize| api.tf("{} track", "{} tracks", *n as i64, &[&n.to_string()]);
        match self {
            // The name comes first and the path last: a narrow window cuts off the end, and folders often begin alike.
            Line::Root { path, shown, tracks, reachable, scanned, policy } => {
                let name = path.trim_end_matches(std::path::is_separator).rsplit(std::path::is_separator).next().filter(|name| !name.is_empty()).unwrap_or(path);
                let state = match (reachable, scanned) {
                    (false, _) => chilpa_i18n::t("Not found on disk"),
                    (_, false) => chilpa_i18n::t("Not checked yet"),
                    _ => count(tracks),
                };
                format!("{name} · {state} · {} · {shown}", policy_label(*policy))
            }
            Line::Dir { name, tracks, .. } => format!("{name}/ · {}", count(tracks)),
            Line::Song(row) => {
                let title = if row.title.is_empty() { row.path.rsplit(std::path::is_separator).next().unwrap_or_default().to_string() } else { row.title.clone() };
                if row.available { title } else { format!("{title} · {}", chilpa_i18n::t("File not found. r reads this folder again")) }
            }
        }
    }

    fn path(&self) -> &str {
        match self {
            Line::Root { path, .. } | Line::Dir { path, .. } => path,
            Line::Song(row) => &row.path,
        }
    }
}

/// The open page.
#[derive(Default)]
pub struct Folders {
    /// The folder shown; empty for the folders of the library.
    pub dir: String,
    pub lines: Vec<Line>,
    pub cursor: usize,
    /// The first line on screen.
    pub top: usize,
    /// What the last key did, or why it did not.
    pub notice: String,
    /// The folder a question is open about: its path, and as it is shown.
    leaving: Option<(String, String)>,
}

impl Folders {
    fn step(&mut self, direction: isize, by: usize) {
        let last = self.lines.len().saturating_sub(1) as isize;
        self.cursor = (self.cursor as isize + direction * by as isize).clamp(0, last) as usize;
    }

    /// Puts the cursor on this folder or song, when the page shows it.
    pub(super) fn select(&mut self, path: &str) {
        if let Some(at) = self.lines.iter().position(|line| line.path() == path) {
            self.cursor = at;
        }
    }

    pub fn asking(&self) -> bool {
        self.leaving.is_some()
    }

    /// The open question, or nothing. The keys come first: a narrow window cuts off the end.
    pub fn question(&self) -> String {
        self.leaving.as_ref().map(|(_, shown)| chilpa_i18n::t_args("Take this folder out of the library? y yes, n no. Its files stay where they are: {}", &[shown])).unwrap_or_default()
    }
}

/// The words for a reading of the library that came to no good end.
pub(super) fn reading_stopped(error: &str) -> String {
    chilpa_i18n::t_args("Reading the library stopped: {}", &[error])
}

impl App {
    /// Reads the folders of the library and opens the page.
    pub fn open_folders(&mut self) {
        if self.folders.is_some() && self.sheet.is_none() {
            return;
        }
        self.close_pages();
        self.notice.clear();
        self.folders = Some(Folders::default());
        self.folders_seen = self.api.scan_revision();
        self.folders_read(String::new());
    }

    /// The title of the page: the folder shown, or the library's folders.
    pub fn folders_title(&self) -> String {
        match self.folders.as_ref().map(|f| f.dir.as_str()) {
            Some(dir) if !dir.is_empty() => dir.to_string(),
            _ => chilpa_i18n::t("Library folders"),
        }
    }

    fn folder_lines(&mut self, dir: &str) -> Vec<Line> {
        if dir.is_empty() {
            let known = self.api.reader().map(|r| r.folder("")).unwrap_or_default();
            return self
                .api
                .library_folders()
                .into_iter()
                .map(|f| Line::Root {
                    tracks: known.folders.iter().find(|k| k.path == f.path).map_or(0, |k| k.tracks),
                    shown: f.shown,
                    path: f.path,
                    reachable: f.reachable,
                    scanned: f.last_scan.is_some(),
                    policy: f.scan_policy,
                })
                .collect();
        }
        let view = self.api.reader().map(|r| r.folder(dir)).unwrap_or_default();
        let dirs = view.folders.into_iter().filter(|f| !f.file).map(|f| Line::Dir { path: f.path, name: f.name, tracks: f.tracks });
        dirs.chain(view.tracks.into_iter().map(|row| Line::Song(Box::new(row)))).collect()
    }

    /// Shows `dir`. The cursor is on its first line, or, when it is the folder already shown, stays on
    /// the line it was on.
    fn folders_read(&mut self, dir: String) {
        let mut lines = self.folder_lines(&dir);
        let mut dir = dir;
        // A folder that left the library while it was shown: the folders of the library again.
        if lines.is_empty() && self.folders.as_ref().is_some_and(|page| page.dir == dir) {
            dir.clear();
            lines = self.folder_lines("");
        }
        let Some(page) = self.folders.as_mut() else { return };
        let at = if page.dir == dir { page.cursor } else { 0 };
        let on = page.lines.get(page.cursor).filter(|_| page.dir == dir).map(|line| line.path().to_string());
        page.cursor = on.and_then(|path| lines.iter().position(|line| line.path() == path)).unwrap_or(at.min(lines.len().saturating_sub(1)));
        if page.leaving.as_ref().is_some_and(|(path, _)| !lines.iter().any(|line| line.path() == path)) {
            page.leaving = None;
        }
        // Said as well as drawn: an empty page has no row a screen reader could read.
        if lines.is_empty() && !dir.is_empty() {
            page.notice = chilpa_i18n::t("No music here. Left goes up.");
        }
        (page.lines, page.dir) = (lines, dir);
    }

    /// Handles a key while the page is open. A held key only moves.
    pub(super) fn folders_key(&mut self, event: KeyEvent) {
        let Some(page) = &mut self.folders else { return };
        if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        if page.asking() {
            return match event.code {
                KeyCode::Char('y' | 'Y') => self.folders_forget(),
                KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                    page.leaving = None;
                    page.notice = chilpa_i18n::t("Kept");
                }
                _ => {}
            };
        }
        page.notice.clear();
        match event.code {
            KeyCode::Down | KeyCode::Char('j') => page.step(1, 1),
            KeyCode::Up | KeyCode::Char('k') => page.step(-1, 1),
            KeyCode::PageDown => page.step(1, self.room.max(1)),
            KeyCode::PageUp => page.step(-1, self.room.max(1)),
            KeyCode::Home => page.cursor = 0,
            KeyCode::End => page.cursor = page.lines.len().saturating_sub(1),
            _ if event.kind == KeyEventKind::Repeat => {}
            KeyCode::Esc => self.folders = None,
            KeyCode::Left | KeyCode::Backspace | KeyCode::Char('h') => self.folders_up(),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => self.folders_enter(),
            KeyCode::Char('a') => self.open_command("add "),
            KeyCode::Char('r') => self.folders_rescan_one(),
            KeyCode::Char('R') => self.folders_rescan(),
            KeyCode::Char('s') => self.folders_cycle_policy(),
            KeyCode::Char('d') | KeyCode::Delete => match page.lines.get(page.cursor) {
                Some(Line::Root { path, shown, .. }) => page.leaving = Some((path.clone(), shown.clone())),
                Some(_) => page.notice = chilpa_i18n::t("Only a whole folder of the library can be taken out; go up with the Left key"),
                None => {}
            },
            _ => {}
        }
    }

    /// One folder up, with the cursor on the folder that was left; from the folders of the library, closes the page.
    fn folders_up(&mut self) {
        let Some(page) = &self.folders else { return };
        if page.dir.is_empty() {
            self.folders = None;
            return;
        }
        let came_from = page.dir.clone();
        let is_root = self.api.library_folders().iter().any(|f| f.path == came_from);
        let parent = std::path::Path::new(&came_from).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        self.folders_read(if is_root { String::new() } else { parent });
        if let Some(page) = &mut self.folders {
            page.cursor = page.lines.iter().position(|line| line.path() == came_from).unwrap_or(0);
        }
    }

    /// A folder opens; a song plays, with the songs of its folder as the queue.
    fn folders_enter(&mut self) {
        let Some(page) = &self.folders else { return };
        match page.lines.get(page.cursor) {
            Some(Line::Root { path, .. } | Line::Dir { path, .. }) => {
                let path = path.clone();
                self.folders_read(path);
            }
            Some(Line::Song(row)) if !row.available => {
                if let Some(page) = &mut self.folders {
                    page.notice = chilpa_i18n::t("File not found. r reads this folder again");
                }
            }
            Some(Line::Song(_)) => {
                let before = page.lines[..page.cursor].iter().filter(|line| matches!(line, Line::Song(_))).count();
                let rows: Vec<TrackRow> = page.lines.iter().filter_map(|line| if let Line::Song(row) = line { Some((**row).clone()) } else { None }).collect();
                self.notice.clear();
                self.start_song(&rows, before);
            }
            None => {}
        }
    }

    /// Reads only the selected folder (or the library folder containing the current view) again.
    fn folders_rescan_one(&mut self) {
        let target = self.folders.as_ref().and_then(|page| match page.lines.get(page.cursor) {
            Some(Line::Root { path, .. }) => Some(path.clone()),
            _ if !page.dir.is_empty() => {
                let current = std::path::Path::new(&page.dir);
                self.api
                    .library_folders()
                    .into_iter()
                    .filter(|f| current.starts_with(&f.path))
                    .max_by_key(|f| f.path.len())
                    .map(|f| f.path)
            }
            _ => None,
        });
        let Some(root) = target else {
            return self.folders_rescan();
        };
        if self.api.scan_status().can_resume {
            self.api.dismiss_scan_status();
        }
        self.rescanning = self.api.start_scan(std::path::Path::new(&root));
        let said = if self.rescanning { chilpa_i18n::t("Reading this folder again") } else { self.scan_failure() };
        if let Some(page) = &mut self.folders {
            page.notice = said;
        }
    }

    /// Reads every folder of the library again, in Chilpa's scanner.
    fn folders_rescan(&mut self) {
        let said = self.rescan_library();
        if let Some(page) = &mut self.folders {
            page.notice = said;
        }
    }

    /// Reads every folder of the library again, and what to say about it.
    pub(super) fn rescan_library(&mut self) -> String {
        // A reading that was cut off (the program was ended) would refuse every other one; this one reads all it had left.
        if self.api.scan_status().can_resume {
            self.api.dismiss_scan_status();
        }
        self.rescanning = self.api.rescan();
        if self.rescanning { chilpa_i18n::t("Reading the folders of the library again") } else { self.scan_failure() }
    }

    /// Cycles the selected library folder's scan schedule and saves it to Chilpa's settings.
    fn folders_cycle_policy(&mut self) {
        let Some(page) = &self.folders else { return };
        let Some(Line::Root { path, policy, .. }) = page.lines.get(page.cursor) else {
            if let Some(page) = &mut self.folders {
                if !page.lines.is_empty() {
                    page.notice = chilpa_i18n::t("Only a whole folder of the library can change its schedule; go up with the Left key");
                }
            }
            return;
        };
        let (path, next) = (path.clone(), next_policy(*policy));
        if self.api.set_folder_scan_policy(&path, next.key()) {
            let saved = crate::overlay::save_scan_policy(&path, next.key());
            let label = policy_label(next);
            let dir = self.folders.as_ref().map(|p| p.dir.clone()).unwrap_or_default();
            self.folders_read(dir);
            if let Some(page) = &mut self.folders {
                page.notice = match saved {
                    Ok(()) => chilpa_i18n::t_args("Read again: {}", &[&label]),
                    Err(why) => chilpa_i18n::t_args("Read again: {} (settings not saved: {})", &[&label, &why.to_string()]),
                };
            }
        } else {
            let why = self.scan_failure();
            if let Some(page) = &mut self.folders {
                page.notice = why;
            }
        }
    }

    /// The question was answered with yes: the folder leaves the library.
    fn folders_forget(&mut self) {
        let Some((path, shown)) = self.folders.as_mut().and_then(|page| page.leaving.take()) else { return };
        // The facade finds the folder by this text; a name it could not read whole may stand for another one.
        let done = !path.contains(char::REPLACEMENT_CHARACTER) && self.api.forget_folder(&path);
        let mut said = if done { chilpa_i18n::t_args("Out of the library, its files are where they were: {}", &[&shown]) } else { self.scan_failure() };
        // A song belongs to the folder that read it last: a folder of the library inside this one reads its own again.
        let inside = std::path::Path::new(&path);
        if done && self.api.library_folders().iter().any(|f| std::path::Path::new(&f.path).starts_with(inside)) {
            self.rescanning = self.api.rescan();
            said = format!("{said}. {}", chilpa_i18n::t("The folders inside it that are still in the library are read again"));
        }
        self.folders_read(String::new());
        if done {
            self.reload();
        }
        if let Some(page) = &mut self.folders {
            page.notice = said;
        }
    }

    /// The facade's own words for why a scan or a removal did not happen.
    fn scan_failure(&mut self) -> String {
        let status = self.api.scan_status().error.clone();
        [status, self.api.now_playing().error.clone()].into_iter().find(|why| !why.is_empty()).unwrap_or_else(|| chilpa_i18n::t("The library could not be changed"))
    }

    /// Reads the page again when a scan has changed what the library holds, and says when a reading of the
    /// whole library is over; true when something changed.
    pub(super) fn folders_tick(&mut self) -> bool {
        let mut changed = false;
        if self.rescanning && !self.busy_typing() && !self.api.scan_status().running {
            self.rescanning = false;
            let status = self.api.scan_status();
            let (error, read, same) = (status.error.clone(), status.summary.read, status.summary.unchanged.to_string());
            self.notice = if error.is_empty() { self.api.tf("The library was read again: {} file read, {} unchanged", "The library was read again: {} files read, {} unchanged", read as i64, &[&read.to_string(), &same]) } else { reading_stopped(&error) };
            if let Some(page) = &mut self.folders {
                page.notice.clear();
            }
            changed = true;
        }
        let Some(page) = &self.folders else { return changed };
        let revision = self.api.scan_revision();
        if revision == self.folders_seen {
            return changed;
        }
        self.folders_seen = revision;
        let dir = page.dir.clone();
        self.folders_read(dir);
        true
    }

    /// Whether a key opens the page: T, wherever a list has the keys. It is asked before the facade's table, because
    /// Chilpa's vi keymap takes Shift+T for itself; the second key of a sequence ("gT", the previous tab) is
    /// left to the facade.
    pub(super) fn opens_folders(&self, event: &KeyEvent) -> bool {
        let letter = matches!(event.code, KeyCode::Char('T')) && (event.modifiers - KeyModifiers::SHIFT).is_empty() || event.code == KeyCode::Char('t') && event.modifiers == KeyModifiers::SHIFT;
        letter && event.kind == KeyEventKind::Press && self.menu.is_none() && self.sheet.is_none() && !self.pending_z && !self.rating_waits()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_reading_that_stopped_is_said_so() {
        assert_eq!(super::reading_stopped("the disk is full"), "Reading the library stopped: the disk is full");
    }
}
