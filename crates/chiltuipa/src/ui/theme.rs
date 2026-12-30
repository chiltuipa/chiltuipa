//! The themes (#25): the terminal's own colors (the default), dark, light, high contrast, red (the look of 0.1.0), and none.
//!
//! The own palettes use only the levels 0, 95, 135, 175, 215 and 255 of the 6x6x6 color cube, so a
//! 256-color terminal shows exactly the colors a true-color one does and the contrast measured in the
//! tests is the contrast on the screen. A theme never carries a meaning alone: every state also has a
//! sign or a word in the drawing, and `none` (also forced by `NO_COLOR`) uses bold, dim and reverse only.
//! Not measured: the `terminal` theme (its 16 colors are the terminal's to choose) and the `dim`, `good`,
//! `changed` and `bad` styles on the chosen row, which the own themes draw in the accent and background only.

use super::{cube, Look};
use crate::cells::Depth;
use ratatui::style::{Color, Modifier, Style};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Theme {
    /// No background, the terminal's own 16 colors.
    #[default]
    Terminal,
    Dark,
    Light,
    HighContrast,
    /// The look of version 0.1.0: red accent, white text, black ground, the chosen row white on red.
    Red,
    /// Follows the theme and accent chosen in Chilpa, or a named Chilpa theme.
    Chilpa,
    /// Bold, dim and reverse only.
    None,
}

pub const ALL: [Theme; 7] = [Theme::Terminal, Theme::Dark, Theme::Light, Theme::HighContrast, Theme::Red, Theme::Chilpa, Theme::None];

impl Theme {
    pub fn name(self) -> &'static str {
        match self {
            Theme::Terminal => "terminal",
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::HighContrast => "high-contrast",
            Theme::Red => "red",
            Theme::Chilpa => "chilpa",
            Theme::None => "none",
        }
    }

    pub fn parse(word: &str) -> Option<Theme> {
        ALL.into_iter().find(|t| t.name() == word.trim())
    }

    /// What is drawn: no color at all when the terminal has none or `NO_COLOR` is set.
    pub fn shown(self, depth: Option<Depth>) -> Theme {
        if depth.is_none() { Theme::None } else { self }
    }
}

/// Returns true when `slug` names a theme listed by `chilpa_api::theme::choice::entries()`.
pub fn is_chilpa_slug(slug: &str) -> bool {
    let slug = slug.trim();
    !slug.is_empty() && chilpa_api::theme::choice::entries().iter().any(|e| e.slug == slug)
}

/// The Chilpa theme slugs that do not collide with one of the built-in names in `ALL`.
pub fn chilpa_slugs() -> Vec<String> {
    chilpa_api::theme::choice::entries()
        .into_iter()
        .map(|e| e.slug)
        .filter(|slug| Theme::parse(slug).is_none())
        .collect()
}

/// Parses a `theme = ...` setting or `:theme ...` argument.
/// Precedence: built-in chiltuipa names > user `themes/<slug>.json` (and bundled) > Chilpa registry slugs.
pub fn parse_setting(word: &str) -> Option<(Theme, String)> {
    let word = word.trim();
    if let Some(theme) = Theme::parse(word) {
        return Some((theme, String::new()));
    }
    if super::theme_file::exists_for_slug(word) || is_chilpa_slug(word) {
        return Some((Theme::Chilpa, word.to_string()));
    }
    None
}

/// Whether a Chilpa theme slug requires WCAG AAA 7:1 contrast instead of AA 4.5:1.
pub fn is_high_contrast_slug(slug: &str) -> bool {
    matches!(slug, "high-contrast" | "high-contrast-light" | "wcag-dark" | "wcag-light")
}

pub type Rgb = [u8; 3];

/// The colors of a theme with a background of its own.
pub struct Palette {
    pub back: Rgb,
    pub text: Rgb,
    pub dim: Rgb,
    pub accent: Rgb,
    /// The background of the chosen row, and the ink on it.
    pub row: Rgb,
    pub ink: Rgb,
    pub good: Rgb,
    pub changed: Rgb,
    pub bad: Rgb,
}

