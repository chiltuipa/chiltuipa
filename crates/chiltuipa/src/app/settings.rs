//! The settings page's seam: opens it, hands it the keys, and carries out
//! what it asks through the facade.
//!
//! Invariants: the page is `Some` exactly while it is open and then takes
//! every key but the global ones (`page_passes`); a change goes through `App::set`, the same path as `:set`, so
//! the facade alone writes Chilpa's settings; the search is the facade's
//! (`settings_find`), so its ranking and languages are Chilpa's.

use super::App;
use chilpa_chiltuipa_settings::{Error, Model, Request};
use crossterm::event::KeyEvent;

/// How many matches the search keeps.
const FOUND: usize = 200;

impl App {
    pub fn open_settings(&mut self) {
        self.close_pages();
        self.settings = Some(Model::new(crate::services::told(chilpa_chiltuipa_settings::read(&mut self.api))));
    }

    pub(super) fn settings_key(&mut self, event: KeyEvent) {
        let Some(input) = chilpa_chiltuipa_tui_settings::input(event) else { return };
        let Some(mut page) = self.settings.take() else { return };
        match page.input(input) {
            Request::Nothing => {}
            Request::Close => return,
            Request::Search(text) => {
                let keys: Vec<String> = self.api.settings_find(&text, FOUND).into_iter().map(|found| found.key.to_string()).collect();
                page.found(&keys);
            }
            Request::Set { key, value } => {
                let title = page.current().map(|e| (e.title.clone(), e.section.clone())).unwrap_or_default();
                self.notice.clear();
                self.set(&key, &value);
                // A setting may be the switch for ratings: read the marks and the switch again.
                self.marks = None;
                let refused = std::mem::take(&mut self.notice);
                if key == "appearance.language" && refused.is_empty() {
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
                if key == "blacklist.manage" {
                    self.open_blacklist();
                    return;
                }
                let title = page.current().map(|e| (e.title.clone(), e.section.clone())).unwrap_or_default();
                if key == "integrations.lastfm.account" && self.api.lastfm().user.is_empty() {
                    page.notice = crate::services::lastfm_words();
                    self.settings = Some(page);
                    return;
                }
                page.notice = match self.api.maintain(&key) {
                    Some(said) if said.trim().is_empty() => chilpa_i18n::t_args("Started \"{}\".", &[&title.0]),
                    Some(said) => said,
                    None => Error::NotHere(title.0).to_string(),
                };
                page.replace(&title.1, crate::services::told(chilpa_chiltuipa_settings::read_section(&mut self.api, &title.1)));
            }
        }
        self.settings = Some(page);
    }
}
