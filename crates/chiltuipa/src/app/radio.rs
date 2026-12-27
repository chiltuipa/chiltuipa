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
    Resolved { request_url: String, result: Result<Resolved, RadioError> },
    Searched { result: Result<Vec<Station>, RadioError> },
}

/// Active radio playback tracked by the window (and mirrored over a background player).
pub(super) struct ActiveRadio {
    pub(super) station: Station,
    pub(super) playing_url: String,
    pub(super) saved_index: Option<usize>,
    pub(super) stopped: bool,
    pub(super) was_playing: bool,
    pub(super) reconnect: Reconnect,
    pub(super) last_error: String,
}

/// Background work and active playback state kept on `App`.
pub struct RadioState {
    tell: Sender<Job>,
    told: Receiver<Job>,
    pub(super) active: Option<ActiveRadio>,
    resolving: bool,
}

impl Default for RadioState {
    fn default() -> Self {
        let (tell, told) = channel();
        RadioState { tell, told, active: None, resolving: false }
    }
}

/// Which mode the `:radio` overlay page is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioMode {
    List,
    Rename { text: String, at: usize },
    AddUrl { text: String, at: usize },
    ConfirmRemove,
    SearchForm { name: String, country: String, genre: String, field: usize },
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
            "Remove this saved station? Press y to remove, n or Esc to keep.".into()
        } else {
            String::new()
        }
    }

    pub fn prompt(&self) -> String {
        match &self.mode {
            RadioMode::ConfirmRemove => self.question(),
            RadioMode::Rename { text, .. } => format!("Station name: {text}"),
            RadioMode::AddUrl { text, .. } => format!("Station address: {text}"),
            RadioMode::SearchForm { name, country, genre, field } => {
                let host = radio::directory_host();
                let label = match field { 0 => "Name", 1 => "Country", _ => "Kind" };
                let value = match field { 0 => name, 1 => country, _ => genre };
                format!("Search {host}. {label}: {value}")
            }
            _ => String::new(),
        }
    }

    pub fn title(&self) -> String {
        match &self.mode {
            RadioMode::SearchForm { .. } | RadioMode::SearchResults { .. } => {
                format!("{} · Directory search", chilpa_i18n::t("Radio"))
            }
            _ => format!("{} · Saved stations", chilpa_i18n::t("Radio")),
        }
    }

    pub fn row_count(&self, saved: usize) -> usize {
        match &self.mode {
            RadioMode::SearchResults { rows, .. } => rows.len(),
            _ => saved,
        }
    }
}

