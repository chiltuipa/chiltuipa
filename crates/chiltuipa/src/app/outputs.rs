//! The outputs page's seam: opens it, hands it the keys, and carries out
//! what it asks through the facade.
//!
//! Invariants: the page is `Some` exactly while it is open and then takes
//! every key but the global ones (`page_passes`); a key it does not use
//! does nothing; a choice goes through `use_output_as_chosen`, so the
//! facade alone writes Chilpa's settings and moves what is playing; the
//! facade watches the outputs only while the page is open (`close_outputs`
//! is the one place that ends it); a failure to list outputs is kept in
//! `outputs_trouble` and drawn in the bar.

use super::App;
use chilpa_chiltuipa_outputs::{Model, Request};
use crossterm::event::KeyEvent;

impl App {
    pub fn open_outputs(&mut self) {
        self.close_pages();
        self.outputs_asked = None;
        self.api.watch_outputs(true);
        self.outputs_watched = true;
        let (chosen, _) = self.api.chosen_output();
        self.outputs = Some(Model::new(chilpa_chiltuipa_outputs::read(&self.api), chosen, self.api.output_route()));
    }

    /// Closes the page and lets the facade stop watching the devices.
    pub(super) fn close_outputs(&mut self) {
        self.outputs = None;
        self.outputs_asked = None;
        self.api.watch_outputs(false);
        self.outputs_watched = false;
    }

    pub(super) fn outputs_key(&mut self, event: KeyEvent) {
        let Some(input) = chilpa_chiltuipa_tui_outputs::input(event) else { return };
        let Some(mut page) = self.outputs.take() else { return };
        match page.input(input) {
            Request::Nothing => {}
            Request::Close => return self.close_outputs(),
            Request::Use(id) => {
                let name = page.current().map(|i| i.label.clone()).unwrap_or_default();
                self.choose_output(&id);
                self.outputs_seen = u64::MAX;
                page.notice = chilpa_i18n::t_args("Asked Chilpa to use \"{}\".", &[&name]);
                // An error already showing belongs to something before this choice.
                self.outputs_asked = Some((id, name, self.now.error.clone()));
            }
        }
        self.outputs = Some(page);
    }

    /// The lists, the choice and the route again, from the facade; what the engine said about the last choice goes under the list.
    pub fn outputs_refresh(&mut self) {
        let (chosen, _) = self.api.chosen_output();
        let (groups, route, error) = (chilpa_chiltuipa_outputs::read(&self.api), self.api.output_route(), self.now.error.clone());
        let Some(page) = &mut self.outputs else { return };
        page.update(groups, chosen.clone(), route);
        let Some((id, name, stale)) = self.outputs_asked.clone() else { return };
        if !error.is_empty() && error != stale {
            page.notice = error;
            self.outputs_asked = None;
        } else if chosen == id {
            page.notice = chilpa_i18n::t_args("Now using \"{}\".", &[&name]);
            self.outputs_asked = None;
        }
    }
}
