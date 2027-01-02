//! The terminal's keys, as the facade reads them.
//!
//! `Chilpa::key_pressed_in` takes a key as Qt numbers it, its modifiers as
//! Qt's flags and the text it typed. These are the only numbers this crate
//! repeats from `hotkeys.rs`, which keeps them private; which key does what
//! stays there.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const ESCAPE: i32 = 0x0100_0000;
const TAB: i32 = 0x0100_0001;
const BACKTAB: i32 = 0x0100_0002;
const BACKSPACE: i32 = 0x0100_0003;
const RETURN: i32 = 0x0100_0004;
const DELETE: i32 = 0x0100_0007;
const LEFT: i32 = 0x0100_0012;
const UP: i32 = 0x0100_0013;
const RIGHT: i32 = 0x0100_0014;
const DOWN: i32 = 0x0100_0015;
const SHIFT: i32 = 0x0200_0000;
const CONTROL: i32 = 0x0400_0000;
const ALT: i32 = 0x0800_0000;
const META: i32 = 0x1000_0000;

/// A key press in the facade's terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QtKey {
    pub key: i32,
    pub modifiers: i32,
    pub text: String,
}

/// `None` for a key the facade has no name for (F1, a modifier alone).
pub fn to_qt(event: &KeyEvent) -> Option<QtKey> {
    let mut modifiers = 0;
    for (held, flag) in [
        (KeyModifiers::SHIFT, SHIFT),
        (KeyModifiers::CONTROL, CONTROL),
        (KeyModifiers::ALT, ALT),
        (KeyModifiers::SUPER | KeyModifiers::META, META),
    ] {
        if event.modifiers.intersects(held) {
            modifiers |= flag;
        }
    }
    let named = |key| Some(QtKey { key, modifiers, text: String::new() });
    match event.code {
        KeyCode::Esc => named(ESCAPE),
        KeyCode::Tab => named(TAB),
        KeyCode::BackTab => Some(QtKey { key: BACKTAB, modifiers: modifiers | SHIFT, text: String::new() }),
        KeyCode::Backspace => named(BACKSPACE),
        KeyCode::Enter => named(RETURN),
        KeyCode::Delete => named(DELETE),
        KeyCode::Left => named(LEFT),
        KeyCode::Up => named(UP),
        KeyCode::Right => named(RIGHT),
        KeyCode::Down => named(DOWN),
        KeyCode::Char(typed) => {
            // A terminal sends the letter Shift made and not always Shift.
            if typed.is_uppercase() {
                modifiers |= SHIFT;
            }
            let key = if typed.is_ascii() { i32::from(typed.to_ascii_uppercase() as u8) } else { 0 };
            Some(QtKey { key, modifiers, text: typed.to_string() })
        }
        _ => None,
    }
}

/// A terminal key written the same way `chilpa_api::hotkeys::shown` formats a
/// binding (for example `"Ctrl + ▲"`, `"Shift + K"`, `"M"`, `"+"`).
/// `None` for keys the facade's table has no name for.
pub fn shown(event: &KeyEvent) -> Option<String> {
    let ctrl = event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER | KeyModifiers::META);
    let alt = event.modifiers.contains(KeyModifiers::ALT);
    let shift = event.modifiers.contains(KeyModifiers::SHIFT)
        || event.code == KeyCode::BackTab
        || matches!(event.code, KeyCode::Char(c) if c.is_uppercase());
    let (key, keeps_shift) = match event.code {
        KeyCode::Left => ("◀".to_owned(), true),
        KeyCode::Right => ("▶".to_owned(), true),
        KeyCode::Up => ("▲".to_owned(), true),
        KeyCode::Down => ("▼".to_owned(), true),
        KeyCode::Esc => ("Esc".to_owned(), true),
        KeyCode::Enter => ("↵".to_owned(), true),
        KeyCode::Tab | KeyCode::BackTab => ("Tab".to_owned(), true),
        KeyCode::Backspace => ("⌫".to_owned(), true),
        KeyCode::Delete => ("Del".to_owned(), true),
        KeyCode::Char(' ') => ("Space".to_owned(), true),
        KeyCode::Char(c) if !c.is_control() => {
            if !c.is_alphanumeric() {
                (c.to_string(), false)
            } else if c.is_ascii_alphabetic() {
                (c.to_ascii_uppercase().to_string(), true)
            } else if c.is_ascii_digit() {
                (c.to_string(), true)
            } else {
                (c.to_uppercase().to_string(), false)
            }
        }
        _ => return None,
    };
    let mut parts = Vec::new();
    if ctrl { parts.push("Ctrl"); }
    if alt { parts.push("Alt"); }
    if shift && keeps_shift { parts.push("Shift"); }
    parts.push(&key);
    Some(parts.join(" + "))
}

/// The other key the same byte stands for. Without a keyboard protocol a
/// terminal sends one byte for Tab and Ctrl+I, so the one key arrives as the
/// other; it is only tried when the first one has no action.
pub fn same_byte(event: &KeyEvent) -> Option<KeyEvent> {
    let letter = match (event.code, event.modifiers.is_empty()) {
        (KeyCode::Tab, true) => 'i',
        (KeyCode::Enter, true) => 'm',
        (KeyCode::Backspace, true) => 'h',
        _ => return None,
    };
    Some(KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL))
}

