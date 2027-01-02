//! What a key does: the facade's table first, then the keys every list
//! answers to whatever the keymap, then the window's own double presses.
//!
//! Invariants: while a command line is open every key goes to it and
//! nothing else, and then an open page (settings, outputs, plugins, servers, folders, blacklist, radio)
//! routes every key through the single contract in `pagemouse.rs`; Escape never reaches the facade's table when nothing is
//! open (it goes back a page instead); a printable character with Ctrl+Alt held (AltGr) is text while a line
//! of text is typed; the keys added here are never
//! written into Chilpa's keymap.

use super::App;
use crate::keys;
use chilpa_api::{Pressed, Scope};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::Value;
use std::time::{Duration, Instant};

impl App {
    /// Whether a line of text takes the keys: the command line, the name of a playlist, the search of the settings,
    /// a field of the servers page.
    fn types_text(&self) -> bool {
        self.command.is_some()
            || self.blocklist.as_ref().is_some_and(|page| page.typing)
            || self.picker.is_some()
            || self.finding
            || self.settings.as_ref().is_some_and(|page| matches!(page.mode(), chilpa_chiltuipa_settings::Mode::Search | chilpa_chiltuipa_settings::Mode::Type))
            || self.servers_page.as_ref().is_some_and(|page| page.typing())
            || self.radio_page.as_ref().is_some_and(|page| page.typing())
            || self.plugins.as_ref().is_some_and(|page| page.typing())
    }

    /// AltGr is Ctrl+Alt to some terminals: `@`, `{` or `€` then come with both held. In a line of text such a
    /// character is what was typed, unless the keymap has the chord for quitting.
    fn without_altgr(&mut self, mut event: KeyEvent) -> KeyEvent {
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        let printable = matches!(event.code, KeyCode::Char(c) if !c.is_control());
        if printable && event.modifiers.contains(altgr) && self.types_text() && !self.quits(&event) {
            event.modifiers -= altgr;
        }
        event
    }

    pub fn key(&mut self, event: KeyEvent) {
        let _keep = crate::services::Keeping::new();
        self.last_input = Some(std::time::Instant::now());
        self.stop_intro();
        self.intro_line.clear();
        let event = self.without_altgr(event);
        if self.hang_key(&event) {
            return;
        }
        if self.reader.on {
            let typing = self.types_text();
            self.reader.key(&event, typing);
            // What was said for the key before is over; a question that waits for a key stays.
            if !self.rating_waits() {
                self.notice.clear();
            }
        }
        self.pointer.still = false;
        let chord = std::mem::take(&mut self.chord);
        if crate::boss::is_toggle(&event) {
            self.boss = if self.boss.is_some() {
                None
            } else {
                self.command = None;
                Some(crate::boss::Boss::new())
            };
            return;
        }
        if self.command.is_some() {
            return self.type_command(event);
        }
        if let Some(boss) = &mut self.boss {
            match boss.handle_key(event) {
                crate::boss::Action::Exit => self.boss = None,
                crate::boss::Action::OpenCommand => self.open_command(""),
                crate::boss::Action::Stay => {}
            }
            return;
        }
        if self.play.asking_words() {
            return self.play_answer(event);
        }
        let event = if chord || self.rating_waits() || self.playlist_asks() { event } else { self.vi_letter_as_arrow(event) };
        // An open page routes every key through the single contract in `pagemouse.rs`.
        if self.page_over() {
            return self.page_dispatch(event, chord);
        }
        if self.page_beneath() && !self.playlist_asks() && !self.quits(&event) {
            return self.beneath_key(&event, chord);
        }
        if self.finding && !self.quits(&event) {
            return self.finding_key(event);
        }
        if self.playlist_asks() && !self.quits(&event) {
            return if self.picker.is_some() { self.picker_key(event) } else { self.confirm_key(event) };
        }
        if !chord && self.opens_folders(&event) {
            return self.open_folders();
        }
        let pending_z = std::mem::take(&mut self.pending_z);
        if self.rating_chord(&event) {
            return;
        }
        let plain = event.modifiers.is_empty();
        // Escape goes back when nothing else is open; the facade's own
        // meaning (closing what is open) is run first.
        if event.code == KeyCode::Esc && plain {
            if self.drop_marks() {
                return;
            }
            return self.back_or_close();
        }
        if !chord && (self.shelf_key(&event) || self.home_view_key(&event) || self.begin_key(&event) || self.immersive_radio_key(&event)) {
            return;
        }
        let scope = if self.immersive { Scope::Immersive } else { Scope::Window };
        let mut pressed = self.pressed(scope, &event);
        if pressed == Pressed::Pass && !self.every_key {
            if let Some(other) = keys::same_byte(&event) {
                pressed = self.pressed(scope, &other);
            }
        }
        self.chord = pressed == Pressed::Taken;
        let follow_key = self.lyrics_paused() && !chord && self.menu.is_none() && event.code == KeyCode::Char('f') && plain && !self.bound_by_hand('f');
        match pressed {
            Pressed::Run("list.favorite") if follow_key => {
                let _ = self.lyrics_follow();
            }
            Pressed::Run(action) if !chord && self.shelf_action(action) => {}
            Pressed::Run("ui.focusMode") if event.kind != KeyEventKind::Press => {}
            Pressed::Run(action) => {
                self.notice.clear();
                for _ in 0..self.api.key_repeat() {
                    self.run(action, &Value::Null);
                }
            }
            Pressed::Taken => {}
            Pressed::Pass if follow_key => {
                let _ = self.lyrics_follow();
            }
            Pressed::Pass if event.code == KeyCode::Char('c') && event.modifiers == KeyModifiers::CONTROL => {
                self.ctrl_c_press();
            }
            Pressed::Pass if self.marking_key(&event) => {}
            Pressed::Pass if self.queue_edit_key(&event) => {}
            Pressed::Pass if self.playlist_edit_key(&event) => {}
            Pressed::Pass => self.extra_key(&event, pending_z),
        }
    }

