//! The `:theme` command (#25): the colors of the window, kept in the program's own settings.

use super::App;
use crate::cells::Depth;
use crate::ui::theme::{self, Palette, Theme, ALL};

impl App {
    /// The palette of the active theme, resolving Chilpa's chosen theme (or explicit slug) when `Theme::Chilpa` is on.
    pub(crate) fn theme_palette(&self, depth: Option<Depth>) -> Option<Palette> {
        let shown = self.config.theme.shown(depth);
        if shown == Theme::Chilpa {
            let ct = if self.config.chilpa_theme.is_empty() {
                self.api.theme(self.terminal.dark)
            } else {
                chilpa_api::theme::choice::resolve(&self.config.chilpa_theme, self.terminal.dark, None)
            };
            return Some(theme::from_chilpa(&ct, depth));
        }
        theme::palette_for(shown, depth)
    }

    /// `theme NAME` sets and saves the colors and says which; `theme` alone says which are on.
    pub(super) fn set_theme(&mut self, name: &str) -> Result<(), String> {
        if !name.is_empty() {
            let Some((theme, slug)) = theme::parse_setting(name) else {
                let mut names: Vec<String> = ALL.iter().map(|t| t.name().to_string()).collect();
                names.extend(theme::chilpa_slugs());
                let name: String = name.chars().filter(|c| !c.is_control()).collect();
                return Err(self.api.tf("Unknown theme {}; the themes are {}", "Unknown theme {}; the themes are {}", 1, &[&name, &names.join(", ")]));
            };
            self.config.theme = theme;
            self.config.chilpa_theme = slug;
            self.icons.forget();
            self.radio_art.forget();
            self.config.save()?;
        }
        let shown = if self.config.theme == Theme::Chilpa && !self.config.chilpa_theme.is_empty() {
            self.config.chilpa_theme.as_str()
        } else {
            self.config.theme.name()
        };
        self.notice = format!("{}: {}", self.api.t("Theme"), shown);
        Ok(())
    }
}
