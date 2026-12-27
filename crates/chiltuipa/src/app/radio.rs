//! The radio page and active radio state seam: `:radio` opens saved stations (play, add the
//! station that plays, rename, reorder, remove, search an open directory), `:radio ADDRESS`
//! resolves and plays a station (`http`, `https`, `.m3u`, `.pls`), `Space` stops and starts it,
//! and next/previous switch between saved stations.
//!
//! Invariants: playback always goes through `app/start.rs::start_radio`; all addresses are checked
//! and never logged with credentials; network work runs on a background thread and never blocks the
//! UI; directory search runs only when the listener explicitly submits a query.

use super::App;
use crate::radio::{self, DirectoryQuery, RadioError, Reconnect, Resolved, Station, MAX_RETRIES, MAX_TEXT};
use chilpa_open::plain;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

enum Job {
    Resolved { gen: u64, request_url: String, result: Result<Resolved, RadioError> },
    Searched { result: Result<Vec<Station>, RadioError> },
}

/// Active radio playback tracked by the window (and mirrored over a background player).
pub(super) struct ActiveRadio {
    pub(super) station: Station,
    pub(super) playing_url: String,
    pub(super) stopped: bool,
    pub(super) was_playing: bool,
    pub(super) reconnect: Reconnect,
    pub(super) last_error: String,
    /// True once `playing_url` is the resolved stream, not the playlist address.
    pub(super) resolved: bool,
    /// Path of whatever played before this station started, until playback leaves it.
    pub(super) previous_path: String,
    /// Address handed to the player: the stream itself, or the loopback relay.
    pub(super) wire_url: String,
    /// When `start_radio` last asked the player to open the stream.
    pub(super) connect_started: Option<Instant>,
}

/// Background work and active playback state kept on `App`.
pub struct RadioState {
    tell: Sender<Job>,
    told: Receiver<Job>,
    pub(super) active: Option<ActiveRadio>,
    resolving: bool,
    resolve_gen: u64,
    /// Loopback relay for a public stream while this window plays it.
    pub(super) relay: Option<radio::PlayRelay>,
}

impl Default for RadioState {
    fn default() -> Self {
        let (tell, told) = channel();
        RadioState { tell, told, active: None, resolving: false, resolve_gen: 0, relay: None }
    }
}

/// Which mode the `:radio` overlay page is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioMode {
    List,
    Rename { text: String, at: usize },
    AddUrl { text: String, at: usize },
    ConfirmRemove,
    SearchForm { name: String, country: String, genre: String, field: usize, at: [usize; 3] },
    SearchResults { query: DirectoryQuery, rows: Vec<Station>, cursor: usize, top: usize, busy: bool },
}

/// State of the `:radio` overlay page.
pub struct RadioPage {
    pub mode: RadioMode,
    pub cursor: usize,
    pub top: usize,
    pub notice: String,
}

impl Default for RadioPage {
    fn default() -> Self {
        RadioPage { mode: RadioMode::List, cursor: 0, top: 0, notice: String::new() }
    }
}

impl RadioPage {
    pub fn asking(&self) -> bool {
        matches!(self.mode, RadioMode::ConfirmRemove)
    }

    pub fn typing(&self) -> bool {
        matches!(self.mode, RadioMode::Rename { .. } | RadioMode::AddUrl { .. } | RadioMode::SearchForm { .. })
    }

    pub fn question(&self) -> String {
        if self.asking() {
            chilpa_i18n::t("Remove this saved station? Press y to remove, n or Esc to keep.")
        } else {
            String::new()
        }
    }

    pub fn prompt(&self) -> String {
        match &self.mode {
            RadioMode::ConfirmRemove => self.question(),
            RadioMode::Rename { .. } => chilpa_i18n::t("Station name:"),
            RadioMode::AddUrl { .. } => chilpa_i18n::t("Station address:"),
            RadioMode::SearchForm { field, .. } => match field {
                0 => chilpa_i18n::t("Name:"),
                1 => chilpa_i18n::t("Country:"),
                _ => chilpa_i18n::t("Kind:"),
            },
            _ => String::new(),
        }
    }

    pub fn title(&self) -> String {
        match &self.mode {
            RadioMode::SearchForm { .. } | RadioMode::SearchResults { .. } => {
                format!("{} · {}", chilpa_i18n::t("Radio"), chilpa_i18n::t("Directory search"))
            }
            _ => format!("{} · {}", chilpa_i18n::t("Radio"), chilpa_i18n::t("Saved stations")),
        }
    }

    pub fn row_count(&self, saved: usize) -> usize {
        match &self.mode {
            RadioMode::SearchResults { rows, .. } => rows.len(),
            _ => saved,
        }
    }
}

fn edit_text(text: &mut String, at: &mut usize, event: KeyEvent, max_bytes: usize, max_chars: usize) -> bool {
    let before = |t: &str, p: usize| t[..p].char_indices().next_back().map_or(0, |(i, _)| i);
    let after = |t: &str, p: usize| t[p..].chars().next().map_or(p, |c| p + c.len_utf8());
    match event.code {
        KeyCode::Left => { *at = before(text, *at); true }
        KeyCode::Right => { *at = after(text, *at); true }
        KeyCode::Home => { *at = 0; true }
        KeyCode::End => { *at = text.len(); true }
        KeyCode::Backspace => {
            let from = before(text, *at);
            text.replace_range(from..*at, "");
            *at = from;
            true
        }
        KeyCode::Delete => {
            let to = after(text, *at);
            text.replace_range(*at..to, "");
            true
        }
        KeyCode::Char(c) if !c.is_control() && !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
            if text.len() + c.len_utf8() <= max_bytes && text.chars().count() < max_chars {
                text.insert(*at, c);
                *at += c.len_utf8();
            }
            true
        }
        _ => false,
    }
}

