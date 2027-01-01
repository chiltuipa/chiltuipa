//! The radio page and active radio state seam: `:radio` opens saved stations (play, add the
//! station that plays, rename, reorder, remove, search an open directory), `:radio ADDRESS`
//! resolves and plays a station (`http`, `https`, `.m3u`, `.pls`), `Space` stops and starts it,
//! and next/previous switch between saved stations.
//!
//! Invariants: the station itself is in `station.rs`, which the player uses too; all addresses are checked
//! and never logged with credentials; network work runs on a background thread and never blocks the
//! UI; directory search runs only when the listener explicitly submits a query.

use super::App;
use crate::radio::{self, DirectoryQuery, RadioError, Station, MAX_TEXT};
pub(super) use crate::station::RadioState;
use crate::station::{Heard, Order};
use chilpa_chiltuipa_open::plain;
use chilpa_chiltuipa_remote::Cmd;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Delay after the last station-change key in immersive view before connecting.
pub const IMMERSIVE_TUNE_DELAY: Duration = Duration::from_millis(500);

/// Station selected in immersive view while waiting for `IMMERSIVE_TUNE_DELAY` before connecting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingTune {
    pub(crate) station: Station,
    pub(crate) due: Instant,
    pub(crate) from_search: bool,
    pub(crate) index: usize,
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
    /// The directory search that is on its way.
    searching: Option<Receiver<Result<radio::SearchResults, RadioError>>>,
    pub mode: RadioMode,
    pub cursor: usize,
    pub top: usize,
    pub notice: String,
}