pub fn palette(theme: Theme) -> Option<Palette> {
    Some(match theme {
        Theme::Dark => Palette { back: [0, 0, 0], text: [215, 215, 215], dim: [135, 135, 135], accent: [95, 175, 255], row: [95, 175, 255], ink: [0, 0, 0], good: [135, 215, 135], changed: [255, 215, 95], bad: [255, 135, 135] },
        Theme::Light => Palette { back: [255, 255, 255], text: [0, 0, 0], dim: [95, 95, 95], accent: [0, 95, 175], row: [0, 95, 175], ink: [255, 255, 255], good: [0, 95, 0], changed: [135, 95, 0], bad: [175, 0, 0] },
        Theme::HighContrast => Palette { back: [0, 0, 0], text: [255, 255, 255], dim: [215, 215, 215], accent: [255, 255, 0], row: [255, 255, 0], ink: [0, 0, 0], good: [135, 255, 135], changed: [255, 175, 0], bad: [255, 135, 135] },
        // Chilpa's dark-oled accent is #D8323A; as text on black it reaches only 4.4, so the text is lighter.
        // The 256 colors have neither, so this is the nearest of the cube that reaches 4.5 (see `palette_for`).
        Theme::Red => Palette { back: [0, 0, 0], text: [255, 255, 255], dim: [135, 135, 135], accent: [215, 95, 95], row: [215, 0, 95], ink: [255, 255, 255], good: [135, 215, 135], changed: [255, 215, 95], bad: [255, 135, 175] },
        Theme::Chilpa => return Some(from_chilpa(&chilpa_api::theme::choice::resolve("system", true, None), Some(Depth::Indexed))),
        Theme::Terminal | Theme::None => return None,
    })
}

/// The colors at a depth: where true color is there, red uses its own exact values, as near to #D8323A as
/// the ratio allows, and Chilpa's default theme resolves at true color. Every other color is of the cube, so
/// the two depths show the same.
pub fn palette_for(theme: Theme, depth: Option<Depth>) -> Option<Palette> {
    if theme == Theme::Chilpa {
        return Some(from_chilpa(&chilpa_api::theme::choice::resolve("system", true, None), depth));
    }
    let mut p = palette(theme)?;
    if theme == Theme::Red && depth == Some(Depth::True) {
        p.accent = [217, 54, 62];
        p.row = [216, 50, 58];
    }
    Some(p)
}

const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

fn nearest_cube([r, g, b]: Rgb) -> Rgb {
    let snap = |v: u8| CUBE_LEVELS[usize::from(cube(v))];
    [snap(r), snap(g), snap(b)]
}

fn move_toward(from: Rgb, to: Rgb, t: f64) -> Rgb {
    let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round().clamp(0.0, 255.0) as u8;
    [mix(from[0], to[0]), mix(from[1], to[1]), mix(from[2], to[2])]
}

fn best_pole(bg: Rgb) -> Rgb {
    if contrast([255, 255, 255], bg) >= contrast([0, 0, 0], bg) { [255, 255, 255] } else { [0, 0, 0] }
}

