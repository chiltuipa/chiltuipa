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
    let words = [("◀", chilpa_i18n::t("Left")), ("▶", chilpa_i18n::t("Right")), ("▲", chilpa_i18n::t("Up")), ("▼", chilpa_i18n::t("Down")), ("↵", chilpa_i18n::t("Enter")), ("⌫", chilpa_i18n::t("Backspace"))];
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
    fn what_a_plain_terminal_cannot_send_is_known() {
        for sent in ["J", "Ctrl + D", "Ctrl + ▶", "Ctrl + Shift + ▶", "Alt + Shift + B", "gg"] {
            assert!(plain_terminal_sends(sent), "{sent}");
        }
        for lost in ["Ctrl + ,", "Ctrl + Tab", "Ctrl + Shift + Tab"] {
            assert!(!plain_terminal_sends(lost), "{lost}");
        }
    }
}