fn paste_bounded(field: &mut String, at: &mut usize, cleaned: &str, max_bytes: usize, max_chars: usize) {
    let pos = (*at).min(field.len());
    let mut bytes = field.len();
    let mut piece = String::new();
    for (chars, c) in (field.chars().count()..).zip(cleaned.chars()) {
        if bytes + c.len_utf8() > max_bytes || chars >= max_chars {
            break;
        }
        bytes += c.len_utf8();
        piece.push(c);
    }
    field.insert_str(pos, &piece);
    *at = pos + piece.len();
}

fn search_form_notice() -> String {
    chilpa_i18n::t_args(" Search asks Radio Browser ({}) only when you press Enter.", &[&radio::directory_host()])
        .trim_start()
        .to_string()
}

impl App {
    /// Opens `:radio` (saved stations list).
    pub fn open_radio(&mut self) {
        self.close_pages();
        self.radio_page = Some(RadioPage::default());
    }

    /// Handles `:radio [ADDRESS | search ...]`.
    pub(super) fn radio_command(&mut self, rest: &str) -> Result<(), String> {
        let trimmed = rest.trim();
        if trimmed.is_empty() {
            self.open_radio();
            return Ok(());
        }
        if trimmed == "search" {
            self.open_radio();
            if let Some(page) = &mut self.radio_page {
                page.mode = RadioMode::SearchForm { name: String::new(), country: String::new(), genre: String::new(), field: 0, at: [0, 0, 0] };
                page.notice = search_form_notice();
            }
            return Ok(());
        }
        if let Some(words) = trimmed.strip_prefix("search ") {
            let query = parse_search_words(words);
            self.open_radio();
            self.radio_start_search(query);
            return Ok(());
        }
        self.radio_play_address(trimmed, None)
    }

    /// Validates `raw`, then resolves and plays it on a background thread.
    pub fn radio_play_address(&mut self, raw: &str, name: Option<String>) -> Result<(), String> {
        let url = radio::check_station_url(raw).map_err(|e| e.to_string())?;
        let hint = name.unwrap_or_default();
        let saved_index = self.stations.items.iter().position(|s| s.url == url);
        let station = saved_index
            .map(|i| self.stations.items[i].clone())
            .unwrap_or_else(|| Station { name: plain(&hint, MAX_TEXT), url: url.clone(), country: String::new(), genre: String::new() });
        let previous_path = self.now.path.clone();
        if self.radio.active.is_some() || self.now.live {
            self.now.title.clear();
            self.now.artist.clear();
        }
        self.radio.active = Some(ActiveRadio {
            station,
            playing_url: url.clone(),
            stopped: false,
            was_playing: false,
            reconnect: Reconnect::default(),
            last_error: String::new(),
            resolved: false,
            previous_path,
            wire_url: String::new(),
            connect_started: None,
        });
        self.spawn_resolve(url, hint);
        self.notice = chilpa_i18n::t("Connecting to radio station.");
        Ok(())
    }

    fn spawn_resolve(&mut self, url: String, hint: String) {
        self.radio.resolve_gen = self.radio.resolve_gen.wrapping_add(1);
        let gen = self.radio.resolve_gen;
        self.radio.resolving = true;
        let tell = self.radio.tell.clone();
        let _ = std::thread::Builder::new().name("chiltuipa-radio".into()).spawn(move || {
            let result = radio::resolve_address(&url, &hint);
            let _ = tell.send(Job::Resolved { gen, request_url: url, result });
        });
    }

    /// Plays the saved station at `index`.
    pub fn radio_play_saved(&mut self, index: usize) {
        let Some(station) = self.stations.items.get(index).cloned() else { return };
        let url = station.url.clone();
        let name = station.name.clone();
        let _ = self.radio_play_address(&url, Some(name));
    }

    /// Clears active radio state when normal library/playlist playback starts.
    pub(super) fn radio_clear(&mut self) {
        self.radio.resolve_gen = self.radio.resolve_gen.wrapping_add(1);
        self.radio.active = None;
        self.radio.resolving = false;
        self.radio.relay = None;
    }

    /// Takes the active relay and station identity to hand over on `:detach`.
    pub fn take_detached_radio(&mut self) -> (Option<radio::PlayRelay>, Option<String>, Option<String>) {
        let relay = self.radio.relay.take();
        let url = self.radio.active.as_ref().map(|a| a.playing_url.clone());
        let name = self.radio.active.as_ref().map(|a| a.station.display_name());
        (relay, url, name)
    }

    /// Whether a radio station is currently selected as the active playback source.
    pub fn radio_active(&self) -> bool {
        self.radio.active.is_some()
    }

    /// URL of the currently active station, if any (for marking it in the saved list).
    pub(crate) fn radio_active_url(&self) -> Option<String> {
        self.radio.active.as_ref().map(|a| a.station.url.clone())
    }