/// Moves `fg` toward black or white until its WCAG contrast ratio against `bg` reaches `need`.
pub fn ensure_contrast(fg: Rgb, bg: Rgb, need: f64) -> Rgb {
    if contrast(fg, bg) >= need { return fg; }
    let target = best_pole(bg);
    if contrast(target, bg) < need { return target; }
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        if contrast(move_toward(fg, target, mid), bg) >= need {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    move_toward(fg, target, hi)
}

/// Snaps `fg` to the 6x6x6 cube and moves it toward black or white until its contrast against `bg` reaches `need`.
pub fn ensure_cube_contrast(fg: Rgb, bg: Rgb, need: f64) -> Rgb {
    let snapped = nearest_cube(fg);
    if contrast(snapped, bg) >= need { return snapped; }
    let target = best_pole(bg);
    for step in 1..=255u16 {
        let candidate = nearest_cube(move_toward(fg, target, f64::from(step) / 255.0));
        if contrast(candidate, bg) >= need {
            return candidate;
        }
    }
    target
}

/// If a row color is too mid-toned for even white or black ink to reach `need`, push `row` away from `ink`.
fn ensure_row_and_ink(row: Rgb, ink: Rgb, need: f64, indexed: bool) -> (Rgb, Rgb) {
    let fix = |fg: Rgb, bg: Rgb| if indexed { ensure_cube_contrast(fg, bg, need) } else { ensure_contrast(fg, bg, need) };
    let fixed_ink = fix(ink, row);
    if contrast(fixed_ink, row) >= need {
        return (row, fixed_ink);
    }
    let pole = best_pole(row);
    let opposite = if pole == [255, 255, 255] { [0, 0, 0] } else { [255, 255, 255] };
    for step in 1..=255u16 {
        let candidate = move_toward(row, opposite, f64::from(step) / 255.0);
        let candidate = if indexed { nearest_cube(candidate) } else { candidate };
        if contrast(pole, candidate) >= need {
            return (candidate, pole);
        }
    }
    (opposite, pole)
}

fn rgba_to_rgb(c: chilpa_api::theme::Rgba) -> Rgb {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [byte(c.r), byte(c.g), byte(c.b)]
}

fn blend(fg: chilpa_api::theme::Rgba, bg: chilpa_api::theme::Rgba) -> Rgb {
    let a = fg.a.clamp(0.0, 1.0);
    let mix = |f: f64, b: f64| ((f * a + b * (1.0 - a)).clamp(0.0, 1.0) * 255.0).round() as u8;
    [mix(fg.r, bg.r), mix(fg.g, bg.g), mix(fg.b, bg.b)]
}

/// Applies WCAG contrast correction (`need` = 4.5:1 or 7:1) to a raw palette at the given color depth.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_palette(
    raw_back: Rgb,
    raw_text: Rgb,
    raw_dim: Rgb,
    raw_accent: Rgb,
    raw_row: Rgb,
    raw_ink: Rgb,
    raw_good: Rgb,
    raw_changed: Rgb,
    raw_bad: Rgb,
    need: f64,
    depth: Option<Depth>,
) -> Palette {
    let indexed = depth == Some(Depth::Indexed);
    let fix = |fg: Rgb, bg: Rgb| if indexed { ensure_cube_contrast(fg, bg, need) } else { ensure_contrast(fg, bg, need) };
    let back = if indexed { nearest_cube(raw_back) } else { raw_back };
    let text = fix(raw_text, back);
    let dim = fix(raw_dim, back);
    let accent = fix(raw_accent, back);
    let good = fix(raw_good, back);
    let changed = fix(raw_changed, back);
    let mut bad = fix(raw_bad, back);
    if bad == accent {
        let dark = luminance(back) < 0.5;
        let alt = if dark { [255, 95, 95] } else { [175, 0, 0] };
        let alt = if fix(alt, back) == accent { if dark { [255, 135, 175] } else { [135, 0, 95] } } else { alt };
        bad = fix(alt, back);
    }
    let row_in = if indexed { nearest_cube(raw_row) } else { raw_row };
    let (row, ink) = ensure_row_and_ink(row_in, raw_ink, need, indexed);
    Palette { back, text, dim, accent, row, ink, good, changed, bad }
}

