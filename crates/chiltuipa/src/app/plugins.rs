//! The plugins page's seam: opens it, hands it the keys, and carries out
//! what it asks through the facade.
//!
//! Invariants: the page is `Some` exactly while it is open and then takes
//! every key but the global ones (`page_passes`); a key it does not use
//! does nothing; every step goes through `plugin_center_command`, so
//! the facade alone decides what is allowed and writes the plugins' files;
//! a plugin is turned on only with the revision of the review the facade
//! made; the page reads the facade's document only while it is open.

use super::App;
use chilpa_plugins::{Model, Request};
use crossterm::event::KeyEvent;
use serde_json::json;

impl App {
    pub fn open_plugins(&mut self) {
        self.close_pages();
        self.plugins_seen = None;
        let document = self.api.plugin_center_json();
        let snapshot = chilpa_plugins::read(&document).unwrap_or_default();
        self.plugins = Some(Model::new(snapshot));
        self.plugins_updates = None;
    }

    pub(super) fn plugins_key(&mut self, event: KeyEvent) {
        let Some(input) = chilpa_tui_plugins::input(event) else { return };
        let Some(mut page) = self.plugins.take() else { return };
        match page.input(input) {
            Request::Nothing => {}
            Request::Close => return,
            Request::Review(id) => self.api.plugin_center_command("review_permissions", &json!({"id": id}).to_string()),
            Request::Enable { id, revision } => self.api.plugin_center_command("enable", &json!({"id": id, "permission_revision": revision}).to_string()),
            Request::Disable(id) => self.api.plugin_center_command("disable", &json!({"id": id}).to_string()),
            Request::Uninstall(id) => self.api.plugin_center_command("uninstall", &json!({"id": id}).to_string()),
        }
        self.plugins = Some(page);
    }

    /// The facade's document again, when it changed; true when the page now shows something else.
    pub fn plugins_refresh(&mut self) -> bool {
        if self.plugins.is_none() {
            return false;
        }
        let mut waited = self.plugins.as_mut().is_some_and(|page| page.tick());
        // The facade reads this on a thread of its own, some time after the plugin centre started.
        if let Some((revision, updates)) = self.api.plugin_notifications(self.plugins_updates.unwrap_or(u64::MAX)) {
            self.plugins_updates = Some(revision);
            let automatic = chilpa_plugins::automatic(&updates);
            if let Some(page) = &mut self.plugins {
                waited |= page.automatic != automatic;
                page.automatic = automatic;
            }
        }
        let Some((revision, document)) = self.api.plugin_center_snapshot(self.plugins_seen) else { return waited };
        self.plugins_seen = Some(revision);
        let Ok(snapshot) = chilpa_plugins::read(&document) else { return waited };
        if let Some(page) = &mut self.plugins {
            page.update(snapshot);
        }
        true
    }
}
