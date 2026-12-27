//! The pages that lie over the tab (settings, outputs, plugins, music servers, folders) as one kind of thing: which one is
//! open, that there is never a second one under it, and what the keys and the mouse do to it.
//!
//! Invariants: at most one of these pages is open; it takes every key but the global ones and volume and mute
//! (`page_passes`), so nothing under it is played, rated, moved or changed by a key; when what lies
//! under it changes (another tab, another page of the tab, the queue), it is closed; the mouse does only what the page's own keys do
//! (a click is the arrow keys to that row, a second click is Enter, the wheel is the arrow keys), and
//! goes through the same key functions; a click never answers or cancels a question, which waits for
//! its own keys; a second click counts only on the row that is already selected, because the page may
//! have moved a line between the two.

use super::App;
use chilpa_api::{Pressed, Scope};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// What a key may still do in the immersive view when a page lies under it.
fn over_a_page(action: &str) -> bool {
    action.starts_with("focus.")
        || matches!(
            action,
            "playback.toggle" | "playback.next" | "playback.prev" | "playback.volumeUp" | "playback.volumeDown" | "playback.mute"
                | "playback.seekForward" | "playback.seekBack" | "ui.focusMode" | "ui.escape" | "ui.showShortcuts" | "commands.open"
        )
}

impl App {
    /// Closes every page that lies over the tab, and what else is open over it (the cover view too), before another page opens.
    pub(super) fn close_pages(&mut self) {
        self.leave_page();
        self.sheet = None;
        self.menu = None;
        self.picker = None;
        self.confirm = None;
        self.queue = None;
        self.immersive = false;
        self.pending_tune = None;
        if std::mem::take(&mut self.rating.waiting) {
            self.notice.clear();
        }
    }

    /// Closes the open page, and the sheet above it, because what lies under it is about to change and must be seen.
    pub(super) fn leave_page(&mut self) {
        self.question_seen = false;
        if self.settings.is_none() && self.outputs.is_none() && self.plugins.is_none() && self.servers_page.is_none() && self.folders.is_none() && self.blocklist.is_none() && self.radio_page.is_none() {
            return;
        }
        if self.outputs.is_some() {
            self.close_outputs();
        }
        if self.servers_page.is_some() {
            self.close_servers();
        }
        if self.plugins.is_some() {
            self.close_plugins();
        }
        self.settings = None;
        self.folders = None;
        self.blocklist = None;
        self.radio_page = None;
        self.sheet = None;
    }

    /// Whether the open page is reading text or waiting for an answer.
    fn page_reads(&self) -> bool {
        self.page_asks()
            || self.settings.as_ref().is_some_and(|p| p.mode() != chilpa_settings::Mode::List)
            || self.servers_page.as_ref().is_some_and(|p| *p.mode() != chilpa_serverlist::Mode::List)
            || self.plugins.as_ref().is_some_and(|p| p.typing())
            || self.blocklist.as_ref().is_some_and(|p| p.typing)
            || self.radio_page.as_ref().is_some_and(|p| p.typing())
    }

    /// Whether a key leaves the open page alone. These are the global keys: the quit chords, so the program can
    /// always be left, and the keys of the command line and of the keys sheet, unless the settings or the servers page
    /// has a text or an answer to read, or another page is typing. A question of the plugins page lets them through.
    pub fn page_passes(&mut self, event: &KeyEvent) -> bool {
        if event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL {
            return true;
        }
        let chord = event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        // A letter or a digit is never asked of the keymap here: it could be the first half of a sequence.
        let sign = matches!(event.code, KeyCode::F(_)) || matches!(event.code, KeyCode::Char(c) if !c.is_alphanumeric());
        // A question of the plugins page holds back volume and mute, but not these keys.
        let reads = self.page_reads() && !self.plugins.as_ref().is_some_and(|p| p.asking() && !p.typing());
        if !chord && (!sign || reads) {
            return false;
        }
        match self.pressed(if self.immersive { Scope::Immersive } else { Scope::Window }, event) {
            Pressed::Run(action) => action == "nav.quit" || (!reads && matches!(action, "commands.open" | "ui.showShortcuts")),
            _ => false,
        }
    }