    /// The keys every list answers to whatever the keymap, when the keymap
    /// has no use of its own for them. Never written into Chilpa's keymap.
    fn extra_key(&mut self, event: &KeyEvent, pending_z: bool) {
        let plain = event.modifiers.is_empty();
        let letter = !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let list = |app: &mut App, step: &str| {
            app.notice.clear();
            app.run(&format!("list.{step}"), &Value::Null);
        };
        match event.code {
            KeyCode::Up if plain => list(self, "up"),
            KeyCode::Down if plain => list(self, "down"),
            KeyCode::PageUp if plain => list(self, "pageUp"),
            KeyCode::PageDown if plain => list(self, "pageDown"),
            KeyCode::Home if plain => list(self, "first"),
            KeyCode::End if plain => list(self, "last"),
            KeyCode::Enter if plain => list(self, "play"),
            // The vi keymap has no key for the way forward (its `l` is Right now); these three are the ones Chilpa's
            // other keymaps have. A terminal without a keyboard protocol sends Tab for Ctrl+I.
            KeyCode::Right if event.modifiers == KeyModifiers::ALT => self.run("nav.forward", &Value::Null),
            KeyCode::Left if event.modifiers == KeyModifiers::ALT => self.run("nav.back", &Value::Null),
            KeyCode::Char('i') if event.modifiers == KeyModifiers::CONTROL => self.run("nav.forward", &Value::Null),
            KeyCode::Right if plain => list(self, "open"),
            KeyCode::Left | KeyCode::Backspace if plain => self.back_or_close(),
            KeyCode::Tab if plain && self.sheet.is_none() => self.group(1),
            KeyCode::BackTab if self.sheet.is_none() => self.group(-1),
            KeyCode::Char('y') if plain && self.sheet.is_none() && self.menu.is_none() => self.play_key(),
            KeyCode::Char('P') if letter && self.sheet.is_none() => self.pick_playlist(),
            KeyCode::Char('B') if letter && self.sheet.is_none() => self.block_key(false),
            KeyCode::Char('b') if plain && self.sheet.is_none() => self.block_key(true),
            KeyCode::Char('c') if plain && self.sheet.is_none() => self.new_playlist_key(),
            KeyCode::Char('F') if letter && self.sheet.is_none() => self.find_playlist_key(),
            KeyCode::Char('D') if letter && self.sheet.is_none() => self.delete_key(),
            KeyCode::Char('R') if letter && self.sheet.is_none() => self.mix_key(),
            KeyCode::Char('X') if letter && self.sheet.is_none() && self.is_mix_page() => self.mix_again_key(),
            KeyCode::Char('E') if letter && self.sheet.is_none() && self.is_mix_page() => self.infinite_key(),
            KeyCode::Char('W') if letter && self.sheet.is_none() && self.is_mix_page() => self.mix_save_key(),
            KeyCode::Char('W') if letter && self.sheet.is_none() && self.smart_here() => self.smart_key(App::freeze_smart),
            KeyCode::Char('A') if letter && self.sheet.is_none() && self.smart_here() => self.smart_key(App::queue_smart),
            KeyCode::Char('O') if letter && self.sheet.is_none() && self.order_here() => self.order_key(),
            KeyCode::Char(digit) if plain && digit.is_ascii_digit() => {
                self.rate_key(digit);
            }
            KeyCode::Char('Z') => {
                if pending_z {
                    self.quit = true;
                } else {
                    self.pending_z = true;
                }
            }
            _ => {}
        }
    }