    /// Station name, announced song (empty if none yet), and whether it is playing.
    pub fn radio_display(&self) -> Option<(String, String, bool)> {
        let active = self.radio.active.as_ref()?;
        let (title, subtitle) = radio::format_now_playing(&active.station.display_name(), &self.now.title, &active.playing_url);
        Some((title, subtitle, self.now.playing && !active.stopped))
    }

    /// Handles `Space` (stop/start) while a radio station is active. Returns `true` if handled.
    pub(super) fn radio_toggle(&mut self) -> bool {
        let Some(active) = &mut self.radio.active else {
            if self.is_remote() && self.now.live {
                if self.now.playing {
                    let name = self.now.title.clone();
                    self.stop_playing();
                    self.notice = if name.is_empty() {
                        chilpa_i18n::t("Stopped connecting to radio station.")
                    } else {
                        chilpa_i18n::t_args("Stopped {}.", &[&name])
                    };
                } else {
                    self.tell(vec![chilpa_remote::Cmd::Play]);
                    self.notice = chilpa_i18n::t("Connecting to radio station.");
                }
                return true;
            }
            return false;
        };
        if self.now.playing && !active.stopped {
            let name = active.station.display_name();
            active.stopped = true;
            active.reconnect.on_user_stop();
            self.radio.resolve_gen = self.radio.resolve_gen.wrapping_add(1);
            self.radio.resolving = false;
            self.radio.relay = None;
            self.stop_playing();
            self.notice = chilpa_i18n::t_args("Stopped {}.", &[&name]);
        } else if self.radio.resolving {
            active.stopped = true;
            active.reconnect.on_user_stop();
            self.radio.resolve_gen = self.radio.resolve_gen.wrapping_add(1);
            self.radio.resolving = false;
            self.radio.relay = None;
            self.notice = chilpa_i18n::t("Stopped connecting to radio station.");
        } else {
            let url = active.station.url.clone();
            let name = active.station.display_name();
            active.stopped = false;
            active.was_playing = false;
            active.last_error.clear();
            active.reconnect.reset();
            active.resolved = false;
            self.spawn_resolve(url, name.clone());
            self.notice = chilpa_i18n::t_args("Connecting to {}.", &[&name]);
        }
        true
    }

    /// Handles `next` / `previous` while a radio station is active. Returns `true` if handled.
    pub(super) fn radio_step(&mut self, dir: isize) -> bool {
        let Some(active_url) = self.radio.active.as_ref().map(|a| a.station.url.clone()) else {
            return false;
        };
        let len = self.stations.items.len();
        if len == 0 {
            self.notice = chilpa_i18n::t("No saved stations to switch to.");
            return true;
        }
        let current = self.stations.items.iter().position(|s| s.url == active_url);
        let next = match current {
            Some(i) => (i as isize + dir).rem_euclid(len as isize) as usize,
            None => if dir >= 0 { 0 } else { len - 1 },
        };
        self.radio_play_saved(next);
        true
    }

    /// Saves the currently active radio station to `stations.json`.
    pub fn radio_add_current(&mut self) -> Result<String, String> {
        let Some(active) = &self.radio.active else {
            return Err(chilpa_i18n::t("No radio station is playing. Use :radio ADDRESS or press A to add one."));
        };
        let station = active.station.clone();
        let name = station.display_name();
        let added = self.stations.add(station).map_err(|e| e.to_string())?;
        crate::radio::save_stations(&self.stations).map_err(|e| e.to_string())?;
        Ok(if added {
            chilpa_i18n::t_args("Saved station {}.", &[&name])
        } else {
            chilpa_i18n::t_args("Updated saved station {}.", &[&name])
        })
    }

    /// Starts an explicit directory search (only called when the user asks).
    pub(super) fn radio_start_search(&mut self, query: DirectoryQuery) {
        if query.is_empty() {
            if let Some(page) = &mut self.radio_page {
                page.notice = RadioError::EmptyQuery.to_string();
            }
            return;
        }
        let host = radio::directory_host();
        if let Some(page) = &mut self.radio_page {
            page.mode = RadioMode::SearchResults { query: query.clone(), rows: Vec::new(), cursor: 0, top: 0, busy: true };
            page.notice = chilpa_i18n::t_args("Asking {} for stations.", &[&host]);
        }
        let tell = self.radio.tell.clone();
        let _ = std::thread::Builder::new().name("chiltuipa-radio-search".into()).spawn(move || {
            let result = radio::search_directory(&query);
            let _ = tell.send(Job::Searched { result });
        });
    }