    /// Whether `event` matches the listener's binding for volume up, volume down, mute or immersive view,
    /// without touching any pending key sequence.
    fn page_shortcut_action(&mut self, event: &KeyEvent) -> Option<&'static str> {
        let pressed = crate::keys::shown(event)?;
        ["playback.volumeUp", "playback.volumeDown", "playback.mute", "ui.focusMode"]
            .into_iter()
            .find(|id| self.api.shortcut_shown(id) == pressed)
    }

    /// Whether the open page itself claims `event` (called only when `!self.page_reads()`).
    fn page_uses_key(&self, event: &KeyEvent) -> bool {
        let no_chord = !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if self.settings.is_some() {
            no_chord && matches!(
                event.code,
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
                    | KeyCode::Left | KeyCode::Right | KeyCode::Enter | KeyCode::Esc | KeyCode::Char('j' | 'k' | 'q' | '/')
            )
        } else if self.outputs.is_some() {
            no_chord && matches!(
                event.code,
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
                    | KeyCode::Enter | KeyCode::Esc | KeyCode::Char('j' | 'k')
            )
        } else if self.plugins.is_some() {
            no_chord && matches!(
                event.code,
                KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right | KeyCode::PageUp | KeyCode::PageDown
                    | KeyCode::Home | KeyCode::End | KeyCode::Tab | KeyCode::Enter | KeyCode::Delete | KeyCode::Esc
                    | KeyCode::Backspace | KeyCode::Char('j' | 'k' | 'e' | 'u' | 'i' | 'U' | 'c' | 's' | 'z' | 'R' | '/' | ' ' | '1' | '2' | '3' | 'a' | 'r')
            )
        } else if self.folders.is_some() {
            no_chord && matches!(
                event.code,
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
                    | KeyCode::Esc | KeyCode::Left | KeyCode::Backspace | KeyCode::Enter | KeyCode::Right | KeyCode::Delete
                    | KeyCode::Char('j' | 'k' | 'h' | 'l' | 'a' | 'r' | 'd')
            )
        } else if self.blocklist.is_some() {
            no_chord && matches!(
                event.code,
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
                    | KeyCode::Esc | KeyCode::Right | KeyCode::Tab | KeyCode::Left | KeyCode::BackTab | KeyCode::Delete
                    | KeyCode::Char('/' | 'u' | 'x' | 'C' | 's')
            )
        } else if let Some(page) = &self.radio_page {
            radio_uses_key(page, event)
        } else {
            no_chord && matches!(
                event.code,
                KeyCode::Up | KeyCode::Down | KeyCode::Esc | KeyCode::Char('j' | 'k' | 'a' | 's' | 'd' | 'x' | 'q')
            )
        }
    }

    /// Whether one of these pages is what the listener sees; a sheet (the help, the lyrics) or the immersive view
    /// opened from it lies above it.
    pub fn page_over(&self) -> bool {
        !self.immersive && self.sheet.is_none() && self.any_page()
    }

    fn any_page(&self) -> bool {
        self.settings.is_some() || self.outputs.is_some() || self.plugins.is_some() || self.servers_page.is_some() || self.folders.is_some() || self.blocklist.is_some() || self.radio_page.is_some()
    }

    /// Whether the immersive view covers one of these pages: the page is not seen, and the list under it even less.
    pub(super) fn page_beneath(&self) -> bool {
        self.immersive && self.sheet.is_none() && self.any_page()
    }

    /// A key in the immersive view over a page: only what is meant for the view and for what plays. The page and the
    /// list under it are not seen, so nothing there is played, rated, moved or changed.
    pub(super) fn beneath_key(&mut self, event: &KeyEvent, chord: bool) {
        let plain = event.modifiers.is_empty();
        if !chord {
            if event.code == KeyCode::Esc && plain {
                return self.run("ui.escape", &serde_json::Value::Null);
            }
            if self.immersive_radio_key(event) {
                return;
            }
        }
        let mut pressed = self.pressed(Scope::Immersive, event);
        if pressed == Pressed::Pass && !self.every_key {
            if let Some(other) = crate::keys::same_byte(event) {
                pressed = self.pressed(Scope::Immersive, &other);
            }
        }
        self.chord = pressed == Pressed::Taken;
        match pressed {
            Pressed::Run("ui.focusMode" | "playback.mute" | "playback.toggle") if event.kind != KeyEventKind::Press => {}
            Pressed::Run(action) if over_a_page(action) => {
                self.notice.clear();
                for _ in 0..self.api.key_repeat() {
                    self.run(action, &serde_json::Value::Null);
                }
            }
            Pressed::Pass if plain && matches!(event.code, KeyCode::Left | KeyCode::Backspace) => {
                self.run("ui.escape", &serde_json::Value::Null);
            }
            _ => {}
        }
    }

    /// Whether the open page waits for an answer to a question.
    pub(super) fn page_asks(&self) -> bool {
        self.settings.as_ref().is_some_and(|p| p.mode() == chilpa_settings::Mode::Ask) || self.plugins.as_ref().is_some_and(|p| p.asking())
            || self.servers_page.as_ref().is_some_and(|p| p.asking()) || self.folders.as_ref().is_some_and(|p| p.asking()) || self.blocklist.as_ref().is_some_and(|p| p.asking())
            || self.radio_page.as_ref().is_some_and(|p| p.asking())
    }

    /// Whether the listener is in the middle of something that takes the keys: a line being typed, a choice, a question,
    /// a sign-in. What arrives by itself then waits, or the next letters would be keys of another page.
    pub(super) fn busy_typing(&self) -> bool {
        self.command.is_some()
            || self.picker.is_some()
            || self.asks()
            || self.blocklist.as_ref().is_some_and(|p| p.typing)
            || self.radio_page.as_ref().is_some_and(|p| p.typing())
            || self.settings.as_ref().is_some_and(|p| p.mode() != chilpa_settings::Mode::List)
            || self.servers_page.as_ref().is_some_and(|p| *p.mode() != chilpa_serverlist::Mode::List)
            || self.plugins.as_ref().is_some_and(|p| p.typing() || p.in_settings())
    }

    /// Whether any yes/no question is open: a setting, a plugin, a server, a folder, or the delete of a playlist.
    pub fn asks(&self) -> bool {
        self.page_asks() || self.confirm.is_some()
    }

    /// Whether a key may go to the open question. No (`n`, Escape) always may. Everything else, and so every yes,
    /// only as a fresh press after a frame that showed the question: a key typed ahead, one that came in the same
    /// batch, or a held one answers nothing.
    pub(super) fn may_answer(&mut self, event: &KeyEvent) -> bool {
        let seen = std::mem::take(&mut self.question_seen);
        matches!(event.code, KeyCode::Esc | KeyCode::Char('n' | 'N')) || (seen && event.kind == KeyEventKind::Press)
    }

    /// Whether a key ends the program: the quit chords and Ctrl+C. No page, choice or question takes them.
    pub(super) fn quits(&mut self, event: &KeyEvent) -> bool {
        if event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL {
            return true;
        }
        event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && self.pressed(if self.immersive { Scope::Immersive } else { Scope::Window }, event) == Pressed::Run("nav.quit")
    }

    /// The same key as from the keyboard, for the mouse.
    fn page_key(&mut self, code: KeyCode) {
        self.page_press(KeyEvent::from(code));
    }

    /// The key as the open page takes it.
    pub(super) fn page_press(&mut self, event: KeyEvent) {
        if self.page_asks() && !self.may_answer(&event) {
            return;
        }
        if !self.page_reads() && event.kind != KeyEventKind::Release && !self.page_uses_key(&event) {
            if let Some(action) = self.page_shortcut_action(&event) {
                if !matches!(action, "playback.mute" | "ui.focusMode") || event.kind == KeyEventKind::Press {
                    self.run(action, &serde_json::Value::Null);
                }
                return;
            }
        }
        if self.settings.is_some() {
            self.settings_key(event);
        } else if self.outputs.is_some() {
            self.outputs_key(event);
        } else if self.plugins.is_some() {
            self.plugins_key(event);
        } else if self.folders.is_some() {
            self.folders_key(event);
        } else if self.blocklist.is_some() {
            self.blacklist_key(event);
        } else if self.radio_page.is_some() {
            self.radio_key(event);
        } else {
            self.servers_key(event);
        }
    }

    /// Which lines of the open page as it was drawn are rows, and which one is selected.
    fn page_lines(&mut self) -> (Vec<bool>, Option<usize>) {
        let room = self.pointer.map.list.map_or(0, |list| usize::from(list.area.height));
        if let Some(page) = &mut self.settings {
            let (lines, at) = page.lines(room);
            (lines.iter().map(|l| matches!(l, chilpa_settings::Line::Row { .. })).collect(), at)
        } else if let Some(page) = &mut self.outputs {
            let (lines, at) = page.lines(room);
            (lines.iter().map(|l| matches!(l, chilpa_outputs::Line::Row { .. })).collect(), at)
        } else if let Some(page) = &mut self.plugins {
            let (lines, at) = page.lines(room);
            (
                lines
                    .iter()
                    .map(|l| {
                        matches!(
                            l,
                            chilpa_plugins::Line::Row { .. }
                                | chilpa_plugins::Line::Form(
                                    chilpa_plugins::form::FormLine::Text { .. }
                                        | chilpa_plugins::form::FormLine::Secret { .. }
                                        | chilpa_plugins::form::FormLine::Toggle { .. }
                                        | chilpa_plugins::form::FormLine::Select { .. }
                                        | chilpa_plugins::form::FormLine::Copy { .. }
                                        | chilpa_plugins::form::FormLine::Link { .. }
                                        | chilpa_plugins::form::FormLine::Button { .. }
                                )
                        )
                    })
                    .collect(),
                at,
            )
        } else if let Some(page) = &self.folders {
            (page.lines.iter().skip(page.top).take(room).map(|_| true).collect(), page.cursor.checked_sub(page.top))
        } else if let Some(page) = &self.blocklist {
            (page.rows.iter().skip(page.top).take(room).map(|_| true).collect(), page.cursor.checked_sub(page.top))
        } else if let Some(page) = &self.radio_page {
            match &page.mode {
                super::radio::RadioMode::List | super::radio::RadioMode::ConfirmRemove => {
                    (self.stations.items.iter().skip(page.top).take(room).map(|_| true).collect(), page.cursor.checked_sub(page.top))
                }
                super::radio::RadioMode::SearchResults { rows, cursor, top, .. } => {
                    (rows.iter().skip(*top).take(room).map(|_| true).collect(), cursor.checked_sub(*top))
                }
                _ => (Vec::new(), None),
            }
        } else {
            (Vec::new(), None)
        }
    }

    /// A click on a line of the open page: the cursor goes there; `open` is a second click, which is Enter
    /// when the cursor was already there. A heading or a note is no row and does nothing.
    pub(super) fn page_click(&mut self, line: usize, open: bool) {
        if let Some(page) = &self.servers_page {
            // A server takes several lines; the second click on a library ticks it, because Enter there adds the server.
            let (Some(at), Some(row)) = (page.selected(), self.servers_lines.get(line).copied().flatten()) else { return };
            let second = if page.ticks() { KeyCode::Char(' ') } else { KeyCode::Enter };
            for _ in 0..row.abs_diff(at) {
                self.page_key(if row > at { KeyCode::Down } else { KeyCode::Up });
            }
            if open && row == at {
                self.page_key(second);
            }
            return;
        }
        // A search that is being typed is finished first, as Enter does, or the page would not take the arrows.
        if self.settings.as_ref().is_some_and(|p| p.mode() == chilpa_settings::Mode::Search) {
            self.page_key(KeyCode::Enter);
        }
        let (rows, Some(at)) = self.page_lines() else { return };
        if !rows.get(line).copied().unwrap_or(false) {
            return;
        }
        if line == at {
            if open {
                self.page_key(KeyCode::Enter);
            }
            return;
        }
        let steps = rows[line.min(at)..line.max(at)].iter().filter(|row| **row).count();
        for _ in 0..steps {
            self.page_key(if line > at { KeyCode::Down } else { KeyCode::Up });
        }
    }

    /// The wheel over the open page. A question of the settings page is left alone (any key but `y` cancels
    /// it); the plugins page is scrolled by it, because what a plugin asks must be read to the end.
    pub(super) fn page_wheel(&mut self, rows: i32) {
        if self.settings.as_ref().is_some_and(|p| p.mode() != chilpa_settings::Mode::List)
            || self.servers_page.as_ref().is_some_and(|p| p.selected().is_none())
            || self.radio_page.as_ref().is_some_and(|p| p.typing() || p.asking())
            || self.plugins.as_ref().is_some_and(|p| p.typing())
        {
            return;
        }
        for _ in 0..rows.unsigned_abs() {
            self.page_key(if rows > 0 { KeyCode::Down } else { KeyCode::Up });
        }
    }
}

fn radio_uses_key(page: &super::radio::RadioPage, event: &KeyEvent) -> bool {
    let plain = event.modifiers.is_empty();
    let alt = event.modifiers == KeyModifiers::ALT;
    let shift = event.modifiers == KeyModifiers::SHIFT;
    match &page.mode {
        super::radio::RadioMode::List => match event.code {
            KeyCode::Esc | KeyCode::Left | KeyCode::Enter | KeyCode::Delete => plain,
            KeyCode::Down | KeyCode::Up => plain || alt,
            KeyCode::Char('j' | 'k' | 'a' | 'e' | 'r' | 'd' | '/' | 's' | ' ') => plain,
            KeyCode::Char('A') => shift || plain,
            _ => false,
        },
        super::radio::RadioMode::SearchResults { .. } => match event.code {
            KeyCode::Esc | KeyCode::Left | KeyCode::Down | KeyCode::Up | KeyCode::Enter => plain,
            KeyCode::Char('j' | 'k' | '/' | 's' | 'a') => plain,
            _ => false,
        },
        _ => true,
    }
}
