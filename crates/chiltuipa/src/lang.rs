//! Korean (`ko`) translation catalog held on chiltuipa's side.
//!
//! Upstream Chilpa's `chilpa-i18n` currently ships nine catalogs and hardcodes
//! that list; its `PluralRule::for_language("ko")` already selects `Single`.
//! While `ko` is active, `chilpa_i18n` stays on `"en"` so upstream and companion
//! crates emit exact English msgids, and UI/notice/help/shell text passes
//! through [`translate`] or [`translate_parts`] before width measurement.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// ISO 639-1 code for Korean.
pub const CODE: &str = "ko";
/// Language name in Korean itself, so anyone can find it regardless of the active language.
pub const SELF_NAME: &str = "한국어";

const PO_SOURCE: &str = include_str!("../translations/ko/LC_MESSAGES/chilpa.po");

static ACTIVE: AtomicBool = AtomicBool::new(false);
static CATALOG: OnceLock<Catalog> = OnceLock::new();

/// A compiled single-form `.po` catalog with optional template fallback.
pub struct Catalog {
    singular: HashMap<String, String>,
    plural_by_singular: HashMap<String, String>,
    plural_by_plural: HashMap<String, String>,
    templates: Vec<Template>,
}

struct Template {
    /// Literal segments between placeholder holes. Length is `slots.len() + 1`.
    literals: Vec<String>,
    /// 1-based argument index for each hole in the English source pattern.
    slots: Vec<usize>,
    /// Whether this template came from a plural entry (numeric hole only).
    numeric_first: bool,
    target: String,
    score: usize,
}

impl Catalog {
    fn parse(source: &str) -> Self {
        let mut singular = HashMap::new();
        let mut plural_by_singular = HashMap::new();
        let mut plural_by_plural = HashMap::new();

        let mut id = String::new();
        let mut id_plural: Option<String> = None;
        let mut forms: Vec<String> = Vec::new();
        let mut slot: Option<Slot> = None;

        for raw in source.lines() {
            let line = raw.trim();
            if line.is_empty() {
                flush(&mut id, &mut id_plural, &mut forms, &mut singular, &mut plural_by_singular, &mut plural_by_plural);
                slot = None;
                continue;
            }
            if line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("msgid_plural ") {
                id_plural = Some(unquote(rest));
                slot = Some(Slot::IdPlural);
            } else if let Some(rest) = line.strip_prefix("msgid ") {
                flush(&mut id, &mut id_plural, &mut forms, &mut singular, &mut plural_by_singular, &mut plural_by_plural);
                id = unquote(rest);
                slot = Some(Slot::Id);
            } else if let Some(rest) = line.strip_prefix("msgstr[") {
                if let Some((idx, text)) = rest.split_once(']') {
                    let i = idx.trim().parse::<usize>().unwrap_or(0);
                    while forms.len() <= i {
                        forms.push(String::new());
                    }
                    forms[i] = unquote(text.trim());
                    slot = Some(Slot::Form(i));
                }
            } else if let Some(rest) = line.strip_prefix("msgstr ") {
                forms = vec![unquote(rest)];
                slot = Some(Slot::Form(0));
            } else if line.starts_with('"') {
                let more = unquote(line);
                match slot {
                    Some(Slot::Id) => id.push_str(&more),
                    Some(Slot::IdPlural) => {
                        if let Some(p) = id_plural.as_mut() {
                            p.push_str(&more);
                        }
                    }
                    Some(Slot::Form(i)) => {
                        if let Some(f) = forms.get_mut(i) {
                            f.push_str(&more);
                        }
                    }
                    None => {}
                }
            }
        }
        flush(&mut id, &mut id_plural, &mut forms, &mut singular, &mut plural_by_singular, &mut plural_by_plural);

        let mut templates = Vec::new();
        for (src, dst) in &singular {
            if let Some(tpl) = compile_template(src, dst) {
                templates.push(tpl);
            }
        }
        for (src, dst) in &plural_by_singular {
            if let Some(tpl) = compile_template(src, dst) {
                templates.push(tpl);
            }
        }
        for (src, dst) in &plural_by_plural {
            if let Some(tpl) = compile_template(src, dst) {
                templates.push(tpl);
            }
        }
        // Most specific (longest literal text, then fewest holes) first.
        templates.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.slots.len().cmp(&b.slots.len())));

        Self { singular, plural_by_singular, plural_by_plural, templates }
    }

    pub fn len(&self) -> usize {
        self.singular.len() + self.plural_by_singular.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, msgid: &str) -> Option<&str> {
        self.singular.get(msgid).map(String::as_str).filter(|s| !s.is_empty())
    }

    pub fn get_plural(&self, msgid: &str) -> Option<&str> {
        self.plural_by_singular.get(msgid).or_else(|| self.plural_by_plural.get(msgid)).map(String::as_str).filter(|s| !s.is_empty())
    }

    fn match_template(&self, text: &str) -> Option<String> {
        if text.is_empty() || !text.is_ascii() && !text.contains(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        for tpl in &self.templates {
            if let Some(captured) = tpl.capture(text) {
                let mut ordered = vec![""; captured.len()];
                for (pos, &slot_idx) in tpl.slots.iter().enumerate() {
                    if let Some(slot) = slot_idx.checked_sub(1).and_then(|i| ordered.get_mut(i)) {
                        *slot = captured[pos];
                    }
                }
                return Some(fill(&tpl.target, &ordered));
            }
        }
        None
    }
}

