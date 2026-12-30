//! The program's own settings, in `chiltuipa/config` in the config folder.
//! One `key = value` a line. Nothing here is written into Chilpa's settings.

use crate::ui::theme::Theme;
use chilpa_chiltuipa_home::Start;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// The line with the keys at the bottom.
    pub keyline: bool,
    /// The mouse: clicks and the wheel are read. Off, the terminal keeps it for its own text selection.
    pub mouse: bool,
    /// How soon a second click on one row is a double click, in milliseconds.
    pub double_click: u64,
    /// The colors: terminal (the default), dark, light, high-contrast, red, chilpa (or a Chilpa slug), or none.
    pub theme: Theme,
    /// Explicit Chilpa theme slug when `theme == Theme::Chilpa`; empty follows Chilpa's chosen theme and accent.
    pub chilpa_theme: String,
    /// The page that opens first: the home page, or the albums.
    pub start: Start,
    /// The screen reader mode: auto (the desktop says whether one runs), on or off.
    pub screen_reader: crate::reader::Wanted,
    /// Leave runs of silent filler tracks out of playback; off, as the disc is meant.
    pub skip_silent: bool,
    /// How a search row shows where it comes from: a small icon (the default), a word at the right, or nothing.
    pub source: SourceShow,
    /// Signs in tabs, page headings, the `o` menu, the player bar and search results (`icons = on | off`).
    pub icons: bool,
    /// How the home page is drawn: shelves of covers or lines (`ui.home.view`). Ours alone, never Chilpa's.
    pub home_view: crate::views::View,
    /// `enter = play`: Enter plays a playlist or a record from its first song; Right and `l` open. Chilpa's own Enter opens.
    pub enter_plays: bool,
    /// Whether the home page ends with Discover, records like what was played lately (`ui.home.discover`). Ours alone.
    pub home_discover: bool,
    /// Keep the music playing when the window closes (experimental, off unless asked for).
    pub background_player: bool,
    /// Make `:q`, `:wq`, `:x`, `ZZ` end the music and player again (vim-style close leaves music playing when off).
    pub quit_stops_music: bool,
    /// A banned artist is never played, also as a guest and from a queue made before; on. Off, Chilpa alone decides.
    pub ban_strict: bool,
    /// First-start animation when a new version opens: on unless switched off (`intro = off`).
    pub intro: bool,
    /// Version whose first-start animation or notice has already been shown.
    pub intro_seen: String,
}

/// How a search row shows its source (#244): `:source icon | word | off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SourceShow {
    /// Two cells before the title: the service's picture, or one or two letters.
    #[default]
    Icon,
    /// A column of words at the right.
    Word,
    Off,
}

impl SourceShow {
    pub const ALL: [SourceShow; 3] = [SourceShow::Icon, SourceShow::Word, SourceShow::Off];

    pub fn name(self) -> &'static str {
        match self { SourceShow::Icon => "icon", SourceShow::Word => "word", SourceShow::Off => "off" }
    }

    pub fn parse(word: &str) -> Option<SourceShow> {
        Self::ALL.into_iter().find(|s| s.name() == word.trim())
    }
}

/// What a double click may be set to, in milliseconds.
pub const DOUBLE_CLICK: std::ops::RangeInclusive<u64> = 100..=1500;

impl Default for Config {
    fn default() -> Config {
        Config { keyline: true, mouse: true, double_click: chilpa_chiltuipa_mouse::DOUBLE_MS, theme: Theme::default(), chilpa_theme: String::new(), start: Start::Home, screen_reader: Default::default(), skip_silent: false, source: SourceShow::Icon, icons: true, home_view: crate::views::View::default(), enter_plays: false, home_discover: true, background_player: false, quit_stops_music: false, ban_strict: true, intro: true, intro_seen: String::new() }
    }
}