/// Converts a Chilpa theme into a terminal `Palette`, moving colors toward black or white so every
/// text/background pair reaches 4.5:1 (7:1 for high-contrast themes) at both true color and 256 colors.
pub fn from_chilpa(ct: &chilpa_api::theme::Theme, depth: Option<Depth>) -> Palette {
    let need = if is_high_contrast_slug(ct.id()) { 7.0 } else { 4.5 };
    let back_rgba = ct.color("surface.window").unwrap_or(chilpa_api::theme::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
    let pick = |token: &str, fallback: Rgb| ct.color(token).map_or(fallback, |c| blend(c, back_rgba));
    let raw_accent = pick("accent", [95, 175, 255]);
    resolve_palette(
        rgba_to_rgb(back_rgba),
        pick("text.primary", [255, 255, 255]),
        pick("text.secondary", [135, 135, 135]),
        raw_accent,
        raw_accent,
        ct.color("text.onAccent").map_or([0, 0, 0], rgba_to_rgb),
        pick("status.positive", [135, 215, 135]),
        pick("status.warning", [255, 215, 95]),
        pick("status.negative", [255, 135, 135]),
        need,
        depth,
    )
}

/// The pairs of text and background that are drawn, with the ratio each must reach.
pub fn pairs(theme: Theme, depth: Option<Depth>) -> Vec<(Rgb, Rgb, f64)> {
    let Some(p) = palette_for(theme, depth) else { return Vec::new() };
    let need = if theme == Theme::HighContrast { 7.0 } else { 4.5 };
    let mut pairs: Vec<_> = [p.text, p.dim, p.accent, p.good, p.changed, p.bad].into_iter().map(|c| (c, p.back, need)).collect();
    // The chosen row: its ink on its color.
    pairs.push((p.ink, p.row, need));
    // A failure is not told by the accent's tone.
    assert!(theme == Theme::Terminal || p.bad != p.accent);
    pairs
}

fn linear(v: u8) -> f64 {
    let s = f64::from(v) / 255.0;
    if s <= 0.039_28 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

/// The WCAG relative luminance.
pub fn luminance([r, g, b]: Rgb) -> f64 {
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// The WCAG contrast ratio, 1 to 21.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The paint of the whole window, where the theme has a background.
pub fn base(theme: Theme, depth: Option<Depth>) -> Option<Style> {
    base_with_palette(theme, depth, palette_for(theme.shown(depth), depth))
}

/// The paint of the whole window using a pre-resolved palette (needed for `Theme::Chilpa`).
pub fn base_with_palette(theme: Theme, depth: Option<Depth>, palette: Option<Palette>) -> Option<Style> {
    let shown = theme.shown(depth);
    let (p, depth) = (palette?, depth?);
    if matches!(shown, Theme::Terminal | Theme::None) { return None; }
    Some(Style::new().bg(color(p.back, depth)).fg(color(p.text, depth)))
}

pub(super) fn color([r, g, b]: Rgb, depth: Depth) -> Color {
    match depth {
        Depth::True => Color::Rgb(r, g, b),
        Depth::Indexed => Color::Indexed(16 + 36 * cube(r) + 6 * cube(g) + cube(b)),
    }
}

pub(super) fn look_with_palette(theme: Theme, depth: Option<Depth>, palette: Option<Palette>) -> Look {
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let shown = theme.shown(depth);
    let (Some(p), Some(depth)) = (palette, depth) else {
        return match shown {
            Theme::Terminal => Look { accent: Style::new().fg(Color::Cyan), dim: Style::new().add_modifier(Modifier::DIM), chosen: Style::new().add_modifier(Modifier::REVERSED), good: Style::new().fg(Color::Green), changed: Style::new().fg(Color::Yellow), bad: Style::new().fg(Color::Red) },
            _ => Look { accent: bold, dim: Style::new().add_modifier(Modifier::DIM), chosen: Style::new().add_modifier(Modifier::REVERSED), good: bold, changed: Style::new(), bad: bold },
        };
    };
    let fg = |c| Style::new().fg(color(c, depth));
    let strong = if shown == Theme::HighContrast { bold } else { Style::new() };
    Look {
        accent: fg(p.accent).patch(strong),
        dim: fg(p.dim),
        chosen: Style::new().bg(color(p.row, depth)).fg(color(p.ink, depth)).patch(strong),
        good: fg(p.good).patch(strong),
        changed: fg(p.changed).patch(strong),
        bad: fg(p.bad).patch(strong),
    }
}

#[cfg(test)]
pub(super) fn look(theme: Theme, depth: Option<Depth>) -> Look {
    look_with_palette(theme, depth, palette_for(theme.shown(depth), depth))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ratio_is_the_one_wcag_gives() {
        assert!((contrast([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 1e-9);
        assert!((contrast([119, 119, 119], [255, 255, 255]) - 4.48).abs() < 0.01);
    }

    #[test]
    fn every_pair_of_the_own_themes_reaches_its_ratio_at_both_color_depths() {
        for theme in ALL {
          for depth in [Some(Depth::True), Some(Depth::Indexed)] {
            for (text, back, need) in pairs(theme, depth) {
                let seen = |c: Rgb| -> Rgb {
                    let level = |v| [0u8, 95, 135, 175, 215, 255][usize::from(cube(v))];
                    [level(c[0]), level(c[1]), level(c[2])]
                };
                if depth == Some(Depth::Indexed) {
                    assert_eq!(seen(text), text, "{theme:?} {text:?} is not a color of the 256 cube");
                    assert_eq!(seen(back), back);
                }
                let got = contrast(text, back);
                assert!(got >= need, "{theme:?}: {text:?} on {back:?} is {got:.2}, needs {need}");
            }
          }
        }
        let t = Some(Depth::True);
        assert!(!pairs(Theme::HighContrast, t).is_empty() && !pairs(Theme::Dark, t).is_empty() && !pairs(Theme::Light, t).is_empty() && !pairs(Theme::Red, t).is_empty());
    }

    #[test]
    fn red_is_as_near_to_the_red_of_chilpa_as_the_ratio_allows() {
        let chilpa = [216u8, 50, 58];
        let dist = |c: Rgb| -> i32 { (0..3).map(|i| (i32::from(c[i]) - i32::from(chilpa[i])).pow(2)).sum() };
        // True color: the row is Chilpa's own red; the text is the nearest point toward white that reaches 4.5.
        let t = palette_for(Theme::Red, Some(Depth::True)).unwrap();
        assert_eq!(t.row, chilpa);
        assert!(contrast(t.accent, [0, 0, 0]) >= 4.5 && contrast([t.accent[0] - 1, t.accent[1] - 4, t.accent[2] - 4], [0, 0, 0]) < 4.5 + 0.05);
        // 256 colors: no color of the cube is nearer and reaches the ratio.
        let levels = [0u8, 95, 135, 175, 215, 255];
        let p = palette(Theme::Red).unwrap();
        for r in levels { for g in levels { for b in levels {
            let c = [r, g, b];
            if contrast(c, [0, 0, 0]) >= 4.5 { assert!(dist(c) >= dist(p.accent), "{c:?} is nearer for the text"); }
            if contrast(p.ink, c) >= 4.5 { assert!(dist(c) >= dist(p.row), "{c:?} is nearer for the row"); }
        } } }
    }

    #[test]
    fn names_round_trip_and_no_color_wins() {
        for theme in ALL {
            assert_eq!(Theme::parse(theme.name()), Some(theme));
        }
        assert_eq!(Theme::parse("pink"), None);
        assert_eq!(Theme::Dark.shown(None), Theme::None, "NO_COLOR or a terminal without color");
        assert!(base(Theme::Dark, None).is_none() && base(Theme::Terminal, Some(Depth::True)).is_none());
        assert!(base(Theme::Light, Some(Depth::Indexed)).is_some());
    }

    #[test]
    fn the_terminal_theme_sets_no_background_and_none_sets_no_color() {
        for depth in [Some(Depth::True), Some(Depth::Indexed)] {
            let l = look(Theme::Terminal, depth);
            for style in [l.accent, l.dim, l.chosen, l.good, l.changed, l.bad] {
                assert_eq!(style.bg, None);
            }
        }
        let l = look(Theme::None, Some(Depth::True));
        for style in [l.accent, l.dim, l.chosen, l.good, l.changed, l.bad] {
            assert!(style.fg.is_none() && style.bg.is_none());
        }
    }

    #[test]
    fn every_chilpa_theme_reaches_contrast_at_both_depths() {
        let entries = chilpa_api::theme::choice::entries();
        let fixed: Vec<_> = entries.into_iter().filter(|e| e.slug != "auto" && e.slug != "custom").collect();
        assert!(fixed.len() >= 30, "expected Chilpa's theme catalog, got {}", fixed.len());
        for entry in fixed {
            let ct = chilpa_api::theme::choice::resolve(&entry.slug, true, None);
            let need = if is_high_contrast_slug(ct.id()) { 7.0 } else { 4.5 };
            for depth in [Some(Depth::True), Some(Depth::Indexed)] {
                let p = from_chilpa(&ct, depth);
                if depth == Some(Depth::Indexed) {
                    for c in [p.back, p.text, p.dim, p.accent, p.row, p.ink, p.good, p.changed, p.bad] {
                        assert_eq!(nearest_cube(c), c, "{} {c:?} is not on the 256 cube", entry.slug);
                    }
                }
                for (name, fg) in [("text", p.text), ("dim", p.dim), ("accent", p.accent), ("good", p.good), ("changed", p.changed), ("bad", p.bad)] {
                    let got = contrast(fg, p.back);
                    assert!(got >= need, "{} ({depth:?}) {name}: {fg:?} on {:?} is {got:.2}, needs {need}", entry.slug, p.back);
                }
                let row_got = contrast(p.ink, p.row);
                assert!(row_got >= need, "{} ({depth:?}) row ink: {:?} on {:?} is {row_got:.2}, needs {need}", entry.slug, p.ink, p.row);
                assert_ne!(p.bad, p.accent, "{} ({depth:?}) bad must differ from accent", entry.slug);
            }
        }
    }

    #[test]
    fn tokyo_night_muted_and_dark_on_accent_are_corrected() {
        for (slug, check_row) in [("tokyo-night", false), ("dark", true)] {
            let ct = chilpa_api::theme::choice::resolve(slug, true, None);
            for depth in [Some(Depth::True), Some(Depth::Indexed)] {
                let p = from_chilpa(&ct, depth);
                assert!(contrast(p.dim, p.back) >= 4.5, "{slug} ({depth:?}) dim contrast");
                if check_row {
                    assert!(contrast(p.ink, p.row) >= 4.5, "{slug} ({depth:?}) ink on row contrast");
                }
            }
        }
    }

    #[test]
    fn colliding_names_keep_their_existing_palettes_and_parse_setting_accepts_chilpa_slugs() {
        assert_eq!(parse_setting("dark"), Some((Theme::Dark, String::new())));
        assert_eq!(parse_setting("light"), Some((Theme::Light, String::new())));
        assert_eq!(parse_setting("high-contrast"), Some((Theme::HighContrast, String::new())));
        assert_eq!(parse_setting("chilpa"), Some((Theme::Chilpa, String::new())));
        assert_eq!(parse_setting("nord"), Some((Theme::Chilpa, "nord".into())));
        assert_eq!(parse_setting("no-such-theme"), None);
    }
}