    /// With the vi keys, `h` `j` `k` `l` are Left, Down, Up and Right on every page: one place, so that a letter
    /// and its arrow cannot drift apart. Not while text is typed, not for a letter the listener bound by hand.
    fn vi_letter_as_arrow(&mut self, event: KeyEvent) -> KeyEvent {
        let KeyCode::Char(letter) = event.code else { return event };
        let arrow = match letter { 'h' => KeyCode::Left, 'j' => KeyCode::Down, 'k' => KeyCode::Up, 'l' => KeyCode::Right, _ => return event };
        if !event.modifiers.is_empty() || self.types_text() || !self.vi_in_use() || self.bound_by_hand(letter) {
            return event;
        }
        // The kind and state stay: a held letter is a repeat, as its arrow would be.
        KeyEvent { code: arrow, modifiers: KeyModifiers::NONE, kind: event.kind, state: event.state }
    }

    /// Whether the vi keymap is the one in use (the one chosen, or none chosen: chiltuipa starts with vi).
    pub(super) fn vi_in_use(&self) -> bool {
        self.api.preference(super::KEYMAP).is_none_or(|chosen| chosen.is_empty() || chosen == "vi")
    }

    /// Whether the listener gave this letter to an action in the keymap editor.
    pub(super) fn bound_by_hand(&self, letter: char) -> bool {
        let own = self.api.preference(super::OWN_KEYS).and_then(|text| serde_json::from_str::<std::collections::HashMap<String, Value>>(&text).ok()).unwrap_or_default();
        own.iter().any(|(id, key)| !super::NO_KEY_HERE.contains(&id.as_str()) && key.as_str() == Some(letter.to_string().as_str()))
    }

    /// Closes what is open over the page; with nothing open, goes back one page.
    fn back_or_close(&mut self) {
        if self.find_cleared() {
            return;
        }
        if self.menu.is_some() || self.sheet.is_some() || self.queue.is_some() || self.immersive {
            self.run("ui.escape", &Value::Null);
        } else {
            self.run("nav.back", &Value::Null);
        }
    }

    pub(super) fn ctrl_c_press(&mut self) {
        // The key itself is nobody's: a second one within two
        // seconds leaves everything, as Ctrl+Q and :qa do.
        if self.ctrl_c.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
            self.quit = true;
            self.quit_player = true;
        } else {
            self.ctrl_c = Some(Instant::now());
            let cmd = if crate::player::AVAILABLE && !self.config.quit_stops_music { ":qa" } else { ":q" };
            self.notice = format!("Press Ctrl+C again to quit, or {} or {cmd}", self.api.shortcut_shown("nav.quit"));
        }
    }

    pub(super) fn pressed
(&mut self, scope: Scope, event: &KeyEvent) -> Pressed {
        match keys::to_qt(event) {
            Some(key) => match self.api.key_pressed_in(scope, key.key, key.modifiers, &key.text, false) {
                Pressed::Run(id) if super::NO_KEY_HERE.contains(&id) => Pressed::Pass,
                pressed => pressed,
            },
            None => Pressed::Pass,
        }
    }
}