fn is_off(value: &str) -> bool {
    matches!(value.trim(), "off" | "false" | "no" | "0")
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let base = crate::overlay::real_config_base().map(|p| p.to_path_buf()).or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()))
            .or_else(crate::platform::config_base)?;
        Some(base.join("chiltuipa/config"))
    }

    pub fn load() -> Config {
        Self::path().and_then(|path| std::fs::read_to_string(path).ok()).map(|text| Self::parse(&text)).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Config {
        let mut config = Config::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            match key.trim() {
                "keyline" => config.keyline = !is_off(value),
                "mouse" => config.mouse = !is_off(value),
                "skip_silent" => config.skip_silent = matches!(value.trim().to_ascii_lowercase().as_str(), "on" | "true" | "yes" | "1"),
                "background_player" => config.background_player = matches!(value.trim().to_ascii_lowercase().as_str(), "on" | "true" | "yes" | "1"),
                "quit_stops_music" => config.quit_stops_music = matches!(value.trim().to_ascii_lowercase().as_str(), "on" | "true" | "yes" | "1"),
                // Anything but a clear off keeps the strict meaning.
                "ban_strict" => config.ban_strict = !is_off(&value.to_ascii_lowercase()),
                "theme" => {
                    if let Some((theme, slug)) = crate::ui::theme::parse_setting(value) {
                        config.theme = theme;
                        config.chilpa_theme = slug;
                    } else {
                        config.theme = Theme::default();
                        config.chilpa_theme.clear();
                    }
                }
                "enter" => config.enter_plays = value.trim() == "play",
                "ui.home.view" => config.home_view = crate::views::View::parse(value).unwrap_or_default(),
                "ui.home.discover" => config.home_discover = !is_off(value),
                "start" => config.start = Start::parse(value).unwrap_or_default(),
                "source" => config.source = SourceShow::parse(value).unwrap_or_default(),
                "icons" => config.icons = !is_off(&value.to_ascii_lowercase()),
                "screen_reader" => config.screen_reader = crate::reader::Wanted::named(value).unwrap_or_default(),
                // A number out of range or not a number leaves the default.
                "double_click" => config.double_click = value.trim().parse().ok().filter(|ms| DOUBLE_CLICK.contains(ms)).unwrap_or(config.double_click),
                "intro" => config.intro = !is_off(&value.to_ascii_lowercase()),
                "intro_seen" => config.intro_seen = value.trim().to_string(),
                _ => {}
            }
        }
        config
    }

    pub fn write(&self) -> String {
        let on = |on: bool| if on { "on" } else { "off" };
        let seen = self.intro_seen.replace(['\r', '\n'], "");
        let theme_name = if self.theme == Theme::Chilpa && !self.chilpa_theme.is_empty() {
            self.chilpa_theme.as_str()
        } else {
            self.theme.name()
        };
        format!("keyline = {}\nmouse = {}\ndouble_click = {}\ntheme = {}\nstart = {}\nscreen_reader = {}\nskip_silent = {}\nsource = {}\nicons = {}\nui.home.view = {}\nui.home.discover = {}\nbackground_player = {}\nquit_stops_music = {}\nban_strict = {}\nenter = {}\nintro = {}\nintro_seen = {}\n", on(self.keyline), on(self.mouse), self.double_click, theme_name, self.start.name(), self.screen_reader.name(), on(self.skip_silent), self.source.name(), on(self.icons), self.home_view.name(), on(self.home_discover), on(self.background_player), on(self.quit_stops_music), on(self.ban_strict), if self.enter_plays { "play" } else { "open" }, on(self.intro), seen.trim())
    }

    /// Written to a file beside the config and renamed over it, so a failed write never leaves half a file.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or_else(|| chilpa_i18n::t("The settings could not be saved: no config folder"))?;
        self.save_to(&path)
    }

    fn save_to(&self, path: &std::path::Path) -> Result<(), String> {
        let failed = |why: &dyn std::fmt::Display| {
            chilpa_i18n::t_args(
                "The settings could not be saved ({}): {}",
                &[&path.display().to_string(), &why.to_string()],
            )
        };
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|why| failed(&why))?;
        }
        let part = path.with_extension("part");
        std::fs::write(&part, self.write()).and_then(|()| std::fs::rename(&part, path)).map_err(|why| {
            let _ = std::fs::remove_file(&part);
            failed(&why)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_theme_name_is_the_terminals_own() {
        assert_eq!(Config::parse("theme = dark\n").theme, Theme::Dark);
        assert_eq!(Config::parse("theme = pink\n").theme, Theme::Terminal);
        assert_eq!(Config::parse("").theme, Theme::Terminal);
    }

    #[test]
    fn chilpa_theme_and_slugs_round_trip() {
        let chilpa = Config::parse("theme = chilpa\n");
        assert_eq!(chilpa.theme, Theme::Chilpa);
        assert_eq!(chilpa.chilpa_theme, "");
        assert_eq!(Config::parse(&chilpa.write()), chilpa);

        let nord = Config::parse("theme = nord\n");
        assert_eq!(nord.theme, Theme::Chilpa);
        assert_eq!(nord.chilpa_theme, "nord");
        assert_eq!(Config::parse(&nord.write()), nord);

        let bad = Config::parse("theme = pink\n");
        assert_eq!(bad.theme, Theme::Terminal);
        assert_eq!(bad.chilpa_theme, "");
    }

    #[test]
    fn a_ban_is_strict_unless_it_was_switched_off() {
        for text in ["", "ban_strict = on", "ban_strict =", "ban_strict = maybe"] {
            assert!(Config::parse(text).ban_strict, "{text:?}");
        }
        assert!(!Config::parse("ban_strict = OFF").ban_strict);
        let off = Config { ban_strict: false, ..Config::default() };
        assert_eq!(Config::parse(&off.write()), off);
    }

    #[test]
    fn the_line_is_on_unless_it_was_switched_off() {
        assert!(Config::parse("").keyline);
        assert!(Config::parse("keyline = on\n").keyline);
        assert!(!Config::parse("keyline = off\n").keyline);
        assert!(!Config::parse("# a comment\nkeyline=no").keyline);
        let off = Config { keyline: false, theme: Theme::HighContrast, start: Start::Albums, skip_silent: true, ..Config::default() };
        assert_eq!(Config::parse(&off.write()), off);
    }

    #[test]
    fn silent_tracks_are_played_unless_asked_to_skip() {
        assert!(!Config::parse("").skip_silent);
        assert!(Config::parse("skip_silent = on").skip_silent);
        assert!(!Config::parse("skip_silent = off\nkeyline = on").skip_silent);
        for on in ["on", "ON", "true", "Yes", "1"] {
            assert!(Config::parse(&format!("skip_silent = {on}")).skip_silent, "{on}");
        }
        // Anything else fails closed: a half-written or mistyped line does not skip.
        for off in ["", "Off", "OFF", "of", "onn", "garbage", "0", "false"] {
            assert!(!Config::parse(&format!("skip_silent = {off}")).skip_silent, "{off:?}");
        }
        assert!(!Config::parse("skip_silent =").skip_silent);
    }

    #[test]
    fn the_first_page_is_home_unless_albums_was_chosen() {
        assert_eq!(Config::parse("").start, Start::Home);
        assert_eq!(Config::parse("start = albums\n").start, Start::Albums);
        for other in ["start = left", "start = nonsense", "start =", "start = Home"] {
            assert_eq!(Config::parse(other).start, Start::Home, "{other}");
        }
    }

    #[test]
    fn the_home_view_is_shelves_unless_another_was_chosen_and_is_kept() {
        use crate::views::View;
        assert_eq!(Config::parse("").home_view, View::Shelves);
        assert_eq!(Config::parse("ui.home.view = lines\n").home_view, View::Lines);
        assert_eq!(Config::parse("ui.home.view = nonsense\n").home_view, View::Shelves);
        let lines = Config { home_view: View::Lines, ..Config::default() };
        assert_eq!(Config::parse(&lines.write()), lines);
    }

    #[test]
    fn discover_is_on_unless_it_was_switched_off_and_is_kept() {
        assert!(Config::parse("").home_discover);
        assert!(!Config::parse("ui.home.discover = off\n").home_discover);
        assert!(Config::parse("ui.home.discover = nonsense\n").home_discover);
        let off = Config { home_discover: false, ..Config::default() };
        assert_eq!(Config::parse(&off.write()), off);
    }

    #[test]
    fn the_mouse_is_on_unless_it_was_switched_off() {
        assert!(Config::parse("").mouse);
        assert!(!Config::parse("mouse = off\n").mouse);
        assert!(Config::parse("mouse = on\n").mouse);
        let off = Config { mouse: false, double_click: 250, ..Config::default() };
        assert_eq!(Config::parse(&off.write()), off);
    }

    #[test]
    fn a_double_click_time_out_of_range_or_no_number_is_the_default() {
        let default = Config::default().double_click;
        assert_eq!(Config::parse("double_click = 250").double_click, 250);
        for bad in ["0", "99", "1501", "-5", "fast", "", "99999999999999999999999"] {
            assert_eq!(Config::parse(&format!("double_click = {bad}")).double_click, default, "{bad:?}");
        }
    }

    #[test]
    fn the_player_in_the_background_is_off_unless_asked_for() {
        let kept = Config { keyline: false, background_player: true, ..Config::default() };
        assert_eq!(Config::parse(&kept.write()), kept);
        assert!(!Config::parse("").background_player, "off unless asked for");
        assert!(Config::parse("background_player = on").background_player);
        assert!(!Config::parse("background_player = maybe").background_player);
    }

    #[test]
    fn quit_stops_music_is_off_unless_asked_for() {
        let kept = Config { quit_stops_music: true, ..Config::default() };
        assert_eq!(Config::parse(&kept.write()), kept);
        assert!(!Config::parse("").quit_stops_music);
        assert!(Config::parse("quit_stops_music = on").quit_stops_music);
        assert!(!Config::parse("quit_stops_music = off").quit_stops_music);
    }

    #[test]
    fn icons_are_on_unless_switched_off_and_kept() {
        assert!(Config::parse("").icons);
        assert!(Config::parse("icons = on\n").icons);
        assert!(!Config::parse("icons = off\n").icons);
        assert!(!Config::parse("icons = OFF\n").icons);
        assert!(Config::parse("icons = maybe\n").icons);
        let off = Config { icons: false, ..Config::default() };
        assert_eq!(Config::parse(&off.write()), off);
    }

    #[test]
    fn the_start_intro_is_on_unless_switched_off_and_keeps_the_seen_version() {
        assert!(Config::parse("").intro);
        assert!(!Config::parse("intro = off\n").intro);
        assert!(!Config::parse("intro = OFF\n").intro);
        assert_eq!(Config::parse("intro_seen = 0.5.0\n").intro_seen, "0.5.0");
        let off = Config { intro: false, intro_seen: "0.5.0".into(), ..Config::default() };
        assert_eq!(Config::parse(&off.write()), off);
    }

    #[test]
    fn a_failed_save_names_the_file_and_the_problem() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-config-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // A file where the parent folder should be.
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"not a folder").unwrap();
        let bad_parent = blocker.join("config");
        let err = Config::default().save_to(&bad_parent).unwrap_err();
        assert!(err.contains(&bad_parent.display().to_string()), "{err}");
        assert!(err.contains(':'), "expected OS error reason: {err}");

        // A folder where the config file should be: rename fails and the .part file is cleaned up.
        let target_dir = dir.join("as-dir");
        std::fs::create_dir_all(&target_dir).unwrap();
        let err = Config::default().save_to(&target_dir).unwrap_err();
        assert!(err.contains(&target_dir.display().to_string()), "{err}");
        assert!(!target_dir.with_extension("part").exists(), "temp file must be removed on failure");

        // Normal save succeeds and round-trips.
        let ok_path = dir.join("ok").join("config");
        let cfg = Config { mouse: false, ..Config::default() };
        cfg.save_to(&ok_path).unwrap();
        assert_eq!(Config::parse(&std::fs::read_to_string(&ok_path).unwrap()), cfg);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
