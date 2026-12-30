//! Drop-in JSON theme files (#25, #406) compatible with Chilpa's `CustomThemeBase`
//! format (`is_dark` + 11 `#rrggbb` keys), plus optional terminal metadata
//! (`name`, `high_contrast`, `frames`, `sign`).

use super::theme::{self, Palette, Rgb, Theme};
use crate::cells::Depth;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The eleven required opaque `#rrggbb` keys of Chilpa's `CustomThemeBase`.
pub const REQUIRED_COLORS: [&str; 11] = [
    "surface_main",
    "surface_card",
    "surface_elevated",
    "text_primary",
    "text_secondary",
    "accent",
    "danger",
    "warning",
    "success",
    "border",
    "favorite",
];

/// Bundled drop-in themes shipped with chiltuipa (Part of #25, #406).
pub const BUNDLED: [(&str, &str); 3] = [
    ("bunny", include_str!("../../themes/bunny.json")),
    ("ribbon", include_str!("../../themes/ribbon.json")),
    ("turbo", include_str!("../../themes/turbo.json")),
];

/// Alternative names accepted for bundled themes.
const ALIASES: [(&str, &str); 1] = [("borland", "turbo")];

fn resolve_alias(slug: &str) -> &str {
    ALIASES.iter().find(|(alias, _)| *alias == slug).map_or(slug, |(_, target)| *target)
}

/// A validated drop-in theme file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeFile {
    pub is_dark: bool,
    pub surface_main: Rgb,
    pub surface_card: Rgb,
    pub surface_elevated: Rgb,
    pub text_primary: Rgb,
    pub text_secondary: Rgb,
    pub accent: Rgb,
    pub danger: Rgb,
    pub warning: Rgb,
    pub success: Rgb,
    pub border: Rgb,
    pub favorite: Rgb,
    pub name: Option<String>,
    pub high_contrast: bool,
    pub frames: Option<String>,
    pub sign: Option<String>,
}

/// Validates a theme slug (lowercase ASCII letters, digits, `-`, or `_`; no paths).
pub fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The folder where users drop `*.json` theme files: `<config>/themes/`.
pub fn themes_dir() -> Option<PathBuf> {
    let config = crate::config::Config::path()?;
    Some(config.parent()?.join("themes"))
}

/// Valid `*.json` theme slugs found in `<config>/themes/`, excluding built-in names.
pub fn user_slugs() -> Vec<String> {
    let Some(dir) = themes_dir() else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut slugs: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                return None;
            }
            let stem = path.file_stem()?.to_str()?;
            if !is_valid_slug(stem) || Theme::parse(stem).is_some() {
                return None;
            }
            Some(stem.to_string())
        })
        .collect();
    slugs.sort();
    slugs.dedup();
    slugs
}

/// Bundled theme slugs that do not collide with built-in names.
pub fn bundled_slugs() -> Vec<String> {
    BUNDLED.iter().map(|(slug, _)| (*slug).to_string()).collect()
}

/// Whether `slug` exists as a user drop-in file or bundled theme file.
pub fn exists_for_slug(slug: &str) -> bool {
    let slug = resolve_alias(slug);
    if !is_valid_slug(slug) {
        return false;
    }
    if let Some(dir) = themes_dir() {
        if dir.join(format!("{slug}.json")).is_file() {
            return true;
        }
    }
    BUNDLED.iter().any(|(name, _)| *name == slug)
}

/// Reads and strictly validates a theme file for `slug`.
/// User files in `<config>/themes/<slug>.json` take precedence over bundled themes.
pub fn load_for_slug(slug: &str) -> Result<Option<ThemeFile>, String> {
    let slug = resolve_alias(slug);
    if !is_valid_slug(slug) {
        return Ok(None);
    }
    if let Some(dir) = themes_dir() {
        let path = dir.join(format!("{slug}.json"));
        if path.is_file() {
            return load_path(&path).map(Some);
        }
    }
    if let Some((_, json)) = BUNDLED.iter().find(|(name, _)| *name == slug) {
        return parse_json(json).map(Some);
    }
    Ok(None)
}