impl Default for RadioPage {
    fn default() -> Self {
        RadioPage { searching: None, mode: RadioMode::List, cursor: 0, top: 0, notice: String::new() }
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
            crate::lang::t("Remove this saved station? Press y to remove, n or Esc to keep.")
        } else {
            String::new()
        }
    }

    pub fn prompt(&self) -> String {
        match &self.mode {
            RadioMode::ConfirmRemove => self.question(),
            RadioMode::Rename { .. } => crate::lang::t("Station name:"),
            RadioMode::AddUrl { .. } => crate::lang::t("Station address:"),
            RadioMode::SearchForm { field, .. } => match field {
                0 => crate::lang::t("Name:"),
                1 => crate::lang::t("Country:"),
                _ => crate::lang::t("Kind:"),
            },
            _ => String::new(),
        }
    }

    pub fn title(&self) -> String {
        match &self.mode {
            RadioMode::SearchForm { .. } | RadioMode::SearchResults { .. } => {
                format!("{} · {}", crate::lang::t("Radio"), crate::lang::t("Directory search"))
            }
            _ => format!("{} · {}", crate::lang::t("Radio"), crate::lang::t("Saved stations")),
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

pub(crate) fn search_form_notice() -> String {
    crate::lang::t_args(" Search asks Radio Browser ({}) only when you press Enter.", &[&radio::directory_host()])
        .trim_start()
        .to_string()
}

impl App {
    /// Opens `:radio` (saved stations list).
    pub fn open_radio(&mut self) {
        self.close_pages();
        let mut page = RadioPage::default();
        // Another window may have saved a station since this one read the list.
        match crate::radio::read_stations() {
            Ok(Some(stations)) => self.stations = stations,
            Ok(None) => {}
            Err(err) => page.notice = err.to_string(),
        }
        self.radio_page = Some(page);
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

    /// Validates `raw`, then resolves and plays it on a background thread, here or in the player.
    pub fn radio_play_address(&mut self, raw: &str, name: Option<String>) -> Result<(), String> {
        let url = radio::check_station_url(raw).map_err(|e| e.to_string())?;
        let hint = name.unwrap_or_default();
        let station = self
            .stations
            .items
            .iter()
            .find(|s| s.url == url)
            .cloned()
            .unwrap_or_else(|| Station { name: plain(&hint, MAX_TEXT), url, country: String::new(), genre: String::new(), logo: String::new(), public: false });
        self.radio_play_station(station)
    }

    /// Validates and plays `station`, preserving any directory logo when not saved yet.
    pub fn radio_play_station(&mut self, mut station: Station) -> Result<(), String> {
        station.url = radio::check_station_url(&station.url).map_err(|e| e.to_string())?;
        self.pending_tune = None;
        if let Some(saved) = self.stations.items.iter().find(|s| s.url == station.url) {
            let mut merged = saved.clone();
            if merged.logo.is_empty() && !station.logo.is_empty() {
                merged.logo = station.logo;
            }
            if merged.country.is_empty() && !station.country.is_empty() {
                merged.country = station.country;
            }
            if merged.genre.is_empty() && !station.genre.is_empty() {
                merged.genre = station.genre;
            }
            station = merged;
        }
        self.notice = crate::lang::t("Connecting to radio station.");
        if self.is_remote() {
            if !station.logo.is_empty() {
                if let super::Playback::Remote(r) = &mut self.playback {
                    r.remember_station_logo(&station.url, &station.logo);
                }
            }
            self.radio_pictures.clear();
            self.tell(vec![Cmd::Station { url: station.url, name: station.name, public: station.public }]);
            return Ok(());
        }
        let previous_path = self.now.path.clone();
        if let Err(err) = self.take_chilpa_speaker_for_radio() {
            self.notice = err.clone();
            if let Some(page) = &mut self.radio_page {
                page.notice = err.clone();
            }
            return Err(err);
        }
        if self.radio.active.is_some() || self.now.live {
            self.now.title.clear();
            self.now.artist.clear();
            self.now.album.clear();
            self.now.artwork.clear();
        }
        self.radio_pictures.clear();
        self.radio.play(station, previous_path);
        Ok(())
    }

    /// Plays the saved station at `index`.
    pub fn radio_play_saved(&mut self, index: usize) {
        let Some(station) = self.stations.items.get(index).cloned() else { return };
        let _ = self.radio_play_address(&station.url, Some(station.name));
    }

    /// Clears active radio state when normal library/playlist playback starts.
    pub(super) fn radio_clear(&mut self) {
        self.handoff_speaker_to_chilpa();
        self.pending_tune = None;
        self.radio_pictures.clear();
        self.radio.clear();
    }

    /// True while an immersive station step is waiting for its debounce deadline to connect.
    pub fn pending_tune_waiting(&self) -> bool {
        self.pending_tune.is_some()
    }

    /// Whether immersive view is currently showing or browsing radio stations.
    pub(super) fn immersive_radio_active(&self) -> bool {
        self.radio_active()
            || self.radio_active_url().is_some()
            || self.now.live
            || self.radio_page.is_some()
            || self.pending_tune.is_some()
    }

    /// Hands the station, with its relay, to the player on `:detach`.
    pub fn take_detached_radio(&mut self) -> RadioState {
        std::mem::take(&mut self.radio)
    }

    /// Whether this window's own playback has a radio station as its source.
    pub fn radio_active(&self) -> bool {
        self.radio.active.is_some()
    }

    /// The address of the built-in station that is the source, here or in the player.
    pub fn radio_active_url(&self) -> Option<String> {
        self.radio
            .url()
            .map(str::to_owned)
            .or_else(|| self.remote_sound().map(|s| s.station.to_string()).filter(|url| !url.is_empty()))
    }

    /// Station name, announced song (empty if none yet), and whether it is playing.
    pub fn radio_display(&self) -> Option<(String, String, bool)> {
        if let Some(pending) = &self.pending_tune {
            return Some((pending.station.display_name(), crate::lang::t("Live radio"), self.now.playing));
        }
        let active = self.radio.active.as_ref()?;
        let (title, subtitle) = radio::format_now_playing(&active.station.display_name(), &self.now.title, &active.playing_url);
        Some((title, subtitle, self.now.playing && !active.stopped))
    }

    /// Handles `Space` (stop/start) while a radio station is active. Returns `true` if handled.
    pub(super) fn radio_toggle(&mut self) -> bool {
        self.pending_tune = None;
        // A relay of an earlier run is not there any more.
        if !self.is_remote() && self.radio.active.is_none() && radio::is_relay_address(&self.now.path) {
            return true;
        }
        if self.radio.active.is_none() {
            if self.is_remote() && self.now.live {
                if self.now.playing && !self.now.paused {
                    let name = self.now.title.clone();
                    self.stop_playing();
                    self.notice = if name.is_empty() {
                        crate::lang::t("Stopped connecting to radio station.")
                    } else {
                        crate::lang::t_args("Stopped {}.", &[&name])
                    };
                } else {
                    // The player knows whether it is still connecting (then this stops) or stopped.
                    self.tell(vec![Cmd::Toggle]);
                }
                return true;
            }
            return false;
        }
        let playing_now = if self.radio.cast_active() {
            self.radio.cast_playing() || self.radio.cast_connecting()
        } else {
            self.now.playing && !self.now.paused
        };
        let (order, said) = self.radio.toggle(playing_now);
        self.radio_order(order);
        self.notice = said;
        true
    }

    fn radio_order(&mut self, order: Option<Order>) {
        match order {
            Some(Order::Open(wire)) => self.play_radio_url(&wire),
            Some(Order::Stop) => self.stop_facade_for_radio(),
            None => {}
        }
    }

    /// Handles `next` / `previous` while this window's own station is active. A window of a player
    /// sends its usual command: the player steps.
    pub(super) fn radio_step(&mut self, dir: isize) -> bool {
        if self.radio.active.is_none() {
            return false;
        }
        match self.radio.neighbour(&self.stations, dir) {
            Some(station) => {
                let _ = self.radio_play_address(&station.url, Some(station.name));
            }
            None => self.notice = crate::lang::t("No saved stations to switch to."),
        }
        true
    }

    /// Saves the currently active radio station to `stations.json`.
    pub fn radio_add_current(&mut self) -> Result<String, String> {
        let station = match (&self.radio.active, self.radio_active_url()) {
            (Some(active), _) => active.station.clone(),
            (None, Some(url)) => {
                let saved = self.stations.items.iter().find(|s| s.url == url).cloned();
                let logo = self.remote_station_logo(&url, saved.as_ref());
                match saved {
                    Some(mut s) => {
                        if s.logo.is_empty() && !logo.is_empty() {
                            s.logo = logo;
                        }
                        s
                    }
                    None => Station {
                        name: plain(&self.remote_sound().map(|s| s.station_name.to_string()).unwrap_or_default(), MAX_TEXT),
                        url,
                        country: String::new(),
                        genre: String::new(),
                        logo,
                        public: self.remote_sound().is_some_and(|s| s.station_public),
                    },
                }
            }
            (None, None) => return Err(crate::lang::t("No radio station is playing. Use :radio ADDRESS or press A to add one.")),
        };
        let name = station.display_name();
        let added = crate::radio::change_stations(&mut self.stations, |s| s.add(station)).map_err(|e| e.to_string())?;
        Ok(if added {
            crate::lang::t_args("Saved station {}.", &[&name])
        } else {
            crate::lang::t_args("Updated saved station {}.", &[&name])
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
            page.notice = crate::lang::t_args("Asking {} for stations.", &[&host]);
        }
        let (tell, told) = channel();
        if let Some(page) = &mut self.radio_page {
            page.searching = Some(told);
        }
        let _ = std::thread::Builder::new().name("chiltuipa-radio-search".into()).spawn(move || {
            let _ = tell.send(radio::search_directory_with_skipped(&query));
        });
    }

    fn radio_searched(&mut self) -> bool {
        let Some(page) = &mut self.radio_page else { return false };
        let Some(result) = page.searching.as_ref().and_then(|told| told.try_recv().ok()) else { return false };
        page.searching = None;
        let RadioMode::SearchResults { rows, cursor, top, busy, .. } = &mut page.mode else { return true };
        *busy = false;
        match result {
            Ok(found) => {
                let skipped = found.skipped;
                *rows = found.stations;
                *cursor = 0;
                *top = 0;
                page.notice = match (rows.len(), skipped) {
                    (0, 0) => crate::lang::t("No stations matched that search."),
                    (0, s) => crate::lang::t_args("No stations matched that search ({} left out).", &[&s.to_string()]),
                    (n, 0) => crate::lang::t_args("Found {} stations.", &[&n.to_string()]),
                    (n, s) => crate::lang::t_args("Found {} stations ({} left out).", &[&n.to_string(), &s.to_string()]),
                };
            }
            Err(err) => {
                rows.clear();
                page.notice = err.to_string();
            }
        }
        true
    }

    /// Collects search results and, for a window that plays by itself, looks after its station.
    #[cfg(test)]
    pub(super) fn radio_tick(&mut self, last: bool) -> bool {
        let error = self.now.error.clone();
        self.radio_tick_error(last, &error)
    }

    /// Collects search results and, for a window that plays by itself, looks after its station.
    /// Uses `raw_error` (the facade error before `radio_overlay` translates it) so permanent errors stay permanent.
    pub(super) fn radio_tick_error(&mut self, last: bool, raw_error: &str) -> bool {
        let tuned = if self.pending_tune.as_ref().is_some_and(|p| Instant::now() >= p.due) {
            if let Some(pending) = self.pending_tune.take() {
                let _ = self.radio_play_station(pending.station);
                true
            } else {
                false
            }
        } else {
            false
        };
        let on_speaker = self.radio.cast_active();
        let searched = self.radio_searched();
        let (speaker, loading) = (self.api.cast_destination(), self.api.awaiting_audio());
        let turn = self.radio.tick(Heard {
            playing: self.now.playing, seconds: self.now.seconds, error: raw_error, path: &self.now.path, last,
            speaker: speaker.as_deref(), loading,
        });
        self.radio_order(turn.order);
        if let Some(said) = turn.said {
            self.notice = said;
            if on_speaker && !self.radio.cast_active() {
                self.speaker_gave_up();
            }
        }
        // A speaker session that ended mid-tick (after `radio_overlay` read it)
        // must not leave `self.now` claiming the station is still playing.
        let speaker_ended = on_speaker && !self.radio.cast_active();
        if let Some(active) = self.radio.active.as_ref().filter(|a| speaker_ended && a.stopped) {
            self.now.playing = false;
            self.now.paused = false;
            if !active.last_error.is_empty() {
                self.now.error = active.last_error.clone();
            }
        }
        let art_changed = self.radio_pictures_tick();
        tuned || searched || turn.changed || art_changed
    }

    fn radio_pictures_tick(&mut self) -> bool {
        let res = self.radio_pictures.collect(|found| {
            let standin_cover = if found.cover.is_none() && found.album_id > 0 {
                let p = super::standin::standin_in(&mut self.api, &mut self.standins, self.standin_kept, found.album_id, String::new());
                (!p.is_empty() && std::path::Path::new(&p).is_file()).then_some(p)
            } else {
                None
            };
            let (album_certain, year) = super::radio_cover::resolve_certain_year(
                found.album_certain,
                found.album_id,
                &found.album_ids,
                |id| self.api.album(id).and_then(|a| a.year),
            );
            let artist_photo = found.artist_exact_name.as_deref().and_then(|name| {
                let p = self.api.artist_art(name);
                (!p.is_empty() && std::path::Path::new(&p).is_file()).then_some(p)
            });
            super::radio_cover::LibraryExtras { standin_cover, album_certain, year, artist_photo }
        });
        if res.changed && (self.radio.active.is_some() || self.is_remote() && self.now.live) && self.pending_tune.is_none() {
            let art = self.radio_pictures.shown();
            self.now.artwork = art.path;
            self.now.album = art.album;
        }
        if let Some((key, gen, song)) = res.online_cover {
            self.radio_pictures.spawn_online_cover(key, gen, song);
        }
        if let Some((key, gen, song)) = res.portrait {
            self.radio_pictures.spawn_portrait(key, gen, song);
        }
        res.changed
    }

    fn radio_pictures_observe(
        &mut self,
        station_url: &str,
        station_name: &str,
        logo_url: &str,
        stream_title: &str,
        restored: bool,
        public: bool,
    ) {
        let online = super::radio_cover::online_pictures_allowed();
        let work = self.radio_pictures.observe(
            station_url,
            station_name,
            logo_url,
            stream_title,
            restored,
            online,
        );
        if let Some((key, gen, song)) = work.library {
            if self.worker.is_none() {
                self.worker = self.api.query_worker();
            }
            let tx = self.radio_pictures.sender();
            let song_key = super::radio_cover::song_key_of(&song);
            let tx_cb = tx.clone();
            let key_cb = key.clone();
            let song_key_cb = song_key.clone();
            let sent = self.worker.as_ref().is_some_and(|worker| {
                worker.submit_checked(move |result| {
                    let found = match result {
                        Ok(reader) => super::radio_cover::lookup_library(reader, &song),
                        Err(_) => super::radio_cover::LibraryMatch::default(),
                    };
                    let _ = tx_cb.send(super::radio_cover::Answer::Library {
                        key: key_cb,
                        gen,
                        song_key: song_key_cb,
                        found,
                    });
                })
            });
            if !sent {
                self.worker = None;
                let _ = tx.send(super::radio_cover::Answer::Library {
                    key,
                    gen,
                    song_key,
                    found: super::radio_cover::LibraryMatch::default(),
                });
            }
        }
        if let Some((key, gen, song)) = work.online_cover {
            self.radio_pictures.spawn_online_cover(key, gen, song);
        }
        if let Some((key, gen, song)) = work.portrait {
            self.radio_pictures.spawn_portrait(key, gen, song);
        }
        if let Some((origin_url, logo_url)) = work.logo {
            self.radio_pictures.spawn_logo(origin_url, logo_url, public);
        }
    }

    /// Handles `j`/`k`, `Up`/`Down` (station change with debounced connect) and `h`/`l`,
    /// `Left`/`Right` (picture stepping hook) inside the immersive view for live radio.
    pub(super) fn immersive_radio_key(&mut self, event: &KeyEvent) -> bool {
        if !self.immersive
            || self.sheet.is_some()
            || self.menu.is_some()
            || self.command.is_some()
            || self.playlist_asks()
            || !self.immersive_radio_active()
            || !event.modifiers.is_empty()
            || event.kind == KeyEventKind::Release
        {
            return false;
        }
        if let Some(pressed) = crate::keys::shown(event) {
            if self.api.shortcut_shown("ui.focusMode") == pressed {
                return false;
            }
        }
        if let KeyCode::Char(c @ ('h' | 'j' | 'k' | 'l')) = event.code {
            if self.bound_by_hand(c) {
                return false;
            }
        }
        match event.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.immersive_station_step(1);
                true
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.immersive_station_step(-1);
                true
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if event.kind == KeyEventKind::Press {
                    self.immersive_picture_step(1);
                }
                true
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if event.kind == KeyEventKind::Press {
                    self.immersive_picture_step(-1);
                }
                true
            }
            _ => false,
        }
    }

    fn immersive_station_step(&mut self, dir: isize) {
        let from_search = matches!(
            self.radio_page.as_ref().map(|p| &p.mode),
            Some(RadioMode::SearchResults { .. })
        );
        let active_url = self.radio_active_url();
        let pending_idx = self.pending_tune.as_ref().filter(|p| p.from_search == from_search).map(|p| p.index);
        let (next_idx, station) = if from_search {
            let Some(page) = self.radio_page.as_mut() else { return };
            let RadioMode::SearchResults { rows, cursor, .. } = &mut page.mode else { return };
            if rows.is_empty() {
                self.notice = crate::lang::t("No stations to switch to.");
                return;
            }
            let len = rows.len();
            let cur = pending_idx
                .map(|i| i.min(len - 1))
                .or_else(|| active_url.as_deref().and_then(|u| rows.iter().position(|s| s.url == u)))
                .unwrap_or((*cursor).min(len - 1));
            let next = (cur as isize + dir).rem_euclid(len as isize) as usize;
            *cursor = next;
            (next, rows[next].clone())
        } else {
            let items = &self.stations.items;
            if items.is_empty() {
                self.notice = crate::lang::t("No saved stations to switch to.");
                return;
            }
            let len = items.len();
            let cur = pending_idx
                .map(|i| i.min(len - 1))
                .or_else(|| active_url.as_deref().and_then(|u| items.iter().position(|s| s.url == u)))
                .or_else(|| {
                    self.radio_page.as_ref().and_then(|p| match p.mode {
                        RadioMode::List => Some(p.cursor.min(len - 1)),
                        _ => None,
                    })
                });
            let next = match cur {
                Some(i) => (i as isize + dir).rem_euclid(len as isize) as usize,
                None if dir >= 0 => 0,
                None => len - 1,
            };
            if let Some(page) = self.radio_page.as_mut() {
                if matches!(page.mode, RadioMode::List) {
                    page.cursor = next;
                }
            }
            (next, items[next].clone())
        };
        let name = station.display_name();
        self.pending_tune = Some(PendingTune {
            station,
            due: Instant::now() + self.immersive_tune_delay,
            from_search,
            index: next_idx,
        });
        self.now.live = true;
        self.now.title = name.clone();
        self.now.artist = crate::lang::t("Live radio");
        self.now.album.clear();
        self.now.artwork.clear();
        self.now.total = 0.0;
        self.now.error.clear();
        self.notice = crate::lang::t_args("Tuning to {}…", &[&name]);
    }

    /// Steps between available pictures for what plays in immersive view (`h`/`l`, `Left`/`Right`):
    /// cover, artist photo, station logo, and the drawn radio.
    fn immersive_picture_step(&mut self, dir: isize) {
        let (count, slot) = self.radio_pictures.step(dir);
        if count <= 1 {
            if self.now.artwork.is_empty() {
                self.notice = crate::lang::t("No other picture for this station.");
            } else {
                self.notice = crate::lang::t("Only one picture is available for this station.");
            }
            return;
        }
        let art = self.radio_pictures.shown();
        self.now.artwork = art.path;
        self.now.album = art.album;
        self.notice = slot.notice_label();
    }

    fn remote_station_logo(&mut self, station_url: &str, saved: Option<&Station>) -> String {
        if let Some(logo) = saved.map(|s| s.logo.as_str()).filter(|l| !l.is_empty()) {
            return logo.to_string();
        }
        let super::Playback::Remote(r) = &mut self.playback else { return String::new() };
        if let Some(logo) = r.station_logo_for(station_url) {
            return logo.to_string();
        }
        let found = radio::load_last()
            .find(station_url)
            .map(|s| s.logo.clone())
            .unwrap_or_default();
        r.remember_station_logo(station_url, &found);
        found
    }

    /// Adjusts `Playing` for the player bar when a radio station is active.
    pub(super) fn radio_overlay(&mut self, shown: &mut super::Playing) {
        if let Some(left) = self.radio.restore_left(&shown.path, shown.live, !shown.playing || shown.paused, self.api.keep_queue(), || self.stations.clone()) {
            crate::player::engine::take_out(&mut self.api, |path| path == left);
            (shown.path, shown.playing, shown.paused) = (String::new(), false, false);
        }
        self.radio.follow(&shown.path);
        if let Some(pending) = &self.pending_tune {
            shown.live = true;
            shown.title = pending.station.display_name();
            shown.artist = crate::lang::t("Live radio");
            shown.album.clear();
            shown.artwork.clear();
            shown.total = 0.0;
            shown.error.clear();
            return;
        }
        // Until the station's stream is what plays, the title is still the one of what played before.
        if self.radio.active.is_some() && !shown.path.is_empty() && !self.radio.on_stream(&shown.path) {
            shown.title.clear();
        }
        let Some(active) = &self.radio.active else {
            // Window attached to a background player: resolve cover, artist photo, and station logo too.
            let Some(sound) = self.remote_sound().filter(|s| shown.live && !s.station.is_empty()) else {
                if self.radio_pictures.has_station() {
                    self.radio_pictures.clear();
                }
                return;
            };
            let station_url = sound.station.to_string();
            let saved = self.stations.items.iter().find(|s| s.url == station_url).cloned();
            let station_name = saved
                .as_ref()
                .map(Station::display_name)
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    if sound.station_name.is_empty() {
                        radio::station_host(&station_url)
                    } else {
                        sound.station_name.to_string()
                    }
                });
            let public = sound.station_public || saved.as_ref().is_some_and(|s| s.public);
            let station_logo = self.remote_station_logo(&station_url, saved.as_ref());
            let stream_title = if shown.title.is_empty()
                || shown.title == station_name
                || shown.artist == chilpa_i18n::t("Live radio")
            {
                String::new()
            } else {
                shown.title.clone()
            };
            let restored = !shown.playing && !shown.paused && stream_title.is_empty();
            self.radio_pictures_observe(&station_url, &station_name, &station_logo, &stream_title, restored, public);
            let art = self.radio_pictures.shown();
            shown.artwork = art.path;
            shown.album = art.album;
            return;
        };
        shown.live = true;
        let restored = self.radio.is_restored_stopped();
        let cast_snap = self.radio.cast_snapshot();
        let raw_title = match &cast_snap {
            Some(snap) => snap.stream_title.clone(),
            None => shown.title.clone(),
        };
        let stream_title = if restored { String::new() } else { raw_title };
        let station_url = active.station.url.clone();
        let station_name = active.station.display_name();
        let station_logo = active.station.logo.clone();
        let public = active.station.public;
        let (title, subtitle) = radio::format_now_playing(&station_name, &stream_title, &active.playing_url);
        shown.title = title;
        shown.artist = subtitle;
        shown.total = 0.0;
        if let Some(snap) = &cast_snap {
            use crate::station_cast::CastPhase;
            if !self.radio.cast_switching || matches!(snap.phase, CastPhase::Playing) {
                shown.playing = matches!(snap.phase, CastPhase::Playing);
                shown.paused = matches!(snap.phase, CastPhase::Paused | CastPhase::Stopped);
            }
            if !snap.mime.is_empty() {
                shown.source = snap.mime.clone();
            } else if shown.source.is_empty() {
                shown.source = crate::lang::t("Live radio");
            }
            if !snap.error.is_empty() {
                shown.error = snap.error.clone();
            }
        }
        if shown.path.is_empty() {
            shown.path = active.playing_url.clone();
        }
        let active_last_err = active.last_error.clone();
        let was_playing = active.was_playing;
        self.radio_pictures_observe(&station_url, &station_name, &station_logo, &stream_title, restored, public);
        let art = self.radio_pictures.shown();
        shown.artwork = art.path;
        shown.album = art.album;
        if restored {
            shown.seconds = 0.0;
            shown.paused = false;
            if !was_playing {
                shown.playing = false;
            }
            if active_last_err.is_empty() {
                shown.error.clear();
            }
        }
        // While the station sounds an error is about something else, such as music that could not start.
        if !shown.error.is_empty() && cast_snap.is_none() && !shown.playing {
            shown.error = radio::classify_error(&shown.error).to_string();
        } else if !active_last_err.is_empty() && !shown.playing {
            shown.error = active_last_err;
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
                // By its address: its place may have changed in another window.
                if let Some(removed) = self.stations.items.get(page.cursor).cloned() {
                    match crate::radio::change_stations(&mut self.stations, |s| Ok(s.position(&removed.url).and_then(|at| s.remove(at)))) {
                        Ok(_) => {
                            page.cursor = page.cursor.min(self.stations.items.len().saturating_sub(1));
                            page.notice = crate::lang::t_args("Removed station {}.", &[&removed.display_name()]);
                        }
                        Err(err) => page.notice = err.to_string(),
                    }
                }
                page.mode = RadioMode::List;
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                page.mode = RadioMode::List;
                page.notice = crate::lang::t("Station kept.");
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
                if let Some((url, old_name)) = self.stations.items.get(page.cursor).map(|s| (s.url.clone(), s.name.clone())) {
                    // By its address: its place may have changed in another window.
                    match crate::radio::change_stations(&mut self.stations, |s| Ok(s.position(&url).filter(|at| s.rename(*at, &text)))) {
                        Ok(renamed) => {
                            page.notice.clear();
                            if let Some(at) = renamed {
                                page.cursor = at;
                                let new_name = self.stations.items[at].name.clone();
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
                                page.notice = crate::lang::t("Station name saved.");
                            }
                        }
                        Err(err) => page.notice = err.to_string(),
                    }
                }
                page.mode = RadioMode::List;
            }
            _ => {
                edit_text(&mut text, &mut at, event, chilpa_chiltuipa_open::MAX_LINK, MAX_TEXT);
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
                    Ok(station) => match crate::radio::change_stations(&mut self.stations, |s| s.add(station)) {
                        Ok(_) => {
                            page.cursor = self.stations.items.len().saturating_sub(1);
                            page.notice = crate::lang::t("Station added.");
                            page.mode = RadioMode::List;
                        }
                        Err(err) => page.notice = err.to_string(),
                    },
                    Err(err) => page.notice = err.to_string(),
                }
            }
            _ => {
                edit_text(&mut text, &mut at, event, chilpa_chiltuipa_open::MAX_LINK, chilpa_chiltuipa_open::MAX_LINK);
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
                    if let Err(err) = self.radio_play_station(station) {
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
                    let msg = match crate::radio::change_stations(&mut self.stations, |s| s.add(station)) {
                        Ok(true) => crate::lang::t_args("Saved station {}.", &[&name]),
                        Ok(false) => crate::lang::t_args("Updated saved station {}.", &[&name]),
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
            KeyCode::Char('e') if plain_key => {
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
        let (Some(moved), Some(passed)) = (self.stations.items.get(from).map(|s| s.url.clone()), self.stations.items.get(to).map(|s| s.url.clone())) else { return };
        if from == to {
            return;
        }
        // By address: another window may have changed the places.
        let done = crate::radio::change_stations(&mut self.stations, |s| {
            Ok(s.position(&moved).zip(s.position(&passed)).filter(|(from, to)| s.move_item(*from, *to)))
        });
        match done {
            Ok(Some((_, to))) => {
                page.cursor = to;
                page.notice = crate::lang::t("Station moved.");
            }
            Ok(None) => page.cursor = page.cursor.min(self.stations.items.len().saturating_sub(1)),
            Err(err) => page.notice = err.to_string(),
        }
    }

    pub(super) fn radio_paste(&mut self, text: &str) {
        let Some(page) = &mut self.radio_page else { return };
        let cleaned: String = text.chars().take_while(|c| !matches!(c, '\r' | '\n')).filter(|c| !c.is_control()).collect();
        match &mut page.mode {
            RadioMode::Rename { text: field, at } => {
                paste_bounded(field, at, &cleaned, chilpa_chiltuipa_open::MAX_LINK, MAX_TEXT);
            }
            RadioMode::AddUrl { text: field, at } => {
                paste_bounded(field, at, &cleaned, chilpa_chiltuipa_open::MAX_LINK, chilpa_chiltuipa_open::MAX_LINK);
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
    use crate::radio::{Reconnect, Resolved};
    use crate::station::ActiveRadio;
    use std::time::{Duration, Instant};

    fn test_app() -> (crate::services::TestProfile, App) {
        let (api, profile) = crate::services::capture_facade();
        let term = crate::term::Terminal {
            name: "test".into(),
            tmux: false,
            colors: None,
            text: None,
            dark: true,
            art: crate::art::Kind::Off,
        };
        (profile, App::new(api, term, false))
    }

    #[test]
    fn reconnect_exhausts_after_three_retries_and_survives_connect_timeout() {
        let (_profile, mut app) = test_app();
        let url = "https://retry.example/live".to_string();
        app.radio.active = Some(ActiveRadio {
            station: Station::new("Retry FM", &url, "", "").unwrap(),
            playing_url: url.clone(),
            stopped: false,
            was_playing: true,
            reconnect: Reconnect::default(),
            last_error: String::new(),
            resolved: true,
            private: false,
            public: false,
            previous_path: String::new(),
            wire_url: url.clone(),
            connect_started: None,
            hls_cursor: std::sync::Arc::new(std::sync::Mutex::new(crate::radio::HlsCursor::default())),
            last_resolved: None,
        });
        // Initial drop schedules retry 1 of 3.
        app.radio_tick(false);
        assert!(app.notice.contains("1 of 3"), "{}", app.notice);
        assert!(!app.radio.active.as_ref().unwrap().stopped);

        // Retry 1 due -> spawns resolve -> fails with NoNetwork -> schedules retry 2 of 3.
        app.radio.active.as_mut().unwrap().reconnect.next_at = Some(Instant::now() - Duration::from_secs(1));
        app.radio_tick(false);
        assert!(app.radio.resolving);
        app.radio.answer(&url, 0, Err(RadioError::NoNetwork));
        app.radio_tick(false);
        assert!(app.notice.contains("2 of 3"), "{}", app.notice);
        assert!(!app.radio.active.as_ref().unwrap().stopped);

        // Retry 2 due -> resolves Ok -> start_radio sets connect_started -> times out with empty error -> schedules retry 3 of 3.
        app.radio.active.as_mut().unwrap().reconnect.next_at = Some(Instant::now() - Duration::from_secs(1));
        app.radio_tick(false);
        app.radio.answer(&url, 0, Ok(Resolved { url: url.clone(), name: "Retry FM".into(), content_type: "audio/mpeg".into(), private: false }));
        app.radio_tick(false);
        // The case under test: the connect times out with no error from the player.
        let active = app.radio.active.as_mut().unwrap();
        active.reconnect.attempts = 2;
        active.reconnect.next_at = None;
        active.was_playing = false;
        active.connect_started = Some(Instant::now() - radio::PROBE_TIMEOUT - Duration::from_secs(1));
        app.now.playing = false;
        app.now.error.clear();
        app.notice.clear();
        app.radio_tick(false);
        assert!(app.notice.contains("3 of 3"), "{}", app.notice);
        assert!(app.radio.active.as_ref().unwrap().connect_started.is_none());
        assert!(app.radio.active.as_ref().unwrap().reconnect.next_at.is_some());

        // Retry 3 due -> resolves Err(NoNetwork) -> exhausts and stops!
        app.radio.active.as_mut().unwrap().reconnect.next_at = Some(Instant::now() - Duration::from_secs(1));
        app.radio_tick(false);
        app.radio.answer(&url, 0, Err(RadioError::NoNetwork));
        app.radio_tick(false);
        assert!(app.notice.contains("after 3 tries"), "{}", app.notice);
        assert!(app.radio.active.as_ref().unwrap().stopped);
    }

    #[test]
    fn a_speaker_that_fails_in_the_middle_of_a_tick_is_said_on_the_outputs_page() {
        use crate::station_cast::{CastPhase, CastTarget};
        let (_profile, mut app) = test_app();
        app.radio_play_address("https://quiet.example/live", Some("Quiet FM".into())).unwrap();
        app.radio.resolving = false;
        let url = "https://quiet.example/live".to_string();
        app.radio.active.as_mut().unwrap().last_resolved = Some(Resolved { url, name: "Quiet FM".into(), content_type: "audio/mpeg".into(), private: false });
        // Nothing listens at the speaker's address.
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let id = "cast:dlna:uuid:gone".to_string();
        let device = chilpa_cast::Device {
            id: "uuid:gone".into(), name: "Gone".into(), model: String::new(), kind: chilpa_cast::Kind::Dlna,
            address: gone, description: format!("http://{gone}/device.xml"),
        };
        app.outputs = Some(chilpa_chiltuipa_outputs::Model::new(Vec::new(), String::new(), (String::new(), String::new())));
        app.outputs_asked = Some(crate::app::outputs::OutputAsked {
            id: id.clone(), name: "Gone".into(), stale_error: String::new(), stale_cast: String::new(), stale_failed: 0, cast_req: None,
        });
        app.radio.switch_to_speaker(CastTarget { output_id: id, device }, false, None).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while app.radio.cast_snapshot().is_some_and(|s| s.phase != CastPhase::Failed) {
            assert!(Instant::now() < until, "the speaker never failed");
            std::thread::sleep(Duration::from_millis(10));
        }
        // The outputs were looked at earlier in this tick, when the speaker was still being asked.
        app.radio_tick_error(false, "");
        assert!(!app.notice.is_empty());
        assert_eq!(app.outputs.as_ref().unwrap().notice, app.notice);
        assert!(!app.output_pending(), "the choice still waits for an answer");
    }

    #[test]
    fn a_speaker_that_stops_in_the_middle_of_a_tick_stops_now_playing() {
        use crate::station_cast::{CastPhase, CastTarget};
        let (_profile, mut app) = test_app();
        app.radio_play_address("https://quiet.example/live", Some("Quiet FM".into())).unwrap();
        app.radio.resolving = false;
        let url = "https://quiet.example/live".to_string();
        app.radio.active.as_mut().unwrap().last_resolved = Some(Resolved { url, name: "Quiet FM".into(), content_type: "audio/mpeg".into(), private: false });
        // Nothing listens at the speaker's address.
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let device = chilpa_cast::Device {
            id: "uuid:gone-now".into(), name: "Gone".into(), model: String::new(), kind: chilpa_cast::Kind::Dlna,
            address: gone, description: format!("http://{gone}/device.xml"),
        };
        app.radio.switch_to_speaker(CastTarget { output_id: "cast:dlna:uuid:gone-now".into(), device }, false, None).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while app.radio.cast_snapshot().is_some_and(|s| s.phase != CastPhase::Failed) {
            assert!(Instant::now() < until, "the speaker never failed");
            std::thread::sleep(Duration::from_millis(10));
        }
        // Simulate `radio_overlay` having run earlier in the same tick, before the speaker ended.
        app.now.playing = true;
        app.now.paused = false;
        app.now.error.clear();
        app.radio_tick_error(false, "");
        assert!(!app.radio.cast_active(), "the speaker session should be gone");
        assert!(!app.now.playing, "now.playing must clear in the same tick the speaker ends");
        assert!(!app.now.paused, "now.paused must clear in the same tick the speaker ends");
        assert!(!app.notice.is_empty());
        assert_eq!(app.now.error, app.notice);
    }

    #[test]
    fn a_permanent_error_is_known_by_the_players_words_and_not_by_the_translated_ones() {
        for (raw, retried) in [("HTTP 404 Not Found", false), ("connection reset", true)] {
            let (_profile, mut app) = test_app();
            app.radio_play_address("https://gone.example/live", Some("Gone FM".into())).unwrap();
            app.radio.resolving = false;
            app.radio.active.as_mut().unwrap().was_playing = true;
            // What the window shows by now, in a language `classify_error` does not read.
            app.now.error = "Die Adresse des Senders wurde nicht gefunden.".into();
            app.radio_tick_error(false, raw);
            assert_eq!(app.radio.active.as_ref().unwrap().stopped, !retried, "{raw}: {}", app.notice);
            assert_eq!(app.notice.contains("1 of 3"), retried, "{raw}: {}", app.notice);
        }
    }

    #[test]
    fn the_tries_start_again_only_after_some_seconds_of_sound() {
        let (_profile, mut app) = test_app();
        app.radio_play_address("https://retry.example/live", Some("Retry FM".into())).unwrap();
        app.radio.resolving = false;
        app.radio.active.as_mut().unwrap().reconnect.attempts = 2;
        app.now.playing = true;
        // The facade says "playing" before any sound.
        for (seconds, attempts) in [(0.0, 2), (3.0, 2), (12.0, 0)] {
            app.now.seconds = seconds;
            app.radio_tick(false);
            assert_eq!(app.radio.active.as_ref().unwrap().reconnect.attempts, attempts, "after {seconds} s");
        }
    }

    #[test]
    fn stale_resolve_reply_does_not_clear_newer_station_resolving() {
        let (_profile, mut app) = test_app();
        app.radio_play_address("https://one.example/live", Some("One".into())).unwrap();
        app.radio_play_address("https://two.example/live", Some("Two".into())).unwrap();

        // Stale reply for A arrives first: must not clear resolving or start A.
        app.radio.answer("https://one.example/live", 1, Ok(Resolved { url: "https://one.example/live".into(), name: "One".into(), content_type: "audio/mpeg".into(), private: false }));
        app.radio_tick(false);
        assert!(app.radio.resolving, "stale reply cleared resolving for B");
        assert_eq!(app.radio.active.as_ref().unwrap().station.url, "https://two.example/live");

        // B's reply arrives and is accepted.
        app.radio.answer("https://two.example/live", 0, Ok(Resolved { url: "https://two.example/live".into(), name: "Two".into(), content_type: "audio/mpeg".into(), private: false }));
        app.radio_tick(false);
        assert!(!app.radio.resolving);
        assert!(app.radio.active.as_ref().unwrap().resolved, "B's reply was dropped");
    }

    #[test]
    fn detach_hands_the_relay_over_so_it_outlives_the_window() {
        let (_profile, mut app) = test_app();
        // A public address: nothing is asked of it until a client asks the relay.
        let url = "https://radio.example/live".to_string();
        let relay = radio::PlayRelay::start(&url, &url, false).unwrap();
        let addr = relay.local_url().strip_prefix("http://").unwrap().split('/').next().unwrap().to_string();
        app.radio.relay = Some(relay);
        let handed = app.take_detached_radio();
        drop(app);
        assert!(std::net::TcpStream::connect(&addr).is_ok(), "the relay closed with the window");
        drop(handed);
    }

    #[test]
    fn radio_paste_respects_utf8_byte_and_char_caps() {
        let (_profile, mut app) = test_app();
        app.open_radio();
        app.radio_page.as_mut().unwrap().mode = RadioMode::AddUrl { text: String::new(), at: 0 };
        let emoji = "🦀".repeat(chilpa_chiltuipa_open::MAX_LINK);
        app.radio_paste(&emoji);
        let RadioMode::AddUrl { text, .. } = &app.radio_page.as_ref().unwrap().mode else { panic!() };
        assert!(text.len() <= chilpa_chiltuipa_open::MAX_LINK, "bytes exceeded: {}", text.len());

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

    #[test]
    fn restored_station_without_error_clears_leftover_player_error() {
        let (_profile, mut app) = test_app();
        let url = "https://jazz.example/live".to_string();
        app.radio.active = Some(ActiveRadio {
            station: Station::new("Jazz FM", &url, "", "").unwrap(),
            playing_url: url.clone(),
            stopped: true,
            was_playing: false,
            reconnect: Reconnect::default(),
            last_error: String::new(),
            resolved: false,
            private: false,
            public: false,
            previous_path: String::new(),
            wire_url: String::new(),
            connect_started: None,
            hls_cursor: std::sync::Arc::new(std::sync::Mutex::new(crate::radio::HlsCursor::default())),
            last_resolved: None,
        });
        let mut shown = super::super::Playing {
            path: url,
            error: "stale player error".into(),
            ..Default::default()
        };
        app.radio_overlay(&mut shown);
        assert!(shown.error.is_empty(), "restored station with empty last_error must clear leftover error, got: {:?}", shown.error);
    }

    #[test]
    fn immersive_step_in_search_results_preserves_station_logo_after_delay() {
        let (_profile, mut app) = test_app();
        app.open_radio();
        app.immersive = true;
        app.now.live = true;
        app.immersive_tune_delay = Duration::ZERO;
        let s1 = Station::with_logo(
            "One FM",
            "https://one.example/live",
            "US",
            "jazz",
            "https://one.example/live",
            "https://one.example/logo.png",
        ).unwrap();
        let s2 = Station::with_logo(
            "Two FM",
            "https://two.example/live",
            "US",
            "jazz",
            "https://two.example/live",
            "https://two.example/logo.png",
        ).unwrap();
        app.radio_page.as_mut().unwrap().mode = RadioMode::SearchResults {
            query: DirectoryQuery { name: "jazz".into(), ..Default::default() },
            rows: vec![s1, s2],
            cursor: 0,
            top: 0,
            busy: false,
        };
        let key = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
        assert!(app.immersive_radio_key(&key));
        app.radio_tick(false);
        let active = app.radio.active.as_ref().expect("station should be active after delay");
        assert_eq!(active.station.url, "https://two.example/live");
        assert_eq!(active.station.logo, "https://two.example/logo.png");
    }

    #[test]
    fn unavailable_library_worker_does_not_leave_library_pending_stuck() {
        let (_profile, mut app) = test_app();
        let prev = chilpa_stream::network::current();
        chilpa_stream::network::configure(chilpa_stream::network::Policy { offline: true, ..prev });
        let url = "https://jazz.example/live";
        app.radio_pictures_observe(url, "Jazz FM", "", "Miles Davis - So What", false, false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.radio_pictures.library_waiting() && Instant::now() < deadline {
            app.radio_tick(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        chilpa_stream::network::configure(prev);
        assert!(!app.radio_pictures.library_waiting(), "library_pending must not stay stuck when worker cannot open library");
        let next = app.radio_pictures.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
        assert!(next.library.is_none(), "library query should already be marked done");
        assert!(next.online_cover.is_some(), "online cover must not stay blocked by stuck library_pending");
    }
}
