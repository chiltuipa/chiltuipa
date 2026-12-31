//! The name of a tab, drawn and said.
//!
//! The active tab was told by colour alone, and changing tab spoke only the page that
//! came after it (#101). The tab row now marks the active tab with brackets, and in
//! the screen reader mode every key that changes the tab also says one sentence.
//!
//! Invariants: no I/O; written only on a key that changed the tab, never on idle; the
//! name is the same one the tab row draws.

use super::App;
use chilpa_api::navigation::{Route, Screen};

impl App {
    /// The name of a tab as the tab row shows it, before it is cut to fit.
    pub fn tab_name(&mut self, route: &Route) -> String {
        // A search is named by what was typed, not by where it looks.
        if route.screen == Screen::Search {
            return format!("/ {}", route.key.split_once(' ').map_or(route.key.as_str(), |(_, text)| text));
        }
        if self.is_mix_route(route) {
            return crate::lang::translate(super::mix::NAME);
        }
        crate::lang::translate(&self.api.tab_label(route).0)
    }

    /// Says which tab is active now, in the screen reader mode: "Tab Artists, 3 of 4".
    pub(super) fn announce_tab(&mut self) {
        if !self.reader.on {
            return;
        }
        let routes = self.tabs.routes().to_vec();
        let at = self.tabs.active();
        let Some(route) = routes.get(at).cloned() else { return };
        let name = self.tab_name(&route);
        self.notice = crate::lang::translate(&chilpa_i18n::t_args("Tab {}, {} of {}", &[&name, &(at + 1).to_string(), &routes.len().to_string()]));
    }
}