/// Maximum allowed size of a drop-in theme JSON file (64 KiB).
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Reads and strictly validates a theme file from an explicit path.
pub fn load_path(path: &Path) -> Result<ThemeFile, String> {
    if !path.is_file() {
        return Err(format!("theme path {} is not a regular file", path.display()));
    }
    let file = std::fs::File::open(path)
        .map_err(|e| format!("cannot read theme file {}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(file, MAX_FILE_BYTES + 1), &mut bytes)
        .map_err(|e| format!("cannot read theme file {}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("theme file {} exceeds {MAX_FILE_BYTES} bytes", path.display()));
    }
    let text = String::from_utf8(bytes)
        .map_err(|e| format!("cannot read theme file {}: {e}", path.display()))?;
    parse_json(&text)
}

/// Parses an opaque `#rrggbb` hex string strictly (no shorthand, no alpha, no fallback).
pub fn parse_hex(s: &str) -> Option<Rgb> {
    let bytes = s.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let hex_byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([hex_byte(1)?, hex_byte(3)?, hex_byte(5)?])
}

/// Strips control characters and truncates untrusted text before putting it in an error message.
fn sanitize_for_error(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(32).collect()
}

/// Formats an RGB triple as lowercase `#rrggbb`.
pub fn format_hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Strictly parses and validates a drop-in JSON theme string.
pub fn parse_json(text: &str) -> Result<ThemeFile, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("invalid theme JSON: {e}"))?;
    let obj = root.as_object().ok_or_else(|| "theme JSON must be an object".to_string())?;

    let is_dark = match obj.get("is_dark") {
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("theme field 'is_dark' must be a boolean".into()),
        None => return Err("missing required theme field 'is_dark'".into()),
    };

    let color = |key: &str| -> Result<Rgb, String> {
        let s = match obj.get(key) {
            Some(Value::String(s)) => s.as_str(),
            Some(_) => return Err(format!("theme field '{key}' must be a #rrggbb string")),
            None => return Err(format!("missing required theme field '{key}'")),
        };
        parse_hex(s).ok_or_else(|| {
            format!("invalid hex color for '{key}': expected #rrggbb, got '{}'", sanitize_for_error(s))
        })
    };

    let name = match obj.get("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.trim().is_empty() && !s.chars().any(char::is_control) => Some(s.trim().to_string()),
        Some(_) => return Err("theme field 'name' must be a non-empty string without control characters".into()),
    };

    let high_contrast = match obj.get("high_contrast") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("theme field 'high_contrast' must be a boolean".into()),
    };

    let frames = match obj.get("frames") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if matches!(s.as_str(), "single" | "double") => Some(s.clone()),
        Some(_) => return Err("theme field 'frames' must be 'single' or 'double'".into()),
    };

    let sign = match obj.get("sign") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.trim().is_empty() && !s.chars().any(char::is_control) => Some(s.trim().to_string()),
        Some(_) => return Err("theme field 'sign' must be a non-empty string without control characters".into()),
    };

    Ok(ThemeFile {
        is_dark,
        surface_main: color("surface_main")?,
        surface_card: color("surface_card")?,
        surface_elevated: color("surface_elevated")?,
        text_primary: color("text_primary")?,
        text_secondary: color("text_secondary")?,
        accent: color("accent")?,
        danger: color("danger")?,
        warning: color("warning")?,
        success: color("success")?,
        border: color("border")?,
        favorite: color("favorite")?,
        name,
        high_contrast,
        frames,
        sign,
    })
}

impl ThemeFile {
    /// Picks black or white as the initial ink color for text drawn on `accent`.
    fn default_on_accent(&self) -> Rgb {
        if theme::contrast([255, 255, 255], self.accent) >= theme::contrast([0, 0, 0], self.accent) {
            [255, 255, 255]
        } else {
            [0, 0, 0]
        }
    }

    /// Converts this theme file to a terminal `Palette` with WCAG contrast correction.
    pub fn to_palette(&self, depth: Option<Depth>) -> Palette {
        let need = if self.high_contrast { 7.0 } else { 4.5 };
        theme::resolve_palette(
            self.surface_main,
            self.text_primary,
            self.text_secondary,
            self.accent,
            self.accent,
            self.default_on_accent(),
            self.success,
            self.warning,
            self.danger,
            need,
            depth,
        )
    }

