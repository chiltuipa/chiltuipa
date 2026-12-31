//! First-start release animation wired into `App` (#306).

use super::App;
use crate::art::Kind;
use crate::cells::{Depth, Shapes};
use crate::intro::{
    animation_names, current_release, find_animation, line_for, reduced_motion, slow_line, Playing,
};
use crate::views::View;
use chilpa_api::navigation::{Route, Screen};
use chilpa_chiltuipa_home::Start;
use ratatui::layout::Rect;
use std::time::Duration;

/// One visible cover tile recorded by `ui::shelves::draw` for the active frame.
#[derive(Clone, Debug)]
pub(crate) struct IntroSlot {
    pub path: String,
    pub area: Rect,
    pub lines: u16,
}

impl App {
    fn intro_disabled(&mut self) -> bool {
        !self.config.intro
            || self.reader.on
            || self.reader.woke()
            || matches!(self.gallery.kind(), Kind::Off)
            || self.terminal.colors.is_none()
            || self.config.theme.shown(self.terminal.colors) == crate::ui::theme::Theme::None
            || std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
            || reduced_motion()
            || slow_line()
    }

    fn mark_intro_seen(&mut self, version: &str) {
        if self.config.intro_seen != version {
            self.config.intro_seen = version.to_string();
            // Do not overwrite an existing settings file that could not be read (e.g. non-UTF-8 bytes):
            // `Config::load` fell back to defaults, so saving here would make those defaults permanent.
            let unreadable = crate::config::Config::path().is_some_and(|path| {
                matches!(std::fs::read_to_string(&path), Err(err) if err.kind() != std::io::ErrorKind::NotFound)
            });
            if !unreadable {
                let _ = self.config.save();
            }
        }
    }

    fn enable_intro_preview(&mut self) {
        if matches!(self.gallery.kind(), Kind::Pictures(_)) {
            let depth = self.terminal.colors.unwrap_or(Depth::True);
            self.gallery.set_preview(Some((Shapes::Quadrants, depth)));
        }
    }

    /// Arms the first-start animation / release notice at startup (called from `main`).
    pub fn arm_intro(&mut self, started_with_media: bool) {
        let cur = current_release(env!("CHILTUIPA_VERSION"));
        if !self.config.intro || self.config.intro_seen == cur.version {
            return;
        }
        // Empty library / first-start page has priority: never animate over it.
        if self.library_empty() || self.home_begin() {
            // A new profile has no version before this one, so nothing is new to it, also not at the second start (#210).
            // After an update the version stays unseen until there is music.
            if self.config.intro_seen.is_empty() {
                self.mark_intro_seen(&cur.version);
            }
            return;
        }
        // Started directly into playing or opening something: skip for now, keep unseen for a normal start.
        if started_with_media {
            return;
        }

        let line = line_for(&cur.version, cur.release);
        let skip_motion = self.config.start != Start::Home
            || self.config.home_view != View::Shelves
            || cur.repair
            || cur.release.and_then(|r| r.name).is_none()
            || self.intro_disabled();

        self.mark_intro_seen(&cur.version);
        if self.reader.on || self.reader.woke() {
            if self.notice.is_empty() {
                self.notice = line;
            }
            return;
        }
        self.intro_line = line;

        if !skip_motion {
            self.intro_armed = true;
        }
    }

    fn home_still_loading(&self) -> bool {
        self.home_waiting()
            || matches!(
                self.pages.get(&self.tabs.visit()).map(|page| &page.rows),
                Some(super::Rows::Mixed(items)) if items.iter().any(|item| matches!(item, super::Item::Waiting(_)))
            )
    }

    /// Called by `ui::shelves::draw` before drawing cover pictures so pixel terminals do not emit anything
    /// while an intro animation is armed or running, and skips cleanly if no tile has a cover.
    pub(crate) fn intro_maybe_start_on_home(&mut self, paths: &[&str]) {
        if !self.intro_armed {
            return;
        }
        if self.home_begin() {
            self.intro_armed = false;
            return;
        }
        if paths.iter().all(|p| p.is_empty()) {
            // Shelves or Discover may still be arriving while an already-cached section (e.g. recent playlists)
            // or a Waiting tile caused the first frame to draw; stay armed until the page is complete.
            if !self.home_still_loading() {
                self.intro_armed = false;
            }
            return;
        }
        self.intro_armed = false;
        let Some((release, anim)) = find_animation("") else { return };
        if self.intro_line.is_empty() {
            self.intro_line = line_for(release.version, Some(release));
        }
        self.enable_intro_preview();
        self.intro = Some(Playing::new(anim));
    }