    /// Collects background resolve/search results and runs reconnect backoff.
    pub(super) fn radio_tick(&mut self) -> bool {
        let mut changed = false;
        while let Ok(job) = self.radio.told.try_recv() {
            changed = true;
            match job {
                Job::Resolved { gen, request_url, result } => {
                    if gen != self.radio.resolve_gen || !self.radio.resolving {
                        continue;
                    }
                    self.radio.resolving = false;
                    let still_same = self.radio.active.as_ref().is_some_and(|a| !a.stopped && (a.station.url == request_url || a.playing_url == request_url));
                    if !still_same {
                        continue;
                    }
                    match result {
                        Ok(resolved) => {
                            let (url, name) = (resolved.url.clone(), resolved.name.clone());
                            if let Some(active) = &mut self.radio.active {
                                active.playing_url = url.clone();
                                if active.station.name.is_empty() {
                                    active.station.name = name.clone();
                                }
                                active.stopped = false;
                                active.last_error.clear();
                                active.resolved = true;
                            }
                            self.start_radio(&url);
                            self.notice = chilpa_i18n::t_args("Playing radio: {}.", &[&name]);
                        }
                        Err(err) => {
                            let now = Instant::now();
                            let mut stop_after_err = false;
                            if let Some(active) = &mut self.radio.active {
                                if active.reconnect.attempts > 0 && err.is_retryable() {
                                    if let Some(attempt) = active.reconnect.on_drop(now) {
                                        active.last_error = err.to_string();
                                        self.notice = chilpa_i18n::t_args(
                                            "Connection lost; trying again ({} of {}).",
                                            &[&attempt.to_string(), &MAX_RETRIES.to_string()],
                                        );
                                    } else {
                                        active.stopped = true;
                                        let name = active.station.display_name();
                                        let msg = chilpa_i18n::t_args(
                                            "Could not reconnect to {} after {} tries.",
                                            &[&name, &MAX_RETRIES.to_string()],
                                        );
                                        active.last_error = msg.clone();
                                        self.notice = msg;
                                        stop_after_err = true;
                                    }
                                } else {
                                    let msg = err.to_string();
                                    active.stopped = true;
                                    active.last_error = msg.clone();
                                    self.notice = msg;
                                }
                            }
                            if stop_after_err {
                                self.stop_playing();
                            }
                        }
                    }
                }
                Job::Searched { result } => {
                    let Some(page) = &mut self.radio_page else { continue };
                    let RadioMode::SearchResults { rows, cursor, top, busy, .. } = &mut page.mode else { continue };
                    *busy = false;
                    match result {
                        Ok(found) => {
                            *rows = found;
                            *cursor = 0;
                            *top = 0;
                            page.notice = if rows.is_empty() {
                                chilpa_i18n::t("No stations matched that search.")
                            } else {
                                chilpa_i18n::t_args("Found {} stations.", &[&rows.len().to_string()])
                            };
                        }
                        Err(err) => {
                            rows.clear();
                            page.notice = err.to_string();
                        }
                    }
                }
            }
        }
        // If another track started externally (queue advance, media key, another client), release radio state.
        // Keep radio while playback is still on the track that was playing when the station started.
        if !self.radio.resolving && !self.now.path.is_empty() && !self.now.path.starts_with("player:") {
            let keep = self.radio.active.as_ref().is_some_and(|a| radio_path_kept(a, &self.now.path));
            if self.radio.active.is_some() && !keep {
                self.radio.active = None;
                return changed;
            }
            if keep {
                if let Some(active) = &mut self.radio.active {
                    if self.now.path == active.playing_url || self.now.path == active.station.url {
                        active.previous_path.clear();
                    }
                }
            }
        }
        // Check active stream for unexpected drops and schedule reconnects (transient errors only).
        let mut stop_after = false;
        let retry = {
            let Some(active) = &mut self.radio.active else { return changed };
            if self.now.playing {
                active.was_playing = true;
                active.connect_started = None;
                active.reconnect.attempts = 0;
                active.reconnect.next_at = None;
                active.reconnect.exhausted = false;
                None
            } else if !active.stopped && !self.radio.resolving {
                let connecting = active.connect_started.is_some_and(|at| at.elapsed() < radio::PROBE_TIMEOUT) && self.now.error.is_empty();
                if connecting {
                    None
                } else if !self.now.error.is_empty() || active.was_playing || active.connect_started.is_some() || active.reconnect.next_at.is_some() {
                    if !self.now.error.is_empty() && !radio::classify_error(&self.now.error).is_retryable() {
                        active.stopped = true;
                        let msg = radio::classify_error(&self.now.error).to_string();
                        active.last_error = msg.clone();
                        self.notice = msg;
                        changed = true;
                        None
                    } else {
                        let now = Instant::now();
                        if let Some(attempt) = active.reconnect.on_drop(now) {
                            active.connect_started = None;
                            self.notice = chilpa_i18n::t_args("Connection lost; trying again ({} of {}).", &[&attempt.to_string(), &MAX_RETRIES.to_string()]);
                            changed = true;
                            None
                        } else if active.reconnect.take_due(now) {
                            Some((active.station.url.clone(), active.station.display_name()))
                        } else if active.reconnect.exhausted {
                            active.stopped = true;
                            let name = active.station.display_name();
                            let msg = chilpa_i18n::t_args("Could not reconnect to {} after {} tries.", &[&name, &MAX_RETRIES.to_string()]);
                            active.last_error = msg.clone();
                            self.notice = msg;
                            stop_after = true;
                            changed = true;
                            None
                        } else {
                            None
                        }
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };
        if stop_after {
            self.stop_playing();
        }
        if let Some((url, name)) = retry {
            if let Some(active) = &mut self.radio.active {
                active.resolved = false;
                active.was_playing = false;
            }
            self.spawn_resolve(url, name.clone());
            self.notice = chilpa_i18n::t_args("Reconnecting to {}.", &[&name]);
            changed = true;
        }
        changed
    }

    /// Adjusts `Playing` for the player bar when a radio station is active.
    pub(super) fn radio_overlay(&mut self, shown: &mut super::Playing) {
        if !self.radio.resolving && !shown.path.is_empty() && !shown.path.starts_with("player:") {
            let keep = self.radio.active.as_ref().is_some_and(|a| radio_path_kept(a, &shown.path));
            if self.radio.active.is_some() && !keep {
                self.radio.active = None;
                return;
            }
        }
        let Some(active) = &self.radio.active else { return };
        shown.live = true;
        let (title, subtitle) = radio::format_now_playing(&active.station.display_name(), &shown.title, &active.playing_url);
        shown.title = title;
        shown.artist = subtitle;
        shown.album.clear();
        shown.total = 0.0;
        if shown.path.is_empty() {
            shown.path = active.playing_url.clone();
        }
        if !shown.error.is_empty() {
            shown.error = radio::classify_error(&shown.error).to_string();
        } else if !active.last_error.is_empty() && !shown.playing {
            shown.error = active.last_error.clone();
        }
    }

    /// Handles keys while the `:radio` overlay page is open.
    pub(super) fn radio_key(&mut self, event: KeyEvent) {
        let typing = self.radio_page.as_ref().is_some_and(|p| p.typing());
        let edit = matches!(event.code, KeyCode::Backspace | KeyCode::Delete | KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End);
        if event.kind == KeyEventKind::Repeat && !matches!(event.code, KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k')) && !(typing && edit) {
            return;
        }
        let Some(mode) = self.radio_page.as_ref().map(|p| p.mode.clone()) else { return };
        match mode {
            RadioMode::ConfirmRemove => self.radio_confirm_key(event),
            RadioMode::Rename { .. } => self.radio_rename_key(event),
            RadioMode::AddUrl { .. } => self.radio_add_url_key(event),
            RadioMode::SearchForm { .. } => self.radio_search_form_key(event),
            RadioMode::SearchResults { .. } => self.radio_search_results_key(event),
            RadioMode::List => self.radio_list_key(event),
        }
    }

    fn radio_confirm_key(&mut self, event: KeyEvent) {
        let Some(page) = &mut self.radio_page else { return };
        match event.code {
            KeyCode::Char('y' | 'Y') => {
                let idx = page.cursor;
                if let Some(removed) = self.stations.remove(idx) {
                    match crate::radio::save_stations(&self.stations) {
                        Ok(()) => {
                            page.cursor = page.cursor.min(self.stations.items.len().saturating_sub(1));
                            page.notice = chilpa_i18n::t_args("Removed station {}.", &[&removed.display_name()]);
                        }
                        Err(err) => {
                            self.stations.items.insert(idx, removed);
                            page.notice = err.to_string();
                        }
                    }
                }
                page.mode = RadioMode::List;
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                page.mode = RadioMode::List;
                page.notice = chilpa_i18n::t("Station kept.");
            }
            _ => {}
        }
    }

    fn radio_rename_key(&mut self, event: KeyEvent) {
        let Some(page) = &mut self.radio_page else { return };
        let RadioMode::Rename { mut text, mut at } = page.mode.clone() else { return };
        match event.code {
            KeyCode::Esc => {
                page.mode = RadioMode::List;
                page.notice.clear();
            }
            KeyCode::Enter => {
                let idx = page.cursor;
                let prev = self.stations.items.get(idx).map(|s| (s.url.clone(), s.name.clone()));
                if self.stations.rename(idx, &text) {
                    match crate::radio::save_stations(&self.stations) {
                        Ok(()) => {
                            if let Some((url, old_name)) = prev {
                                let new_name = self.stations.items.get(idx).map(|s| s.name.clone()).unwrap_or_default();
                                if let Some(active) = &mut self.radio.active {
                                    if active.station.url == url {
                                        let old_shown = if old_name.is_empty() {
                                            radio::station_host(&url)
                                        } else {
                                            old_name
                                        };
                                        active.station.name = new_name;
                                        let new_shown = active.station.display_name();
                                        if self.now.title == old_shown {
                                            self.now.title = new_shown.clone();
                                        }
                                        if self.now.artist == old_shown {
                                            self.now.artist = new_shown;
                                        }
                                    }
                                }
                            }
                            page.notice = chilpa_i18n::t("Station name saved.");
                        }
                        Err(err) => {
                            if let (Some((_, old_name)), Some(station)) = (prev, self.stations.items.get_mut(idx)) {
                                station.name = old_name;
                            }
                            page.notice = err.to_string();
                        }
                    }
                }
                page.mode = RadioMode::List;
            }
            _ => {
                edit_text(&mut text, &mut at, event, chilpa_open::MAX_LINK, MAX_TEXT);
                page.mode = RadioMode::Rename { text, at };
            }
        }
    }

    fn radio_add_url_key(&mut self, event: KeyEvent) {
        let Some(page) = &mut self.radio_page else { return };
        let RadioMode::AddUrl { mut text, mut at } = page.mode.clone() else { return };
        match event.code {
            KeyCode::Esc => {
                page.mode = RadioMode::List;
                page.notice.clear();
            }
            KeyCode::Enter => {
                match Station::new("", &text, "", "") {
                    Ok(station) => match self.stations.add(station).and_then(|added| crate::radio::save_stations(&self.stations).map(|()| added)) {
                        Ok(_) => {
                            page.cursor = self.stations.items.len().saturating_sub(1);
                            page.notice = chilpa_i18n::t("Station added.");
                            page.mode = RadioMode::List;
                        }
                        Err(err) => page.notice = err.to_string(),
                    },
                    Err(err) => page.notice = err.to_string(),
                }
            }
            _ => {
                edit_text(&mut text, &mut at, event, chilpa_open::MAX_LINK, chilpa_open::MAX_LINK);
                page.mode = RadioMode::AddUrl { text, at };
            }
        }
    }

    fn radio_search_form_key(&mut self, event: KeyEvent) {
        let Some(page) = &mut self.radio_page else { return };
        let RadioMode::SearchForm { mut name, mut country, mut genre, mut field, mut at } = page.mode.clone() else { return };
        match event.code {
            KeyCode::Esc => {
                page.mode = RadioMode::List;
                page.notice.clear();
            }
            KeyCode::Tab | KeyCode::Down => {
                field = (field + 1) % 3;
                page.mode = RadioMode::SearchForm { name, country, genre, field, at };
            }
            KeyCode::BackTab | KeyCode::Up => {
                field = (field + 2) % 3;
                page.mode = RadioMode::SearchForm { name, country, genre, field, at };
            }
            KeyCode::Enter => {
                let query = DirectoryQuery { name, country, genre };
                self.radio_start_search(query);
            }
            _ => {
                let (target, cursor) = match field {
                    0 => (&mut name, &mut at[0]),
                    1 => (&mut country, &mut at[1]),
                    _ => (&mut genre, &mut at[2]),
                };
                edit_text(target, cursor, event, radio::MAX_QUERY_FIELD, radio::MAX_QUERY_FIELD);
                page.mode = RadioMode::SearchForm { name, country, genre, field, at };
            }
        }
    }

    fn radio_search_results_key(&mut self, event: KeyEvent) {
        let plain_key = event.modifiers.is_empty();
        match event.code {
            KeyCode::Esc | KeyCode::Left if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    page.mode = RadioMode::List;
                    page.notice.clear();
                }
            }
            KeyCode::Down | KeyCode::Char('j') if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    if let RadioMode::SearchResults { rows, cursor, .. } = &mut page.mode {
                        *cursor = (*cursor + 1).min(rows.len().saturating_sub(1));
                    }
                }
            }
            KeyCode::Up | KeyCode::Char('k') if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    if let RadioMode::SearchResults { cursor, .. } = &mut page.mode {
                        *cursor = cursor.saturating_sub(1);
                    }
                }
            }
            KeyCode::Char('/' | 's') if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    let query = match &page.mode { RadioMode::SearchResults { query, .. } => query.clone(), _ => DirectoryQuery::default() };
                    let at = [query.name.len(), query.country.len(), query.genre.len()];
                    page.mode = RadioMode::SearchForm { name: query.name, country: query.country, genre: query.genre, field: 0, at };
                    page.notice = search_form_notice();
                }
            }
            KeyCode::Enter if plain_key => {
                let station = self.radio_page.as_ref().and_then(|p| match &p.mode {
                    RadioMode::SearchResults { rows, cursor, .. } => rows.get(*cursor).cloned(),
                    _ => None,
                });
                if let Some(station) = station {
                    if let Err(err) = self.radio_play_address(&station.url, Some(station.name)) {
                        if let Some(page) = &mut self.radio_page { page.notice = err; }
                    }
                }
            }
            KeyCode::Char('a') if plain_key => {
                let station = self.radio_page.as_ref().and_then(|p| match &p.mode {
                    RadioMode::SearchResults { rows, cursor, .. } => rows.get(*cursor).cloned(),
                    _ => None,
                });
                if let Some(station) = station {
                    let name = station.display_name();
                    let msg = match self.stations.add(station).and_then(|added| crate::radio::save_stations(&self.stations).map(|()| added)) {
                        Ok(true) => chilpa_i18n::t_args("Saved station {}.", &[&name]),
                        Ok(false) => chilpa_i18n::t_args("Updated saved station {}.", &[&name]),
                        Err(err) => err.to_string(),
                    };
                    if let Some(page) = &mut self.radio_page { page.notice = msg; }
                }
            }
            _ => {}
        }
    }

    fn radio_list_key(&mut self, event: KeyEvent) {
        let plain_key = event.modifiers.is_empty();
        let alt = event.modifiers == KeyModifiers::ALT;
        let shift = event.modifiers == KeyModifiers::SHIFT;
        match event.code {
            KeyCode::Esc | KeyCode::Left if plain_key => self.radio_page = None,
            KeyCode::Down | KeyCode::Char('j') if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    page.cursor = (page.cursor + 1).min(self.stations.items.len().saturating_sub(1));
                }
            }
            KeyCode::Up | KeyCode::Char('k') if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    page.cursor = page.cursor.saturating_sub(1);
                }
            }
            KeyCode::Enter if plain_key => {
                if let Some(cursor) = self.radio_page.as_ref().map(|p| p.cursor) {
                    self.radio_play_saved(cursor);
                }
            }
            KeyCode::Char('a') if plain_key => {
                let msg = match self.radio_add_current() {
                    Ok(ok) => ok,
                    Err(err) => err,
                };
                if let Some(page) = &mut self.radio_page {
                    page.notice = msg;
                }
            }
            KeyCode::Char('A') if shift || plain_key => {
                if let Some(page) = &mut self.radio_page {
                    page.mode = RadioMode::AddUrl { text: String::new(), at: 0 };
                    page.notice.clear();
                }
            }
            KeyCode::Char('e' | 'r') if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    if let Some(station) = self.stations.items.get(page.cursor) {
                        let text = station.name.clone();
                        let at = text.len();
                        page.mode = RadioMode::Rename { text, at };
                    }
                }
            }
            KeyCode::Up if alt => self.radio_move_selected(-1),
            KeyCode::Down if alt => self.radio_move_selected(1),
            KeyCode::Char('K') => self.radio_move_selected(-1),
            KeyCode::Char('J') => self.radio_move_selected(1),
            KeyCode::Char('d') | KeyCode::Delete if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    if page.cursor < self.stations.items.len() {
                        page.mode = RadioMode::ConfirmRemove;
                    }
                }
            }
            KeyCode::Char('/' | 's') if plain_key => {
                if let Some(page) = &mut self.radio_page {
                    page.mode = RadioMode::SearchForm { name: String::new(), country: String::new(), genre: String::new(), field: 0, at: [0, 0, 0] };
                    page.notice = search_form_notice();
                }
            }
            KeyCode::Char(' ') if plain_key => {
                let _ = self.radio_toggle();
            }
            _ => {}
        }
    }

    fn radio_move_selected(&mut self, dir: isize) {
        let Some(page) = &mut self.radio_page else { return };
        let from = page.cursor;
        let to = (from as isize + dir).clamp(0, self.stations.items.len().saturating_sub(1) as isize) as usize;
        if from != to && self.stations.move_item(from, to) {
            match crate::radio::save_stations(&self.stations) {
                Ok(()) => {
                    page.cursor = to;
                    page.notice = chilpa_i18n::t("Station moved.");
                }
                Err(err) => {
                    let _ = self.stations.move_item(to, from);
                    page.notice = err.to_string();
                }
            }
        }
    }

    pub(super) fn radio_paste(&mut self, text: &str) {
        let Some(page) = &mut self.radio_page else { return };
        let cleaned: String = text.chars().take_while(|c| !matches!(c, '\r' | '\n')).filter(|c| !c.is_control()).collect();
        match &mut page.mode {
            RadioMode::Rename { text: field, at } => {
                paste_bounded(field, at, &cleaned, chilpa_open::MAX_LINK, MAX_TEXT);
            }
            RadioMode::AddUrl { text: field, at } => {
                paste_bounded(field, at, &cleaned, chilpa_open::MAX_LINK, chilpa_open::MAX_LINK);
            }
            RadioMode::SearchForm { name, country, genre, field, at } => {
                let (target, cursor) = match field {
                    0 => (name, &mut at[0]),
                    1 => (country, &mut at[1]),
                    _ => (genre, &mut at[2]),
                };
                paste_bounded(target, cursor, &cleaned, radio::MAX_QUERY_FIELD, radio::MAX_QUERY_FIELD);
            }
            _ => {}
        }
    }
}