    /// Renders a human-readable validation and contrast report for `--check-theme`.
    pub fn report(&self, label: &str) -> String {
        let need = if self.high_contrast { 7.0 } else { 4.5 };
        let mut out = String::new();
        let clean_label: String = label.chars().filter(|c| !c.is_control()).collect();
        out.push_str(&format!("Theme: {} ({})\n", self.name.as_deref().unwrap_or(&clean_label), if self.is_dark { "dark" } else { "light" }));
        out.push_str(&format!("Target contrast: {:.1}:1\n", need));
        if let Some(frames) = &self.frames {
            out.push_str(&format!("Frames: {frames}\n"));
        }
        if let Some(sign) = &self.sign {
            out.push_str(&format!("Sign: {sign}\n"));
        }
        out.push_str("\nTokens:\n");
        let tokens = [
            ("surface_main", self.surface_main),
            ("surface_card", self.surface_card),
            ("surface_elevated", self.surface_elevated),
            ("text_primary", self.text_primary),
            ("text_secondary", self.text_secondary),
            ("accent", self.accent),
            ("danger", self.danger),
            ("warning", self.warning),
            ("success", self.success),
            ("border", self.border),
            ("favorite", self.favorite),
        ];
        for (name, rgb) in tokens {
            out.push_str(&format!("  {name:<18} {}\n", format_hex(rgb)));
        }
        for (depth_name, depth) in [("true color", Some(Depth::True)), ("256 colors", Some(Depth::Indexed))] {
            let p = self.to_palette(depth);
            out.push_str(&format!("\nContrast ({depth_name}):\n"));
            let raw_ink = self.default_on_accent();
            let checks = [
                ("text_primary", self.text_primary, p.text, self.surface_main, p.back),
                ("text_secondary", self.text_secondary, p.dim, self.surface_main, p.back),
                ("accent", self.accent, p.accent, self.surface_main, p.back),
                ("success", self.success, p.good, self.surface_main, p.back),
                ("warning", self.warning, p.changed, self.surface_main, p.back),
                ("danger", self.danger, p.bad, self.surface_main, p.back),
                ("row_ink", raw_ink, p.ink, self.accent, p.row),
            ];
            for (name, raw_fg, fixed_fg, raw_bg, fixed_bg) in checks {
                let before = theme::contrast(raw_fg, raw_bg);
                let after = theme::contrast(fixed_fg, fixed_bg);
                let adjusted = if raw_fg != fixed_fg || raw_bg != fixed_bg { " (adjusted)" } else { "" };
                out.push_str(&format!(
                    "  {name:<16} {} on {} -> {} on {}  {before:.2}:1 -> {after:.2}:1{adjusted}\n",
                    format_hex(raw_fg),
                    format_hex(raw_bg),
                    format_hex(fixed_fg),
                    format_hex(fixed_bg),
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_json() -> &'static str {
        r##"{
            "is_dark": true,
            "surface_main": "#101010",
            "surface_card": "#181818",
            "surface_elevated": "#222222",
            "text_primary": "#f0f0f0",
            "text_secondary": "#888888",
            "accent": "#4285f4",
            "danger": "#ef4444",
            "warning": "#fbbf24",
            "success": "#3fae6a",
            "border": "#3a3a3a",
            "favorite": "#f472b6"
        }"##
    }

    #[test]
    fn parses_valid_theme_and_enforces_contrast() {
        let tf = parse_json(valid_json()).expect("valid JSON");
        assert!(tf.is_dark);
        for depth in [Some(Depth::True), Some(Depth::Indexed)] {
            let p = tf.to_palette(depth);
            for fg in [p.text, p.dim, p.accent, p.good, p.changed, p.bad] {
                assert!(theme::contrast(fg, p.back) >= 4.5, "{depth:?} {fg:?} on {:?}", p.back);
            }
            assert!(theme::contrast(p.ink, p.row) >= 4.5);
        }
    }

    #[test]
    fn rejects_invalid_json_missing_fields_and_bad_hex() {
        assert!(parse_json("{").unwrap_err().contains("invalid theme JSON"));
        assert!(parse_json("[]").unwrap_err().contains("object"));
        assert!(parse_json("{}").unwrap_err().contains("is_dark"));
        let missing = valid_json().replace(r##""accent": "#4285f4","##, "");
        assert!(parse_json(&missing).unwrap_err().contains("accent"));
        let bad_hex = valid_json().replace("#4285f4", "#fff");
        assert!(parse_json(&bad_hex).unwrap_err().contains("invalid hex"));
        let bad_hex2 = valid_json().replace("#4285f4", "blue");
        assert!(parse_json(&bad_hex2).unwrap_err().contains("invalid hex"));
        let bad_frames = valid_json().replace("\"is_dark\": true,", "\"is_dark\": true, \"frames\": \"dotted\",");
        assert!(parse_json(&bad_frames).unwrap_err().contains("frames"));
    }

    #[test]
    fn validates_slugs_against_traversal() {
        assert!(is_valid_slug("bunny"));
        assert!(is_valid_slug("my-theme_2"));
        assert!(!is_valid_slug(""));
        assert!(!is_valid_slug("../evil"));
        assert!(!is_valid_slug("a/b"));
        assert!(!is_valid_slug("Upper"));
    }

    #[test]
    fn bundled_themes_are_valid_and_readable() {
        for (slug, json) in BUNDLED {
            let tf = parse_json(json).unwrap_or_else(|e| panic!("{slug}: {e}"));
            if slug == "turbo" {
                assert!(tf.is_dark, "turbo has a blue dark ground");
                assert_eq!(tf.frames.as_deref(), Some("double"));
            } else {
                assert!(!tf.is_dark, "{slug} must have a light ground");
                assert!(tf.sign.is_some(), "{slug} should carry its sign");
            }
            for depth in [Some(Depth::True), Some(Depth::Indexed)] {
                let p = tf.to_palette(depth);
                for (name, fg) in [("text", p.text), ("dim", p.dim), ("accent", p.accent), ("good", p.good), ("changed", p.changed), ("bad", p.bad)] {
                    let ratio = theme::contrast(fg, p.back);
                    assert!(ratio >= 4.5, "{slug} ({depth:?}) {name}: {ratio:.2}");
                }
                let row_ratio = theme::contrast(p.ink, p.row);
                assert!(row_ratio >= 4.5, "{slug} ({depth:?}) row_ink: {row_ratio:.2}");
                assert_ne!(p.bad, p.accent, "{slug} ({depth:?}) bad != accent");
            }
            let report = tf.report(slug);
            assert!(report.contains("true color") && report.contains("256 colors"));
        }
        assert!(exists_for_slug("borland"));
        assert_eq!(load_for_slug("borland").unwrap(), load_for_slug("turbo").unwrap());
    }

    #[test]
    fn parse_hex_rejects_non_ascii_and_signs_without_panicking() {
        assert_eq!(parse_hex("#112233"), Some([0x11, 0x22, 0x33]));
        assert_eq!(parse_hex("#aAbBcC"), Some([0xaa, 0xbb, 0xcc]));
        // 7-byte UTF-8 string whose byte offsets split multibyte chars.
        assert_eq!("#ééé".len(), 7);
        assert_eq!(parse_hex("#ééé"), None);
        // Leading '+' is accepted by u8::from_str_radix if not guarded.
        assert_eq!(parse_hex("#+a+b+c"), None);
        assert_eq!(parse_hex("+a+b+c"), None);
    }

    #[test]
    fn parse_json_sanitizes_invalid_hex_errors() {
        let escaped = valid_json().replace("#4285f4", r"\u001b[31mnot-a-color\u001b[0m");
        let err = parse_json(&escaped).unwrap_err();
        assert!(!err.chars().any(char::is_control), "control chars leaked: {err:?}");
        assert!(err.contains("[31mnot-a-color[0m"), "{err:?}");

        let long = "z".repeat(80);
        let too_long = valid_json().replace("#4285f4", &long);
        let err = parse_json(&too_long).unwrap_err();
        assert!(err.contains(&format!("got '{}'", "z".repeat(32))), "{err:?}");
        assert!(!err.contains(&"z".repeat(33)), "{err:?}");
    }

    #[test]
    fn load_path_checks_regular_file_and_size_cap() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-theme-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let dir_err = load_path(&dir).unwrap_err();
        assert!(dir_err.contains("not a regular file"), "{dir_err}");

        let big = dir.join("big.json");
        std::fs::write(&big, vec![b' '; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        let big_err = load_path(&big).unwrap_err();
        assert!(big_err.contains("exceeds"), "{big_err}");

        let ok = dir.join("ok.json");
        std::fs::write(&ok, valid_json()).unwrap();
        assert!(load_path(&ok).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn report_sanitizes_label_fallback() {
        let tf = parse_json(valid_json()).expect("valid JSON");
        assert!(tf.name.is_none());
        let report = tf.report("bad\u{1b}[31mlabel\n");
        let first_line = report.lines().next().unwrap();
        assert!(!first_line.chars().any(char::is_control), "{first_line:?}");
        assert_eq!(first_line, "Theme: bad[31mlabel (dark)");
    }
}
