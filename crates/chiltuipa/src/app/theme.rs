//! The `:theme` command (#25): the colors of the window, kept in the program's own settings.

use super::App;
use crate::cells::Depth;
use crate::ui::theme::{self, Palette, Theme, ALL};
use crate::ui::theme_file;

impl App {
    /// The palette of the active theme, resolving drop-in theme files or Chilpa's theme when `Theme::Chilpa` is on.
    pub(crate) fn theme_palette(&self, depth: Option<Depth>) -> Option<Palette> {
        let shown = self.config.theme.shown(depth);
        if shown == Theme::Chilpa {
            if let Some(tf) = &self.theme_file {
                return Some(tf.to_palette(depth));
            }
            let ct = if self.config.chilpa_theme.is_empty() {
                self.api.theme(self.terminal.dark)
            } else {
                chilpa_api::theme::choice::resolve(&self.config.chilpa_theme, self.terminal.dark, None)
            };
            return Some(theme::from_chilpa(&ct, depth));
        }
        theme::palette_for(shown, depth)
    }

    fn active_theme_name(&self) -> &str {
        if self.config.theme == Theme::Chilpa && !self.config.chilpa_theme.is_empty() {
            self.config.chilpa_theme.as_str()
        } else {
            self.config.theme.name()
        }
    }

    /// `theme NAME` sets and saves the colors and says which; `theme reload` re-reads the active theme file
    /// (or Chilpa's `custom_theme.json`); `theme` alone says which are on.
    pub(super) fn set_theme(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name == "reload" {
            if self.config.theme == Theme::Chilpa && !self.config.chilpa_theme.is_empty() {
                if self.config.chilpa_theme == chilpa_api::theme::choice::CUSTOM {
                    chilpa_api::theme::choice::custom::forget();
                } else if theme_file::exists_for_slug(&self.config.chilpa_theme) {
                    let tf = theme_file::load_for_slug(&self.config.chilpa_theme)?;
                    self.theme_file = tf;
                } else if self.theme_file.is_some() {
                    let slug = self.config.chilpa_theme.clone();
                    self.notice = chilpa_i18n::t_args("The file of the theme {} is gone; the colors stay as they are", &[&slug]);
                    return Ok(());
                }
            } else if self.config.theme == Theme::Chilpa {
                chilpa_api::theme::choice::custom::forget();
            }
            self.icons.forget();
            self.radio_art.forget();
            self.notice = format!("{}: {}", self.api.t("Theme"), self.active_theme_name());
            return Ok(());
        }
        if !name.is_empty() {
            // Precedence: built-in chiltuipa names > user/bundled drop-in JSON > Chilpa registry slugs.
            if let Some(theme) = Theme::parse(name) {
                if theme == Theme::Chilpa {
                    chilpa_api::theme::choice::custom::forget();
                }
                self.config.theme = theme;
                self.config.chilpa_theme.clear();
                self.theme_file = None;
            } else if let Some(tf) = theme_file::load_for_slug(name)? {
                self.config.theme = Theme::Chilpa;
                self.config.chilpa_theme = name.to_string();
                self.theme_file = Some(tf);
            } else if theme::is_chilpa_slug(name) {
                if name == chilpa_api::theme::choice::CUSTOM {
                    chilpa_api::theme::choice::custom::forget();
                }
                self.config.theme = Theme::Chilpa;
                self.config.chilpa_theme = name.to_string();
                self.theme_file = None;
            } else {
                let mut names: Vec<String> = ALL.iter().map(|t| t.name().to_string()).collect();
                for s in theme_file::user_slugs() {
                    if !names.contains(&s) { names.push(s); }
                }
                for s in theme_file::bundled_slugs() {
                    if !names.contains(&s) { names.push(s); }
                }
                for s in theme::chilpa_slugs() {
                    if !names.contains(&s) { names.push(s); }
                }
                let clean: String = name.chars().filter(|c| !c.is_control()).collect();
                return Err(self.api.tf("Unknown theme {}; the themes are {}", "Unknown theme {}; the themes are {}", 1, &[&clean, &names.join(", ")]));
            }
            self.icons.forget();
            self.radio_art.forget();
            self.config.save()?;
        }
        self.notice = format!("{}: {}", self.api.t("Theme"), self.active_theme_name());
        Ok(())
    }
}