fn radio_path_kept(active: &ActiveRadio, path: &str) -> bool {
    path == active.playing_url
        || path == active.station.url
        || (!active.wire_url.is_empty() && path == active.wire_url)
        || (!active.previous_path.is_empty() && path == active.previous_path)
        || (active.resolved && radio::needs_play_relay(&active.playing_url) && path.starts_with("http://127.0.0.1:"))
}

fn parse_search_words(words: &str) -> DirectoryQuery {
    let mut query = DirectoryQuery::default();
    let mut name_parts = Vec::new();
    for part in words.split_whitespace() {
        if let Some(c) = part.strip_prefix("country:") {
            query.country = c.to_string();
        } else if let Some(g) = part.strip_prefix("kind:").or_else(|| part.strip_prefix("tag:")) {
            query.genre = g.to_string();
        } else {
            name_parts.push(part);
        }
    }
    query.name = name_parts.join(" ");
    query
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn test_app() -> App {
        let api = crate::services::capture_facade();
        let term = crate::term::Terminal {
            name: "test".into(),
            tmux: false,
            colors: None,
            text: None,
            dark: true,
            art: crate::art::Kind::Off,
        };
        App::new(api, term, false)
    }

    #[test]
    fn reconnect_exhausts_after_three_retries_and_survives_connect_timeout() {
        let mut app = test_app();
        let url = "https://retry.example/live".to_string();
        app.radio.active = Some(ActiveRadio {
            station: Station::new("Retry FM", &url, "", "").unwrap(),
            playing_url: url.clone(),
            stopped: false,
            was_playing: true,
            reconnect: Reconnect::default(),
            last_error: String::new(),
            resolved: true,
            previous_path: String::new(),
            wire_url: url.clone(),
            connect_started: None,
        });
        // Initial drop schedules retry 1 of 3.
        app.radio_tick();
        assert!(app.notice.contains("1 of 3"), "{}", app.notice);
        assert!(!app.radio.active.as_ref().unwrap().stopped);

        // Retry 1 due -> spawns resolve -> fails with NoNetwork -> schedules retry 2 of 3.
        app.radio.active.as_mut().unwrap().reconnect.next_at = Some(Instant::now() - Duration::from_secs(1));
        app.radio_tick();
        assert!(app.radio.resolving);
        let gen1 = app.radio.resolve_gen;
        app.radio.tell.send(Job::Resolved { gen: gen1, request_url: url.clone(), result: Err(RadioError::NoNetwork) }).unwrap();
        app.radio_tick();
        assert!(app.notice.contains("2 of 3"), "{}", app.notice);
        assert!(!app.radio.active.as_ref().unwrap().stopped);

        // Retry 2 due -> resolves Ok -> start_radio sets connect_started -> times out with empty error -> schedules retry 3 of 3.
        app.radio.active.as_mut().unwrap().reconnect.next_at = Some(Instant::now() - Duration::from_secs(1));
        app.radio_tick();
        let gen2 = app.radio.resolve_gen;
        app.radio.tell.send(Job::Resolved {
            gen: gen2,
            request_url: url.clone(),
            result: Ok(Resolved { url: url.clone(), name: "Retry FM".into(), content_type: "audio/mpeg".into() }),
        }).unwrap();
        app.radio_tick();
        // The case under test: the connect times out with no error from the player.
        let active = app.radio.active.as_mut().unwrap();
        active.reconnect.attempts = 2;
        active.reconnect.next_at = None;
        active.was_playing = false;
        active.connect_started = Some(Instant::now() - radio::PROBE_TIMEOUT - Duration::from_secs(1));
        app.now.playing = false;
        app.now.error.clear();
        app.notice.clear();
        app.radio_tick();
        assert!(app.notice.contains("3 of 3"), "{}", app.notice);
        assert!(app.radio.active.as_ref().unwrap().connect_started.is_none());
        assert!(app.radio.active.as_ref().unwrap().reconnect.next_at.is_some());

        // Retry 3 due -> resolves Err(NoNetwork) -> exhausts and stops!
        app.radio.active.as_mut().unwrap().reconnect.next_at = Some(Instant::now() - Duration::from_secs(1));
        app.radio_tick();
        let gen3 = app.radio.resolve_gen;
        app.radio.tell.send(Job::Resolved { gen: gen3, request_url: url.clone(), result: Err(RadioError::NoNetwork) }).unwrap();
        app.radio_tick();
        assert!(app.notice.contains("after 3 tries"), "{}", app.notice);
        assert!(app.radio.active.as_ref().unwrap().stopped);
    }

    #[test]
    fn stale_resolve_reply_does_not_clear_newer_station_resolving() {
        let mut app = test_app();
        app.radio_play_address("https://one.example/live", Some("One".into())).unwrap();
        let gen_a = app.radio.resolve_gen;
        app.radio_play_address("https://two.example/live", Some("Two".into())).unwrap();
        let gen_b = app.radio.resolve_gen;
        assert_ne!(gen_a, gen_b);

        // Stale reply for A arrives first: must not clear resolving or start A.
        app.radio.tell.send(Job::Resolved {
            gen: gen_a,
            request_url: "https://one.example/live".into(),
            result: Ok(Resolved { url: "https://one.example/live".into(), name: "One".into(), content_type: "audio/mpeg".into() }),
        }).unwrap();
        app.radio_tick();
        assert!(app.radio.resolving, "stale reply cleared resolving for B");
        assert_eq!(app.radio.active.as_ref().unwrap().station.url, "https://two.example/live");

        // B's reply arrives and is accepted.
        app.radio.tell.send(Job::Resolved {
            gen: gen_b,
            request_url: "https://two.example/live".into(),
            result: Ok(Resolved { url: "https://two.example/live".into(), name: "Two".into(), content_type: "audio/mpeg".into() }),
        }).unwrap();
        app.radio_tick();
        assert!(!app.radio.resolving);
        assert!(app.radio.active.as_ref().unwrap().resolved, "B's reply was dropped");
    }

    #[test]
    fn detach_hands_the_relay_over_so_it_outlives_the_window() {
        let mut app = test_app();
        // A public address: nothing is asked of it until a client asks the relay.
        let url = "https://radio.example/live".to_string();
        let relay = radio::PlayRelay::start(&url, &url).unwrap();
        let addr = relay.local_url().strip_prefix("http://").unwrap().split('/').next().unwrap().to_string();
        app.radio.relay = Some(relay);
        let (relay, _, _) = app.take_detached_radio();
        drop(app);
        assert!(std::net::TcpStream::connect(&addr).is_ok(), "the relay closed with the window");
        drop(relay);
    }

    #[test]
    fn radio_paste_respects_utf8_byte_and_char_caps() {
        let mut app = test_app();
        app.open_radio();
        app.radio_page.as_mut().unwrap().mode = RadioMode::AddUrl { text: String::new(), at: 0 };
        let emoji = "🦀".repeat(chilpa_open::MAX_LINK);
        app.radio_paste(&emoji);
        let RadioMode::AddUrl { text, .. } = &app.radio_page.as_ref().unwrap().mode else { panic!() };
        assert!(text.len() <= chilpa_open::MAX_LINK, "bytes exceeded: {}", text.len());

        app.radio_page.as_mut().unwrap().mode = RadioMode::SearchForm {
            name: String::new(),
            country: String::new(),
            genre: String::new(),
            field: 0,
            at: [0, 0, 0],
        };
        app.radio_paste(&emoji);
        let RadioMode::SearchForm { name, .. } = &app.radio_page.as_ref().unwrap().mode else { panic!() };
        assert!(name.len() <= radio::MAX_QUERY_FIELD, "search bytes exceeded: {}", name.len());
    }
}