fn edit_text(text: &mut String, at: &mut usize, event: KeyEvent) -> bool {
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
            if text.len() < chilpa_open::MAX_LINK {
                text.insert(*at, c);
                *at += c.len_utf8();
            }
            true
        }
        _ => false,
    }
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
                page.mode = RadioMode::SearchForm { name: String::new(), country: String::new(), genre: String::new(), field: 0 };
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
        self.radio.active = Some(ActiveRadio {
            station,
            playing_url: url.clone(),
            saved_index,
            stopped: false,
            was_playing: false,
            reconnect: Reconnect::default(),
            last_error: String::new(),
        });
        self.spawn_resolve(url, hint);
        self.notice = "Connecting to radio station.".into();
        Ok(())
    }

    fn spawn_resolve(&mut self, url: String, hint: String) {
        self.radio.resolving = true;
        let tell = self.radio.tell.clone();
        let _ = std::thread::Builder::new().name("chiltuipa-radio".into()).spawn(move || {
            let result = radio::resolve_address(&url, &hint);
            let _ = tell.send(Job::Resolved { request_url: url, result });
        });
    }

    /// Plays the saved station at `index`.
    pub fn radio_play_saved(&mut self, index: usize) {
        let Some(station) = self.stations.items.get(index).cloned() else { return };
        let url = station.url.clone();
        let name = station.name.clone();
        let _ = self.radio_play_address(&url, Some(name));
        if let Some(active) = &mut self.radio.active {
            active.saved_index = Some(index);
        }
    }

    /// Clears active radio state when normal library/playlist playback starts.
    pub(super) fn radio_clear(&mut self) {
        self.radio.active = None;
        self.radio.resolving = false;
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
        let Some(active) = &mut self.radio.active else { return false };
        if self.now.playing && !active.stopped {
            let name = active.station.display_name();
            active.stopped = true;
            active.reconnect.on_user_stop();
            self.radio.resolving = false;
            self.stop_playing();
            self.notice = format!("Stopped {name}.");
        } else if self.radio.resolving {
            active.stopped = true;
            active.reconnect.on_user_stop();
            self.radio.resolving = false;
            self.notice = "Stopped connecting to radio station.".into();
        } else {
            let url = active.playing_url.clone();
            let name = active.station.display_name();
            active.stopped = false;
            active.was_playing = false;
            active.last_error.clear();
            active.reconnect.reset();
            self.start_radio(&url);
            self.notice = format!("Connecting to {name}.");
        }
        true
    }

    /// Handles `next` / `previous` while a radio station is active. Returns `true` if handled.
    pub(super) fn radio_step(&mut self, dir: isize) -> bool {
        if self.radio.active.is_none() {
            return false;
        }
        let len = self.stations.items.len();
        if len == 0 {
            self.notice = "No saved stations to switch to.".into();
            return true;
        }
        let current = self.radio.active.as_ref().and_then(|a| a.saved_index);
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
            return Err("No radio station is playing. Use :radio ADDRESS or press a to add one.".into());
        };
        let station = active.station.clone();
        let name = station.display_name();
        let added = self.stations.add(station).map_err(|e| e.to_string())?;
        self.stations.save().map_err(|e| e.to_string())?;
        if let Some(idx) = self.stations.items.iter().position(|s| s.url == self.radio.active.as_ref().map(|a| a.station.url.as_str()).unwrap_or_default()) {
            if let Some(a) = &mut self.radio.active {
                a.saved_index = Some(idx);
            }
        }
        Ok(if added {
            format!("Saved station {name}.")
        } else {
            format!("Updated saved station {name}.")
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
            page.notice = format!("Asking {host} for stations.");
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
                Job::Resolved { request_url, result } => {
                    if !self.radio.resolving {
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
                            }
                            self.start_radio(&url);
                            self.notice = format!("Playing radio: {name}.");
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            if let Some(active) = &mut self.radio.active {
                                active.stopped = true;
                                active.last_error = msg.clone();
                            }
                            self.notice = msg;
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
                                "No stations matched that search.".into()
                            } else {
                                format!("Found {} stations.", rows.len())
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
        if !self.radio.resolving && !self.now.path.is_empty() && !self.now.path.starts_with("player:") {
            let matches_radio = self.radio.active.as_ref().is_some_and(|a| self.now.path == a.playing_url || self.now.path == a.station.url);
            if !matches_radio {
                self.radio.active = None;
                return changed;
            }
        }
        // Check active stream for unexpected drops and schedule reconnects (transient errors only).
        let retry = {
            let Some(active) = &mut self.radio.active else { return changed };
            if self.now.playing {
                active.was_playing = true;
                active.reconnect.attempts = 0;
                active.reconnect.next_at = None;
                active.reconnect.exhausted = false;
                None
            } else if !active.stopped && !self.radio.resolving && (!self.now.error.is_empty() || active.was_playing) {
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
                        self.notice = format!("Connection lost; trying again ({attempt} of {MAX_RETRIES}).");
                        changed = true;
                        None
                    } else if active.reconnect.take_due(now) {
                        Some((active.playing_url.clone(), active.station.display_name()))
                    } else if active.reconnect.exhausted {
                        active.stopped = true;
                        let msg = format!("Could not reconnect to {} after {MAX_RETRIES} tries.", active.station.display_name());
                        active.last_error = msg.clone();
                        self.notice = msg;
                        changed = true;
                        None
                    } else {
                        None
                    }
                }
            } else {
                None
            }
        };
        if let Some((url, name)) = retry {
            self.start_radio(&url);
            self.notice = format!("Reconnecting to {name}.");
            changed = true;
        }
        changed
    }

    /// Adjusts `Playing` for the player bar when a radio station is active.
    pub(super) fn radio_overlay(&mut self, shown: &mut super::Playing) {
        if !self.radio.resolving && !shown.path.is_empty() && !shown.path.starts_with("player:") {
            let matches_radio = self.radio.active.as_ref().is_some_and(|a| shown.path == a.playing_url || shown.path == a.station.url);
            if !matches_radio {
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
        if event.kind == KeyEventKind::Repeat && !matches!(event.code, KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k')) {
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
                if let Some(removed) = self.stations.remove(page.cursor) {
                    let _ = self.stations.save();
                    page.cursor = page.cursor.min(self.stations.items.len().saturating_sub(1));
                    page.notice = format!("Removed station {}.", removed.display_name());
                }
                page.mode = RadioMode::List;
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                page.mode = RadioMode::List;
                page.notice = "Station kept.".into();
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
                if self.stations.rename(page.cursor, &text) {
                    let _ = self.stations.save();
                    page.notice = "Station name saved.".into();
                }
                page.mode = RadioMode::List;
            }
            _ => {
                edit_text(&mut text, &mut at, event);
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
                    Ok(station) => match self.stations.add(station).and_then(|_| self.stations.save()) {
                        Ok(()) => {
                            page.cursor = self.stations.items.len().saturating_sub(1);
                            page.notice = "Station added.".into();
                            page.mode = RadioMode::List;
                        }
                        Err(err) => page.notice = err.to_string(),
                    },
                    Err(err) => page.notice = err.to_string(),
                }
            }
            _ => {
                edit_text(&mut text, &mut at, event);
                page.mode = RadioMode::AddUrl { text, at };
            }
        }
    }

    fn radio_search_form_key(&mut self, event: KeyEvent) {
        let Some(page) = &mut self.radio_page else { return };
        let RadioMode::SearchForm { mut name, mut country, mut genre, mut field } = page.mode.clone() else { return };
        match event.code {
            KeyCode::Esc => {
                page.mode = RadioMode::List;
                page.notice.clear();
            }
            KeyCode::Tab | KeyCode::Down => {
                field = (field + 1) % 3;
                page.mode = RadioMode::SearchForm { name, country, genre, field };
            }
            KeyCode::BackTab | KeyCode::Up => {
                field = (field + 2) % 3;
                page.mode = RadioMode::SearchForm { name, country, genre, field };
            }
            KeyCode::Enter => {
                let query = DirectoryQuery { name, country, genre };
                self.radio_start_search(query);
            }
            _ => {
                let target = match field { 0 => &mut name, 1 => &mut country, _ => &mut genre };
                let mut at = target.len();
                edit_text(target, &mut at, event);
                page.mode = RadioMode::SearchForm { name, country, genre, field };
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
                    page.mode = RadioMode::SearchForm { name: query.name, country: query.country, genre: query.genre, field: 0 };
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
                    let msg = match self.stations.add(station).and_then(|added| self.stations.save().map(|()| added)) {
                        Ok(true) => format!("Saved station {name}."),
                        Ok(false) => format!("Updated saved station {name}."),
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
                    page.mode = RadioMode::SearchForm { name: String::new(), country: String::new(), genre: String::new(), field: 0 };
                    page.notice.clear();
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
            let _ = self.stations.save();
            page.cursor = to;
            page.notice = "Station moved.".into();
        }
    }

    pub(super) fn radio_paste(&mut self, text: &str) {
        let Some(page) = &mut self.radio_page else { return };
        let cleaned: String = text.chars().take_while(|c| !matches!(c, '\r' | '\n')).filter(|c| !c.is_control()).collect();
        match &mut page.mode {
            RadioMode::Rename { text: field, at } | RadioMode::AddUrl { text: field, at } => {
                let room = chilpa_open::MAX_LINK.saturating_sub(field.len());
                let piece: String = cleaned.chars().take(room).collect();
                field.insert_str(*at, &piece);
                *at += piece.len();
            }
            RadioMode::SearchForm { name, country, genre, field } => {
                let target = match field { 0 => name, 1 => country, _ => genre };
                let room = radio::MAX_QUERY_FIELD.saturating_sub(target.len());
                let piece: String = cleaned.chars().take(room).collect();
                target.push_str(&piece);
            }
            _ => {}
        }
    }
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
