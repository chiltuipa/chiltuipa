//! The settings page's seam: opens it, hands it the keys, and carries out
//! what it asks through the facade.
//!
//! Invariants: the page is `Some` exactly while it is open and then takes
//! every key but the global ones (`page_passes`); a change goes through `App::set`, the same path as `:set`, so
//! the facade alone writes Chilpa's settings; the search is the facade's
//! (`settings_find`), so its ranking and languages are Chilpa's; `settings_behind` is `Some` only while a page
//! opened from a row lies in front, and any other way to a page or a tab lets go of it; a typed token goes from
//! the page into the facade's call and nowhere else.

use super::App;
use chilpa_chiltuipa_settings::{Error, Kind, Model, Page, Request};
use crossterm::event::KeyEvent;
use std::time::{Duration, Instant};

/// How many matches the search keeps.
const FOUND: usize = 200;
/// How often a section is read again while something it started is under way, and for how long at most: an account
/// waits for a yes in the browser, an analysis runs on; anything else is done in a moment.
const WATCH_EVERY: Duration = Duration::from_secs(1);
const WATCH_LONG: Duration = Duration::from_secs(300);
const WATCH_SHORT: Duration = Duration::from_secs(10);

/// A section whose rows change by themselves for a while: an account being connected, an analysis.
pub(super) struct Watch {
    section: String,
    until: Instant,
    looked: Instant,
}

impl App {
    pub fn open_settings(&mut self) {
        self.close_pages();
        self.settings = Some(Model::new(crate::services::told(chilpa_chiltuipa_settings::read(&mut self.api))));
    }

    pub(super) fn settings_key(&mut self, event: KeyEvent) {
        let Some(input) = chilpa_chiltuipa_tui_settings::input(event) else { return };
        let Some(mut page) = self.settings.take() else { return };
        let section = page.current().map(|e| e.section.clone()).unwrap_or_default();
        match page.input(input) {
            Request::Nothing => {}
            Request::Close => return,
            Request::Open(to) => return self.settings_open(&to, page),
            // What changed in this program: nothing on the page follows from reading it.
            Request::Browse { address } if address == crate::intro::CHANGES_URL => {
                page.notice = match self.open_browser_url(&address) {
                    Ok(()) => crate::lang::t("Opened in the browser."),
                    Err(why) => {
                        page.show_address();
                        why
                    }
                };
            }
            Request::Reveal { address } => {
                page.notice = match self.open_folder_url(&address) {
                    Ok(()) => crate::lang::t("Opened in the file manager."),
                    Err(why) => {
                        page.show_address();
                        why
                    }
                };
            }
            Request::Inventory => page.notice = self.inventory_words(),
            Request::Browse { address } => {
                page.notice = match self.open_browser_url(&address) {
                    Ok(()) => crate::lang::t("Opened in the browser. This page follows by itself."),
                    // The address is what the listener needs then, on another computer maybe: the page shows it whole.
                    // One that was refused as no web address is not for copying either.
                    Err(why) => {
                        if chilpa_chiltuipa_plugins::read::valid_web_url(&address) {
                            page.show_address();
                        }
                        why
                    }
                };
                self.settings_watch(section, true);
            }
            Request::Typed { key } => self.settings_typed(&mut page, &key),
            Request::Search(text) => {
                page.found(&self.settings_found(&text));
            }
            Request::Set { key, value } => {
                let title = page.current().map(|e| (e.title.clone(), e.section.clone())).unwrap_or_default();
                if let Some(why) = self.not_kept_here(&key) {
                    page.notice = why;
                    self.settings = Some(page);
                    return;
                }
                self.notice.clear();
                self.set(&key, &value);
                // A setting may be the switch for ratings: read the marks and the switch again.
                self.marks = None;
                let refused = std::mem::take(&mut self.notice);
                if key == "appearance.language" && !refused.is_empty() {
                    page.notice = crate::lang::translate(&refused);
                } else if key == "appearance.language" {
                    let entries = crate::services::told(chilpa_chiltuipa_settings::read(&mut self.api));
                    let now = entries.iter().find(|e| e.key == key).map(|e| (e.title.clone(), e.value.clone(), e.shown()));
                    page = Model::new(entries);
                    page.select_key(&key);
                    let heading = now.as_ref().map_or(title.0.as_str(), |(t, _, _)| t.as_str());
                    page.notice = chilpa_chiltuipa_settings::saved_notice(heading, &value, false, now.as_ref().map(|(_, r, s)| (r.as_str(), s.as_str())));
                } else {
                    let fresh = crate::services::told(chilpa_chiltuipa_settings::read_section(&mut self.api, &title.1));
                    // Say "Changed" only when the setting reads back as asked.
                    let now = fresh.iter().find(|e| e.key == key).map(|e| (e.value.clone(), e.shown()));
                    page.notice = chilpa_chiltuipa_settings::saved_notice(&title.0, &value, !refused.is_empty(), now.as_ref().map(|(r, s)| (r.as_str(), s.as_str())));
                    page.replace(&title.1, fresh);
                }
            }
            Request::Maintain { key } => {
                let title = page.current().map(|e| (e.title.clone(), e.section.clone())).unwrap_or_default();
                if key == "integrations.lastfm.account" && self.api.lastfm().user.is_empty() {
                    page.notice = crate::services::lastfm_words();
                    self.settings = Some(page);
                    return;
                }
                if let Some(why) = self.not_kept_here(&key).filter(|_| key.starts_with("integrations.")) {
                    page.notice = why;
                    self.settings = Some(page);
                    return;
                }
                page.notice = match self.settings_run(&key) {
                    Some(said) if said.trim().is_empty() => crate::lang::t_args("Started \"{}\".", &[&title.0]),
                    Some(said) => said,
                    None => Error::NotHere(title.0).to_string(),
                };
                page.replace(&title.1, crate::services::told(chilpa_chiltuipa_settings::read_section(&mut self.api, &title.1)));
                let long = title.1 == "integrations" || key.starts_with("library.pictures.") || matches!(key.as_str(), "library.analysis" | "metadata.beets.install");
                self.settings_watch(title.1, long);
            }
        }
        self.settings = Some(page);
    }