    /// Runs `:intro` or `:intro NAME`.
    pub(super) fn intro_command(&mut self, rest: &str) -> Result<(), String> {
        let name = rest.trim();
        let Some((release, anim)) = find_animation(name) else {
            let names = animation_names().join(", ");
            return Err(chilpa_i18n::t_args("Unknown intro `{}`. Available: {}", &[name, &names]));
        };
        if self.reader.on || self.reader.woke() {
            return Err(chilpa_i18n::t("Start animations are off in screen reader mode"));
        }
        if anim.full_screen() {
            if !self.config.intro {
                return Err(chilpa_i18n::t("Start animations are turned off (intro = off)"));
            }
            if self.terminal.colors.is_none()
                || self.config.theme.shown(self.terminal.colors) == crate::ui::theme::Theme::None
                || std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
            {
                return Err(chilpa_i18n::t("Start animations are turned off without color"));
            }
            if reduced_motion() {
                return Err(chilpa_i18n::t("Start animations are turned off with reduced motion"));
            }
            if slow_line() {
                return Err(chilpa_i18n::t("Start animations are turned off on a slow line"));
            }
        }
        if matches!(self.gallery.kind(), Kind::Off) {
            return Err(chilpa_i18n::t("Cover art is turned off"));
        }
        if self.library_empty() || self.home_begin() {
            return Err(chilpa_i18n::t("Add music first to play the start animation"));
        }
        if self.config.home_view != View::Shelves {
            return Err(chilpa_i18n::t("Home is set to lines; switch to shelves with v to play the start animation"));
        }

        // Bring the Home shelves page into view cleanly.
        self.close_pages();
        self.lyrics = false;
        if let Some(i) = self.tabs.routes().iter().position(|r| r.screen == Screen::Home) {
            self.tabs.activate(i);
        } else {
            self.tabs.open(Route::of(Screen::Home));
        }
        self.load();

        self.intro_armed = false;
        self.intro_line = line_for(release.version, Some(release));
        if !anim.full_screen() {
            self.enable_intro_preview();
        }
        self.intro = Some(Playing::new(anim));
        Ok(())
    }

    /// Stops any active or armed start animation immediately and drops temporary preview memory.
    /// Returns `true` if an animation was actually active.
    pub fn stop_intro(&mut self) -> bool {
        self.intro_armed = false;
        let was_playing = self.intro.take().is_some();
        if was_playing {
            self.gallery.set_preview(None);
        }
        was_playing
    }

    /// Advances the intro step state; returns `true` when the frame needs redrawing (at discrete steps or end).
    pub(super) fn intro_tick(&mut self) -> bool {
        if self.reader.on || self.reader.woke() {
            let had_intro = self.stop_intro();
            if !self.intro_line.is_empty() && self.notice.is_empty() {
                self.notice = std::mem::take(&mut self.intro_line);
            } else {
                self.intro_line.clear();
            }
            return had_intro;
        }
        if self.intro_armed && self.home_begin() {
            self.intro_armed = false;
            self.intro_line.clear();
            return true;
        }
        let Some(playing) = self.intro.as_mut() else {
            return false;
        };
        if playing.finished() {
            self.intro = None;
            self.gallery.set_preview(None);
            return true;
        }
        let step = playing.step();
        if step != playing.step_seen {
            playing.step_seen = step;
            return true;
        }
        false
    }

    /// How long `main` should wait for keys before the next intro animation checkpoint.
    pub fn intro_wait(&self) -> Option<Duration> {
        self.intro.as_ref().and_then(Playing::next_wait)
    }

    /// Sets a fixed clock for deterministic frame tests (`0, 0.4, 0.8, 1.2, 1.5 s`).
    pub fn intro_at(&mut self, elapsed: Duration) -> bool {
        let Some(playing) = self.intro.as_mut() else {
            return false;
        };
        playing.fixed = Some(elapsed);
        self.intro_tick()
    }
}
