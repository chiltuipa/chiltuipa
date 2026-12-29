//! The `:theme` command (#25): the colors of the window, kept in the program's own settings.

use super::App;
use crate::ui::theme::{Theme, ALL};

impl App {
    /// `theme NAME` sets and saves the colors and says which; `theme` alone says which are on.
    pub(super) fn set_theme(&mut self, name: &str) -> Result<(), String> {
        if !name.is_empty() {
            let Some(theme) = Theme::parse(name) else {
                let names: Vec<&str> = ALL.iter().map(|t| t.name()).collect();
                let name: String = name.chars().filter(|c| !c.is_control()).collect();
                return Err(self.api.tf("Unknown theme {}; the themes are {}", "Unknown theme {}; the themes are {}", 1, &[&name, &names.join(", ")]));
            };
            self.config.theme = theme;
            self.icons.forget();
            self.radio_art.forget();
            self.config.save()?;
        }
        self.notice = format!("{}: {}", self.api.t("Theme"), self.config.theme.name());
        Ok(())
    }
}