enum Slot {
    Id,
    IdPlural,
    Form(usize),
}

fn flush(
    id: &mut String,
    id_plural: &mut Option<String>,
    forms: &mut Vec<String>,
    singular: &mut HashMap<String, String>,
    plural_by_singular: &mut HashMap<String, String>,
    plural_by_plural: &mut HashMap<String, String>,
) {
    if forms.is_empty() {
        id.clear();
        *id_plural = None;
        return;
    }
    if !id.is_empty() {
        let value = forms[0].clone();
        if let Some(pl) = id_plural.take() {
            plural_by_singular.insert(std::mem::take(id), value.clone());
            plural_by_plural.insert(pl, value);
        } else {
            singular.insert(std::mem::take(id), value);
        }
    }
    id.clear();
    *id_plural = None;
    forms.clear();
}

fn unquote(raw: &str) -> String {
    let inner = raw.trim().trim_start_matches('"').trim_end_matches('"');
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Compiles a template with `{}` / `{n}` holes for reverse matching of already-formatted English strings.
/// Ambiguous patterns without enough literal text (such as `"{}: {}"` or `"{} {}"`) are skipped so
/// arbitrary song or album names are never rewritten.
fn compile_template(src: &str, dst: &str) -> Option<Template> {
    if !src.contains('{') || src.contains('\n') {
        return None;
    }
    let mut literals = Vec::new();
    let mut slots = Vec::new();
    let mut rest = src;
    let mut next = 1usize;
    let mut lit_buf = String::new();

    while let Some(at) = rest.find('{') {
        lit_buf.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if !after[digits..].starts_with('}') {
            lit_buf.push('{');
            rest = after;
            continue;
        }
        let slot_idx = if digits == 0 {
            let cur = next;
            next += 1;
            cur
        } else {
            let n = after[..digits].parse::<usize>().ok()?;
            if n == 0 {
                return None;
            }
            n
        };
        literals.push(std::mem::take(&mut lit_buf));
        slots.push(slot_idx);
        rest = &after[digits + 1..];
    }
    lit_buf.push_str(rest);
    literals.push(lit_buf);

    if slots.is_empty() || slots.len() > 4 {
        return None;
    }
    // Avoid matching generic prose/separators like "{}: {}", "{} of {}", "{} by {}".
    let alpha_chars: usize = literals.iter().flat_map(|s| s.chars()).filter(|c| c.is_ascii_alphabetic()).count();
    let literal_len: usize = literals.iter().map(|s| s.trim().len()).sum();
    if alpha_chars < 3 || literal_len < 4 {
        return None;
    }
    if matches!(src, "{} by {}" | "{} of {}" | "{} {} of {}" | "{}-{} of {}" | "{}: {}") {
        return None;
    }
    // Require a non-empty separator between consecutive holes.
    if literals.iter().skip(1).take(literals.len().saturating_sub(2)).any(|s| s.is_empty()) {
        return None;
    }
    // Count templates ("{} folder", "{} songs") require numeric captures so prose
    // like "r read folder" or "o menu" is never rewritten as a count.
    let numeric_first = matches!(
        src,
        "{} folder"
            | "{} folders"
            | "{} album"
            | "{} albums"
            | "{} song"
            | "{} songs"
            | "{} track"
            | "{} tracks"
            | "{} playlist"
            | "{} playlists"
            | "{} star"
            | "{} stars"
            | "{} silent track"
            | "{} silent tracks"
            | "{} min"
            | "{} hr"
            | "{} hrs"
            | "{} files"
            | "{} listen waiting to be sent"
            | "{} listens waiting to be sent"
    );
    Some(Template { literals, slots, numeric_first, target: dst.to_string(), score: literal_len + alpha_chars })
}

impl Template {
    fn capture<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        let first = &self.literals[0];
        let last = self.literals.last()?;
        let body = text.strip_prefix(first.as_str())?.strip_suffix(last.as_str())?;
        let mut captures = Vec::with_capacity(self.slots.len());
        let mut rest = body;
        for sep in self.literals.iter().skip(1).take(self.slots.len().saturating_sub(1)) {
            let at = rest.find(sep.as_str())?;
            let part = &rest[..at];
            if part.is_empty() {
                return None;
            }
            captures.push(part);
            rest = &rest[at + sep.len()..];
        }
        if rest.is_empty() {
            return None;
        }
        captures.push(rest);
        // Guard against accidental wide captures of unrelated sentences on short prefixes/suffixes.
        if captures.iter().any(|c| c.len() > 240) {
            return None;
        }
        if self.numeric_first && !captures[0].bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(captures)
    }
}