    /// Opens the page a setting is changed on, with the cursor on the same thing; `from` waits behind it.
    fn settings_open(&mut self, to: &Page, from: Model) {
        match to {
            Page::Server(id) => {
                self.open_servers();
                if let Some(page) = &mut self.servers_page {
                    page.select(*id);
                }
            }
            Page::NewServer => {
                self.open_servers();
                if let Some(page) = &mut self.servers_page {
                    page.input(chilpa_chiltuipa_serverlist::Input::Char('a'));
                }
            }
            Page::Plugin(id) => {
                self.open_plugins();
                if let (Some(page), Some(id)) = (&mut self.plugins, id) {
                    page.select(id);
                }
            }
            // It opens on the output in use, which is the one the row names.
            Page::Outputs => self.open_outputs(),
            Page::Folders(path) => {
                self.open_folders();
                if let (Some(page), Some(path)) = (&mut self.folders, path) {
                    page.select(path);
                }
            }
            Page::Blacklist => self.open_blacklist(),
        }
        self.settings_behind = Some(from);
    }

    /// The page in front was closed: the settings again, with the search and the row as they were and what
    /// was changed on that page read again.
    pub(super) fn settings_return(&mut self) {
        let Some(mut page) = self.settings_behind.take() else { return };
        if let Some(section) = page.current().map(|e| e.section.clone()) {
            page.replace(&section, crate::services::told(chilpa_chiltuipa_settings::read_section(&mut self.api, &section)));
            // A change made there may still be on its way (a player that turns a server on).
            self.settings_watch(section, false);
        }
        page.notice.clear();
        self.settings = Some(page);
    }

