//! What each action does, by the name the facade gives it: playback,
//! navigation, settings and the filter. These are the calls into
//! `chilpa-api`; the window's state is changed here and nowhere else except
//! in the list, command line and key modules that call `run`.
//!
//! Invariants: `run` is the only way an action is done, whether a key or a
//! command line asked for it; an action the console does not have leaves a
//! notice and changes nothing else; a locked volume is never written.

use super::{route, App};
use chilpa_api::navigation::{Route, Screen};
use chilpa_api::Repeat;
use serde_json::Value;

impl App {
    /// Does an action by the name the facade gives it. `args` is what the
    /// command line adds, or null.
    pub fn run(&mut self, action: &str, args: &Value) {
        let argument = args["argument"].as_str();
        if let Some(step) = action.strip_prefix("list.") {
            return self.list(step);
        }
        match action {
            "commands.open" => self.open_command(""),
            "commands.refresh" => {}
            "search.next" => self.step_result(1),
            "search.previous" => self.step_result(-1),
            "playback.play" => {
                if self.radio_active() && (!self.now.playing || self.now.paused) {
                    let _ = self.radio_toggle();
                } else if self.remote_station_on() && (!self.now.playing || self.now.paused) {
                    self.set_paused(false);
                } else if self.now.paused {
                    self.hold_still(false);
                } else if !self.now.playing {
                    self.start_queue();
                }
            }
            "playback.pause" => {
                if self.radio_active() && self.now.playing {
                    let _ = self.radio_toggle();
                } else if self.now.playing && !self.now.paused {
                    self.hold_still(true);
                } else if self.server_watch.is_waiting() {
                    self.toggle();
                }
            }
            "playback.toggle" => {
                if !self.radio_toggle() {
                    if !self.now.playing && !self.now.paused && self.queue_length() == 0 {
                        self.notice = chilpa_i18n::t("Nothing is playing");
                    } else {
                        self.toggle();
                    }
                }
            }
            "playback.seek" => {
                if self.no_seek_in_radio() {
                    return;
                }
                let from = if args["relative"] == true { self.place().0 } else { 0.0 };
                self.seek((from + args["value"].as_f64().unwrap_or(0.0)).max(0.0));
            }
            "playback.volume" => {
                let from = if args["relative"] == true { f64::from(self.volume.percent) } else { 0.0 };
                self.set_volume(from + args["value"].as_f64().unwrap_or(0.0));
            }
            "playback.volumeUp" => self.set_volume(f64::from(self.volume.percent) + 5.0),
            "playback.volumeDown" => self.set_volume(f64::from(self.volume.percent) - 5.0),
            "playback.mute" => {
                if self.volume.locked {
                    self.notice = self.locked_volume_sentence();
                } else {
                    self.set_muted(!self.volume.muted);
                }
            }
            "playback.sleep" => self.sleep_action(argument),
            "playback.stopAfter" => self.stop_after_action(argument),
            "playback.loop" => self.loop_action(argument),
            "playback.next" => {
                if !self.radio_step(1) {
                    if self.queue_length() == 0 && self.radio_active_url().is_none() && !self.remote_station_on() {
                        self.notice = chilpa_i18n::t("Nothing is playing");
                    } else {
                        self.go_next();
                    }
                }
            }
            "playback.prev" => {
                if !self.radio_step(-1) {
                    if self.queue_length() == 0 && self.radio_active_url().is_none() && !self.remote_station_on() {
                        self.notice = chilpa_i18n::t("Nothing is playing");
                    } else {
                        self.go_back();
                    }
                }
            }
            "playback.shuffle" => self.set_shuffle(!self.shuffle),
            "playback.repeat" => {
                self.set_repeat(match self.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                });
            }
            "playback.favorite" => {
                self.like_playing_said();
            }
            "playback.seekForward" | "focus.seekForward" => self.nudge(5.0),
            "playback.seekBack" | "focus.seekBack" => self.nudge(-5.0),
            "focus.seekForwardLong" => self.nudge(10.0),
            "focus.seekBackLong" => self.nudge(-10.0),
            "settings.set" => {
                self.set(args["key"].as_str().unwrap_or_default(), argument.unwrap_or_default());
                // A setting may be the switch for ratings: read the marks and the switch again.
                self.marks = None;
            }
            "library.filter" => self.apply_filter(argument.unwrap_or_default()),
            "nav.go" => match argument.unwrap_or_default() {
                "album" => {
                    let id = self.playing_album();
                    self.go(route(Screen::Album, id, ""));
                }
                "artist" => self.go(route(Screen::Artist, 0, &self.now.artist.clone())),
                "settings" => self.open_settings(),
                "language" => self.open_language(),
                // Where the playing song was started from: the desktop keeps that place, this program does not.
                "source" => self.notice = format!("{} is not in the console version", self.action_label("nav.current.source")),
                _ => self.go(Route::of(Screen::Albums)),
            },
            "nav.back" | "nav.forward" => {
                self.leave_page();
                self.queue = None;
                if action == "nav.back" { self.tabs.back() } else { self.tabs.forward() }
                self.load();
                self.announce_tab();
            }
            "nav.search" => match argument {
                Some(text) => {
                    let target = args["target"].as_str().filter(|t| !t.is_empty()).unwrap_or("all");
                    self.go(route(Screen::Search, 0, &format!("{target} {text}")));
                }
                None => self.open_command("search "),
            },
            "nav.settings" => self.open_settings(),
            "nav.newTab" => {
                self.leave_page();
                self.queue = None;
                self.tabs.open(Route::of(Screen::Albums));
                self.load();
                self.announce_tab();
            }
            "nav.closeTab" => {
                if self.tabs.routes().len() <= 1 {
                    self.notice = chilpa_i18n::t("Cannot close the last tab.");
                    return;
                }
                self.leave_page();
                self.queue = None;
                let at = self.tabs.active();
                self.tabs.close(at);
                self.load();
                self.announce_tab();
            }
            "nav.nextTab" | "nav.previousTab" => {
                self.leave_page();
                self.queue = None;
                self.tabs.step(if action == "nav.nextTab" { 1 } else { -1 });
                self.load();
                self.announce_tab();
            }
            "queue.next" | "queue.previous" => {
                self.queue_turn(action == "queue.next");
                self.read_queue();
            }
            "nav.quit" => {
                self.quit = true;
                self.quit_player = true;
            }
            "ui.queue" => {
                let target = args["target"].as_str().unwrap_or_default().to_string();
                match argument {
                    Some("clear") => self.queue_command("clear", &target, ""),
                    Some("save") => {
                        self.open_command("queue save ");
                        return;
                    }
                    Some(save) if save.starts_with("save ") => {
                        let name = save[5..].trim().trim_matches(['"', '\'']).to_string();
                        self.queue_command("saveNamed", &target, &name);
                    }
                    // Under the immersive view the queue is not seen: then the key shows it.
                    None if self.queue.is_some() && !self.immersive => {
                        self.queue = None;
                        return;
                    }
                    _ => {}
                }
                if self.immersive {
                    self.immersive = false;
                    self.pending_tune = None;
                }
                self.read_queue();
            }
            "ui.lyrics" => {
                let lyrics_sheet = self.lyricpage.as_ref().is_some_and(|l| self.sheet.as_ref().is_some_and(|s| l.is_title(&s.title)));
                if lyrics_sheet {
                    self.sheet = None;
                    self.lyricpage = None;
                } else if self.active_full_page().is_some() || self.immersive || self.queue.is_some() {
                    self.open_lyrics();
                } else {
                    self.lyrics = !self.lyrics;
                }
            }
            "ui.focusMode" => {
                self.immersive = !self.immersive;
                if !self.immersive {
                    self.pending_tune = None;
                }
            }
            "ui.showShortcuts" => self.show_keys(),
            "ui.escape" => {
                if self.menu.take().is_none() {
                    if let Some(sheet) = self.sheet.take() {
                        if self.lyricpage.as_ref().is_some_and(|l| l.is_title(&sheet.title)) {
                            self.lyricpage = None;
                        }
                    } else if self.immersive {
                        self.immersive = false;
                        self.pending_tune = None;
                    } else {
                        self.queue = None;
                    }
                }
            }
            other => self.notice = format!("{} is not in the console version", self.action_label(other)),
        }
    }

    fn action_label(&mut self, id: &str) -> String {
        super::help::every_row(&self.api.keys_json()).into_iter().find(|row| row.id == id).map_or_else(|| id.to_string(), |row| row.label)
    }

    /// Whether a live station is the source; the listener is told that there is no seeking in it.
    fn no_seek_in_radio(&mut self) -> bool {
        let live = self.radio_active() || self.now.live;
        if live {
            self.notice = chilpa_i18n::t("Cannot seek in live radio.");
        }
        live
    }

    fn nudge(&mut self, by: f64) {
        if self.no_seek_in_radio() {
            return;
        }
        let (at, end) = self.place();
        if end > 0.0 {
            self.seek((at + by).clamp(0.0, end));
        } else {
            self.notice = chilpa_i18n::t("Nothing is playing");
        }
    }

    fn locked_volume_sentence(&self) -> String {
        if self.casting_active() {
            chilpa_i18n::t("This speaker does not let chiltuipa change its volume.")
        } else {
            self.volume.why.clone()
        }
    }

    fn set_volume(&mut self, percent: f64) {
        if self.volume.locked {
            self.notice = self.locked_volume_sentence();
            return;
        }
        self.set_volume_to(percent.clamp(0.0, 100.0) as u8);
    }

    pub(super) fn choose_language(&mut self, value: &str) -> Option<String> {
        let code = if value.is_empty() {
            ""
        } else {
            match crate::services::parse_language_code(value) {
                Ok(code) => code,
                Err(why) => return Some(why),
            }
        };
        if let Err(why) = crate::services::choose_language(&mut self.api, code) {
            return Some(why);
        }
        self.mix_note_places();
        self.pages.clear();
        self.searched.clear();
        self.load();
        None
    }

    pub fn open_language(&mut self) {
        let entries: Vec<(String, String)> = crate::services::told(chilpa_chiltuipa_settings::read_section(&mut self.api, "appearance"))
            .into_iter()
            .find(|entry| entry.key == "appearance.language")
            .map(|entry| {
                if entry.values.is_empty() {
                    let mut list: Vec<(String, String)> = self.api.languages().iter().map(|&code| (format!("language:{code}"), code.to_string())).collect();
                    list.push((format!("language:{}", crate::lang::CODE), crate::lang::SELF_NAME.into()));
                    list
                } else {
                    entry.values.into_iter().zip(entry.options).map(|(code, label)| (format!("language:{code}"), label)).collect()
                }
            })
            .unwrap_or_default();
        if entries.is_empty() {
            self.notice = crate::lang::t("Languages could not be read");
            return;
        }
        let current = format!("language:{}", crate::services::current_language(&self.api));
        let cursor = entries.iter().position(|(act, _)| *act == current).unwrap_or(0);
        let keys = vec![String::new(); entries.len()];
        self.menu = Some(crate::app::Menu { entries, keys, cursor, key: String::new(), row: None, item: None, at: None });
    }

    pub(super) fn language_command(&mut self, rest: &str) -> Result<(), String> {
        let rest = rest.trim();
        if rest.is_empty() {
            self.open_language();
            return Ok(());
        }
        if let Some(why) = self.choose_language(rest) {
            return Err(why);
        }
        let chosen = crate::services::current_language(&self.api);
        self.notice = crate::lang::translate(&chilpa_i18n::t_args("Language: {}", &[chosen]));
        Ok(())
    }

    /// Why a change of this setting would be lost here, when it would: in a window of a player.
    pub(super) fn not_kept_here(&self, key: &str) -> Option<String> {
        (self.is_remote() && !crate::player::engine::is_player_setting(key) && !crate::overlay::window_keeps(key))
            .then(|| self.api.t("That setting cannot be changed in a window of the player yet: the change would be lost. End the player with :qa, change it and start chiltuipa again"))
    }

    /// The settings that the facade's `adjust` leaves to Chilpa's own window, kept the way that window keeps them
    /// (`settings_page.rs` and `SettingsRow.qml` at the pin). False for any other key.
    fn window_setting(&mut self, key: &str, value: &str) -> bool {
        match key {
            "integrations.listenbrainz.enabled" => self.api.enable_listenbrainz(value == "true"),
            "integrations.lastfm.enabled" => self.api.enable_lastfm(value == "true"),
            "navigation.playerLayout" => { self.api.remember_player_layout(value); }
            "navigation.extraControls" => self.api.remember_preference("playback.extra", value),
            "navigation.autoHide" => self.api.remember_preference("playback.autoHide", value),
            "navigation.newtab" | "navigation.restoreTabs" | "navigation.albumClick" | "navigation.playlistArtwork" | "navigation.folderColors" | "library.metaSrc" => self.api.remember_preference(key, value),
            _ => return false,
        }
        true
    }

    /// `:set`, which the facade checks and leaves to the frontend. Most keys
    /// go to `adjust`; the engine's own have a method each, and which is
    /// which is only written in the desktop's `settings_page.rs`.
    pub(super) fn set(&mut self, key: &str, value: &str) {
        // In a window of a player a setting is the player's (it goes there), the window's own (kept in its profile), or neither: a
        // change of that kind would be written into a profile that is made anew from Chilpa's at the next start, and lost
        // without a word. It is not made; the window says so.
        if let Some(why) = self.not_kept_here(key) {
            self.notice = why;
            return;
        }
        if key == "appearance.language" {
            if let Some(why) = self.choose_language(value) {
                self.notice = why;
            }
        } else if !self.player_setting(key, value) {
            if key.starts_with("appearance.") {
                self.api.remember_preference(key, value);
            } else if !self.api.adjust(key, value) && !self.window_setting(key, value) {
                self.notice = format!("{key} cannot be changed from the console version");
            }
        }
        self.outputs_seen = u64::MAX;
        self.volume_seen = u64::MAX;
    }

    fn apply_filter(&mut self, text: &str) {
        let named = self.api.query_with_names(text);
        match chilpa_api::library_query::read(&named) {
            Err(why) => self.notice = why,
            Ok(query) => {
                self.filter.query = query;
                self.filter_text = text.trim().to_string();
                self.mix_note_places();
                self.pages.clear();
                self.searched.clear();
                self.go(Route::of(Screen::Albums));
                self.load();
            }
        }
    }
}