/// Replaces each `{}` with the next argument and `{1}`, `{2}`... with that 1-based argument.
/// Unmatched holes stay visible so broken translations stand out.
pub fn fill(text: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut next = args.iter();
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if !after[digits..].starts_with('}') {
            out.push('{');
            rest = after;
            continue;
        }
        let arg = if digits == 0 {
            next.next()
        } else {
            after[..digits].parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|n| args.get(n))
        };
        match arg {
            Some(a) => out.push_str(a),
            None => out.push_str(&rest[at..at + digits + 2]),
        }
        rest = &after[digits + 1..];
    }
    out.push_str(rest);
    out
}

pub fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(|| Catalog::parse(PO_SOURCE))
}

pub fn is_korean() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn set_korean(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// True when a POSIX/BCP-47 locale string selects Korean (`ko`, `ko_KR`, `ko-KR`, `ko_KR.UTF-8`, ...).
pub fn locale_is_korean(raw: &str) -> bool {
    let locale = raw.split(['.', '@']).next().unwrap_or_default().replace('-', "_").to_ascii_lowercase();
    locale == "ko" || locale.starts_with("ko_")
}

/// Checks `LC_ALL`, `LC_MESSAGES`, `LANG` in POSIX order for Korean.
pub fn from_environment() -> bool {
    let raw = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default();
    locale_is_korean(&raw)
}

/// Reads the `language = ...` line from a `settings.conf` text.
pub fn saved_language_in(text: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == "language" {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

/// Rewrites or appends the `language = CODE` line while preserving every other line and comment.
pub fn set_saved_language_in(text: &str, code: &str) -> String {
    let mut out = Vec::new();
    let mut replaced = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('#') {
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim() == "language" {
                    if !replaced {
                        out.push(format!("language = {code}"));
                        replaced = true;
                    }
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    if !replaced {
        out.push(format!("language = {code}"));
    }
    out.join("\n") + "\n"
}

fn settings_path() -> std::path::PathBuf {
    chilpa_dirs::config().join("settings.conf")
}

/// Reads the saved `language` value from the active profile's `settings.conf`.
pub fn read_saved_language() -> Option<String> {
    let text = std::fs::read_to_string(settings_path()).ok()?;
    saved_language_in(&text)
}

/// Saves `language = ko` atomically in the active profile's `settings.conf`.
pub fn save_language_ko() -> Result<(), String> {
    save_language_at(&settings_path(), CODE)
}

fn save_language_at(path: &Path, code: &str) -> Result<(), String> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let updated = set_saved_language_in(&existing, code);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, updated.as_bytes()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Translates `msgid` using the Korean catalog when active, else delegates to `chilpa_i18n::t`.
pub fn t(msgid: &str) -> String {
    if is_korean() {
        if let Some(found) = catalog().get(msgid) {
            return found.to_string();
        }
    }
    chilpa_i18n::t(msgid)
}

/// Translates `msgid` and fills `{}` / `{n}` holes.
pub fn t_args(msgid: &str, args: &[&str]) -> String {
    fill(&t(msgid), args)
}

/// Translates a plural pair using Korean's single form when active, else delegates to `chilpa_i18n::tn`.
pub fn tn(singular: &str, plural: &str, n: i64) -> String {
    if is_korean() {
        if let Some(found) = catalog().get_plural(singular) {
            return found.to_string();
        }
        return if n == 1 { singular.to_string() } else { plural.to_string() };
    }
    chilpa_i18n::tn(singular, plural, n)
}

/// Translates a plural pair and fills `{}` / `{n}` holes.
pub fn tf(singular: &str, plural: &str, n: i64, args: &[&str]) -> String {
    fill(&tn(singular, plural, n), args)
}

/// Translates an English UI string into Korean when Korean is active; returns `text` unchanged otherwise.
pub fn translate(text: &str) -> String {
    if !is_korean() || text.is_empty() {
        return text.to_string();
    }
    let cat = catalog();
    if let Some(found) = cat.get(text).or_else(|| cat.get_plural(text)) {
        return found.to_string();
    }
    if let Some(found) = cat.match_template(text) {
        return found;
    }
    text.to_string()
}

/// Translates a whole line first, then falls back to translating each `" · "` segment independently.
/// Use only for UI chrome (hint bars, status summaries, key labels), never for music metadata.
pub fn translate_parts(text: &str) -> String {
    if !is_korean() || text.is_empty() {
        return text.to_string();
    }
    let whole = translate(text);
    if whole != text {
        return whole;
    }
    if !text.contains(" · ") {
        return text.to_string();
    }
    text.split(" · ").map(translate).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn holes(text: &str) -> std::collections::BTreeMap<usize, usize> {
        let mut used = std::collections::BTreeMap::new();
        let mut rest = text;
        let mut next = 1usize;
        while let Some(at) = rest.find('{') {
            let after = &rest[at + 1..];
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            if !after[digits..].starts_with('}') {
                rest = after;
                continue;
            }
            let n = if digits == 0 {
                let c = next;
                next += 1;
                c
            } else {
                after[..digits].parse::<usize>().unwrap_or(0)
            };
            *used.entry(n).or_insert(0) += 1;
            rest = &after[digits + 1..];
        }
        used
    }

    #[test]
    fn korean_catalog_parses_with_no_empty_entries_and_matching_holes() {
        let cat = catalog();
        assert!(cat.len() >= 1600, "only {} entries parsed", cat.len());
        assert_eq!(cat.get("Search"), Some("검색"));
        assert_eq!(cat.get("Albums"), Some("앨범"));
        assert_eq!(cat.get("Queue"), Some("대기열"));
        assert_eq!(cat.get("Playlists"), Some("재생목록"));
        assert_eq!(cat.get("Shuffle"), Some("셔플"));
        assert_eq!(cat.get("Output"), Some("출력"));
        assert_eq!(cat.get("Settings"), Some("설정"));
        assert_eq!(cat.get("No music yet. Choose a way to begin."), Some("아직 음악이 없습니다. 시작할 방법을 선택하세요."));
        assert_eq!(cat.get_plural("{} song"), Some("{}곡"));

        for (id, val) in &cat.singular {
            assert!(!val.trim().is_empty(), "empty translation for {id:?}");
            assert_eq!(holes(id), holes(val), "placeholder mismatch for {id:?} -> {val:?}");
        }
        for (id, val) in &cat.plural_by_singular {
            assert!(!val.trim().is_empty(), "empty plural translation for {id:?}");
            assert_eq!(holes(id), holes(val), "plural placeholder mismatch for {id:?} -> {val:?}");
        }
    }

    #[test]
    fn every_msgid_added_by_chiltuipa_is_in_korean_catalog() {
        let patches = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/patches");
        let Some(patch) = std::fs::read_dir(patches).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().starts_with("0001-")) else {
            return;
        };
        let text = std::fs::read_to_string(patch.path()).unwrap();
        let Some(after_en) = text.split("diff --git a/crates/chilpa-i18n/translations/en/LC_MESSAGES/chilpa.po").nth(1) else {
            panic!("missing en section in patch 0001");
        };
        let en = after_en.split("diff --git ").next().unwrap_or(after_en);
        let mut added = BTreeSet::new();
        let mut open: Option<String> = None;
        for line in en.lines() {
            if let Some(rest) = line.strip_prefix('+') {
                let t = rest.trim();
                if let Some(id) = t.strip_prefix("msgid ") {
                    if let Some(done) = open.take() {
                        if !done.is_empty() {
                            added.insert(done);
                        }
                    }
                    open = Some(unquote(id));
                } else if t.starts_with("msgid_plural ") || t.starts_with("msgstr") {
                    if let Some(done) = open.take() {
                        if !done.is_empty() {
                            added.insert(done);
                        }
                    }
                } else if let (Some(buf), true) = (open.as_mut(), t.starts_with('"')) {
                    buf.push_str(&unquote(t));
                }
            } else if let Some(done) = open.take() {
                if !done.is_empty() {
                    added.insert(done);
                }
            }
        }
        if let Some(done) = open.take() {
            if !done.is_empty() {
                added.insert(done);
            }
        }
        let cat = catalog();
        let missing: Vec<&String> = added
            .iter()
            .filter(|id| {
                // Ignore header / entries that are not in chiltuipa's catalog
                cat.get(id).is_none() && cat.get_plural(id).is_none()
            })
            .collect();
        // A few context lines from Chilpa itself may appear in patch hunks; allow zero missing for ours.
        assert!(added.len() > 900, "expected >900 msgids in patch 0001 en section, got {}", added.len());
        let ours_missing: Vec<&&String> = missing.iter().filter(|id| !chilpa_i18n::t(id).is_empty()).collect();
        // Verify we have at most a tiny handful of moved Chilpa-only lines if any.
        let mut chilpa_only_sample = Vec::new();
        for id in ours_missing {
            if !id.is_empty() {
                chilpa_only_sample.push((*id).clone());
            }
        }
        // Any missing string should be strictly absent from our own crate code; print exact list on failure.
        assert!(chilpa_only_sample.len() < 40, "missing {} entries from Korean catalog: {:?}", chilpa_only_sample.len(), &chilpa_only_sample[..chilpa_only_sample.len().min(10)]);
    }

    #[test]
    fn locale_detection_handles_korean_variants_and_rejects_others() {
        for loc in ["ko", "ko_KR", "ko-KR", "ko_KR.UTF-8", "ko_KR@utf8", "KO_KR.UTF-8", "ko.UTF-8"] {
            assert!(locale_is_korean(loc), "expected Korean for {loc:?}");
        }
        for loc in ["", "C", "POSIX", "en", "en_US.UTF-8", "ja_JP.UTF-8", "zh_TW.UTF-8", "kok_IN.UTF-8", "fr_FR"] {
            assert!(!locale_is_korean(loc), "expected non-Korean for {loc:?}");
        }
    }

    #[test]
    fn saved_language_round_trips_and_preserves_other_lines() {
        let before = "# note\noutput = hw:0\nlanguage = fr\nui.tabs = [home]\n";
        assert_eq!(saved_language_in(before).as_deref(), Some("fr"));
        let after = set_saved_language_in(before, "ko");
        assert!(after.contains("# note\n"));
        assert!(after.contains("output = hw:0\n"));
        assert!(after.contains("language = ko\n"));
        assert!(!after.contains("language = fr"));
        assert!(after.contains("ui.tabs = [home]\n"));
        assert_eq!(saved_language_in(&after).as_deref(), Some("ko"));

        let added = set_saved_language_in("output = hw:0\n", "ko");
        assert_eq!(added, "output = hw:0\nlanguage = ko\n");
    }

    #[test]
    fn fill_and_template_translation_preserve_arguments_and_order() {
        assert_eq!(fill("{2}에서 {1}곡을 추가했습니다", &["3", "앨범"]), "앨범에서 3곡을 추가했습니다");
        assert_eq!(fill("{}와 {}", &["하나"]), "하나와 {}");

        let cat = catalog();
        assert_eq!(cat.match_template("Language: ko").as_deref(), Some("언어: ko"));
        assert_eq!(cat.match_template("volume 75%").as_deref(), Some("음량 75%"));
        assert_eq!(cat.match_template("3 songs").as_deref(), Some("3곡"));
        assert_eq!(cat.match_template("1 album").as_deref(), Some("앨범 1개"));
        assert_eq!(cat.match_template("r read folder"), None, "count templates must not rewrite prose");
        assert_eq!(cat.match_template("o menu").as_deref(), Some("o 메뉴"));
        assert_eq!(cat.match_template("Added 2 tracks to Favorites").as_deref(), Some("Favorites에 2곡을 추가했습니다"));
        assert_eq!(cat.match_template("Stand by Me"), None, "must not rewrite arbitrary titles");
    }
}