    /// A line that was typed: a text is kept like any other value, a token goes to the service it is for.
    fn settings_typed(&mut self, page: &mut Model, key: &str) {
        let Some((title, section, kind)) = page.current().map(|e| (e.title.clone(), e.section.clone(), e.kind)) else { return };
        self.notice.clear();
        let asked = page.take_typed(|text| {
            let text = text.trim();
            if key == "integrations.listenbrainz.account" {
                match self.not_kept_here(key) {
                    Some(why) => self.notice = why,
                    None => self.api.connect_listenbrainz(text),
                }
            } else {
                self.set(key, text);
            }
            if kind == Kind::Secret { String::new() } else { text.to_string() }
        });
        let refused = std::mem::take(&mut self.notice);
        page.replace(&section, crate::services::told(chilpa_chiltuipa_settings::read_section(&mut self.api, &section)));
        let now = page.current().filter(|e| e.key == key).map(|e| (e.value.clone(), e.shown()));
        page.notice = if !refused.is_empty() {
            refused
        } else if kind == Kind::Secret {
            // The service answers later, in the row itself.
            crate::lang::t_args("Sent for \"{}\". The row says what came of it.", &[&title])
        } else {
            chilpa_chiltuipa_settings::saved_notice(&title, &asked, false, now.as_ref().map(|(r, s)| (r.as_str(), s.as_str())))
        };
        self.settings_watch(section, kind == Kind::Secret);
    }

    /// How many tracks of the library are analyzed, as the facade counts them.
    fn inventory_words(&mut self) -> String {
        let counts = self.api.analysis_inventory("all", "", 0);
        let Some(total) = counts["total"].as_u64() else { return crate::lang::t("Could not read the analysis inventory.") };
        let part = |name: String, key: &str| format!("{name}: {}", counts[key].as_u64().unwrap_or(0));
        [format!("{}: {total}", crate::lang::t("Local tracks")), part(crate::lang::t("Standard processed"), "standard"), part(crate::lang::t("Mood stored"), "mood")].join(" · ")
    }

    /// Brings an album back that was taken out of the library, and what to say about it.
    fn bring_back(&mut self, album: i64) -> String {
        if !self.api.restore_removed_album(album) {
            let why = self.api.now_playing().error.clone();
            return if why.is_empty() { crate::lang::t("The library could not be changed") } else { why };
        }
        self.reload();
        crate::lang::t("The album is back in the library.")
    }

    /// Runs a button. The facade knows most of them; these are the ones Chilpa's own window does itself.
    fn settings_run(&mut self, key: &str) -> Option<String> {
        if let Some(album) = chilpa_chiltuipa_settings::removed_album(key) {
            return Some(self.bring_back(album));
        }
        match key {
            "library.rescan" => return Some(self.rescan_library()),
            "library.analysis" => {
                if self.api.analysis_status().going() {
                    self.api.cancel_analysis();
                    return Some(crate::lang::t("Cancelled"));
                }
                self.api.start_analysis();
            }
            // Both are buttons only while there is an account to leave.
            "integrations.listenbrainz.account" => self.api.disconnect_listenbrainz(),
            "integrations.lastfm.account" => self.api.disconnect_lastfm(),
            _ => return self.api.maintain(key),
        }
        Some(String::new())
    }

    fn settings_found(&self, text: &str) -> Vec<String> {
        self.api.settings_find(text, FOUND).into_iter().map(|found| found.key.to_string()).collect()
    }

    /// Looks for `text`, which was pasted into the search.
    pub(super) fn settings_search(&mut self, text: &str) {
        let keys = self.settings_found(text);
        if let Some(page) = &mut self.settings {
            page.found(&keys);
        }
    }

    fn settings_watch(&mut self, section: String, long: bool) {
        let now = Instant::now();
        self.settings_watched = Some(Watch { section, until: now + if long { WATCH_LONG } else { WATCH_SHORT }, looked: now });
    }

    /// Reads the watched section again while the page is open and nothing is typed or asked. True when a row changed.
    pub(super) fn settings_tick(&mut self) -> bool {
        let Some(watch) = &mut self.settings_watched else { return false };
        if self.settings.is_none() && self.settings_behind.is_none() || Instant::now() > watch.until {
            self.settings_watched = None;
            return false;
        }
        let Some(page) = self.settings.as_mut().filter(|page| page.mode() == chilpa_chiltuipa_settings::Mode::List) else { return false };
        if watch.looked.elapsed() < WATCH_EVERY {
            return false;
        }
        watch.looked = Instant::now();
        page.replace(&watch.section, crate::services::told(chilpa_chiltuipa_settings::read_section(&mut self.api, &watch.section)))
    }
}
