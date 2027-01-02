//! Translation hook shared by chiltuipa and its companion crates.
//!
//! When chiltuipa activates a display language held outside `chilpa-i18n`
//! (such as Korean), it registers hooks here once so page and terminal crates
//! translate and measure text in that language without depending on the full
//! catalog. When no hook is registered or the hook returns `None`, calls fall
//! back to `chilpa_i18n`.

use std::sync::OnceLock;

/// Callbacks registered by the host program to supply an extra display catalog.
#[derive(Clone, Copy)]
pub struct Hooks {
    pub t: fn(&str) -> Option<String>,
    pub tn: fn(&str, &str, i64) -> Option<String>,
    pub text: fn(&str) -> String,
    pub parts: fn(&str) -> String,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

/// Registers the translation hooks once for the process.
pub fn register(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

/// Translates `msgid`, preferring the registered hook when active, else `chilpa_i18n::t`.
pub fn t(msgid: &str) -> String {
    if let Some(found) = HOOKS.get().and_then(|h| (h.t)(msgid)) {
        return found;
    }
    chilpa_i18n::t(msgid)
}

/// Translates `msgid` and fills `{}` / `{n}` placeholders.
pub fn t_args(msgid: &str, args: &[&str]) -> String {
    fill(&t(msgid), args)
}

/// Translates a singular/plural pair, preferring the registered hook when active.
pub fn tn(singular: &str, plural: &str, n: i64) -> String {
    if let Some(found) = HOOKS.get().and_then(|h| (h.tn)(singular, plural, n)) {
        return found;
    }
    chilpa_i18n::tn(singular, plural, n)
}

/// Translates a singular/plural pair and fills `{}` / `{n}` placeholders.
pub fn tf(singular: &str, plural: &str, n: i64, args: &[&str]) -> String {
    fill(&tn(singular, plural, n), args)
}

/// Translates already-built English UI text from `chilpa-api` when the hook is active.
pub fn translate(s: &str) -> String {
    match HOOKS.get() {
        Some(h) => (h.text)(s),
        None => s.to_string(),
    }
}

/// Translates a whole line or each `" · "` segment when the hook is active.
pub fn translate_parts(s: &str) -> String {
    match HOOKS.get() {
        Some(h) => (h.parts)(s),
        None => s.to_string(),
    }
}

/// Replaces `{}` in order and `{n}` by 1-based index; unmatched placeholders stay visible.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_replaces_positional_and_ordered_holes() {
        assert_eq!(fill("{} of {}", &["1", "4"]), "1 of 4");
        assert_eq!(fill("{2} then {1}", &["a", "b"]), "b then a");
        assert_eq!(fill("{} and {}", &["one"]), "one and {}");
    }

    #[test]
    fn defaults_fall_back_without_hooks() {
        assert_eq!(t("Untranslated sample"), "Untranslated sample");
        assert_eq!(translate("Plain text"), "Plain text");
        assert_eq!(translate_parts("One · Two"), "One · Two");
    }
}