/// The key as it is typed in a terminal. The facade writes a letter in capitals whatever the key
/// (Qt names the key, not the character): "M" is the letter key alone, which a terminal sends as "m",
/// and "Shift + M" is the capital.
pub fn typed(shown: &str) -> String {
    let letter = |text: &str| text.len() == 1 && text.chars().all(|c| c.is_ascii_uppercase());
    match shown.strip_prefix("Shift + ") {
        Some(key) if letter(key) => key.to_string(),
        None if letter(shown) => shown.to_ascii_lowercase(),
        _ => shown.to_string(),
    }
}

/// The key as the keys sheet writes it: the arrows and the signs for Enter and Backspace in words, so a
/// screen reader says "Ctrl + Right" and not a symbol's name (#103). `typed` stays the key itself.
pub fn spoken(shown: &str) -> String {
    let words = [("◀", crate::lang::t("Left")), ("▶", crate::lang::t("Right")), ("▲", crate::lang::t("Up")), ("▼", crate::lang::t("Down")), ("↵", crate::lang::t("Enter")), ("⌫", crate::lang::t("Backspace"))];
    let mut text = typed(shown);
    for (sign, word) in words {
        text = text.replace(sign, &word);
    }
    text
}

/// Whether a terminal without a keyboard protocol can send this shortcut at
/// all, written as the facade shows it ("Ctrl + ,"). The bytes for Ctrl and
/// a key exist only for letters and a few signs.
pub fn plain_terminal_sends(shown: &str) -> bool {
    let Some(key) = shown.strip_prefix("Ctrl + ") else { return true };
    let key = key.trim_start_matches("Shift + ").trim_start_matches("Alt + ");
    match key {
        "◀" | "▶" | "▲" | "▼" | "Del" | "Space" => true,
        "Tab" | "↵" | "⌫" | "Esc" => false,
        _ => {
            let mut signs = key.chars();
            let sign = signs.next().unwrap_or(' ');
            // Ctrl+Shift+letter is Ctrl+letter's byte.
            signs.next().is_none() && (sign.is_ascii_alphabetic() && !shown.contains("Shift") || "@[\\]^_".contains(sign))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode, modifiers: KeyModifiers) -> QtKey {
        to_qt(&KeyEvent::new(code, modifiers)).unwrap()
    }

    #[test]
    fn a_letter_is_shown_as_the_terminal_sends_it() {
        assert_eq!(typed("M"), "m");
        assert_eq!(typed("Shift + M"), "M");
        assert_eq!(typed("Ctrl + L"), "Ctrl + L");
        assert_eq!(typed("Shift + Tab"), "Shift + Tab");
        assert_eq!(typed("F1"), "F1");
        assert_eq!(typed("?"), "?");
        assert_eq!(spoken("Ctrl + ▶"), "Ctrl + Right");
        assert_eq!(spoken("Ctrl + Shift + ▲"), "Ctrl + Shift + Up");
        assert_eq!(spoken("↵"), "Enter");
        assert_eq!(spoken("M"), "m");
    }

    #[test]
    fn letters_signs_and_named_keys_arrive_as_qt_names_them() {
        assert_eq!(press(KeyCode::Char('j'), KeyModifiers::NONE), QtKey { key: 0x4a, modifiers: 0, text: "j".into() });
        assert_eq!(press(KeyCode::Char('G'), KeyModifiers::NONE).modifiers, SHIFT, "a capital is Shift even when nothing says so");
        assert_eq!(press(KeyCode::Char(':'), KeyModifiers::NONE), QtKey { key: 0x3a, modifiers: 0, text: ":".into() });
        assert_eq!(press(KeyCode::Char('d'), KeyModifiers::CONTROL).modifiers, CONTROL);
        assert_eq!(press(KeyCode::BackTab, KeyModifiers::NONE).modifiers, SHIFT);
        assert_eq!(press(KeyCode::Char('ñ'), KeyModifiers::NONE), QtKey { key: 0, modifiers: 0, text: "ñ".into() });
        assert!(to_qt(&KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE)).is_none());
    }

    #[test]
    fn shown_matches_facade_shortcut_format() {
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE)).as_deref(), Some("M"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char('K'), KeyModifiers::NONE)).as_deref(), Some("Shift + K"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char('K'), KeyModifiers::SHIFT)).as_deref(), Some("Shift + K"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char('k'), KeyModifiers::SHIFT)).as_deref(), Some("Shift + K"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL)).as_deref(), Some("Ctrl + ▲"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Down, KeyModifiers::CONTROL)).as_deref(), Some("Ctrl + ▼"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char('V'), KeyModifiers::CONTROL)).as_deref(), Some("Ctrl + Shift + V"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL)).as_deref(), Some("Ctrl + V"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char('+'), KeyModifiers::SHIFT)).as_deref(), Some("+"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)).as_deref(), Some("Space"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE)).as_deref(), Some("-"));
        assert_eq!(shown(&KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE)), None);
    }

    #[test]
    fn what_a_plain_terminal_cannot_send_is_known() {
        for sent in ["J", "Ctrl + D", "Ctrl + ▶", "Ctrl + Shift + ▶", "Alt + Shift + B", "gg"] {
            assert!(plain_terminal_sends(sent), "{sent}");
        }
        for lost in ["Ctrl + ,", "Ctrl + Tab", "Ctrl + Shift + Tab"] {
            assert!(!plain_terminal_sends(lost), "{lost}");
        }
    }
}
