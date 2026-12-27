//! Keys typed while the terminal is being asked a question.
//!
//! `term::ask` reads the answers from the terminal by hand, and the user's
//! keys arrive on the same line. The bytes are split here: what the terminal
//! answered goes to be read as answers, everything else is kept and handed to
//! the event loop, in the order it was typed: keys as key events, a bracketed
//! paste as one paste.
//!
//! `events_from_bytes` is a second parser for keys, next to crossterm's, and
//! knows less: text, Enter, Tab, Backspace, Ctrl and Alt with a key, the
//! cursor keys, `CSI u` and bracketed paste. An unknown sequence is dropped
//! whole. A key sequence cut at the end of what was read is dropped too, and
//! its rest, which arrives later through crossterm, shows as stray keys; the
//! same holds for a paste whose end did not come before the deadline (what
//! came is delivered as a paste).

use crate::app::App;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::sync::Mutex;

/// What was typed: a key, or a bracketed paste as one piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Key(KeyEvent),
    Paste(String),
}

const START: &[u8] = b"\x1b[200~";
const END: &[u8] = b"\x1b[201~";
/// What may be waiting: whole units are dropped past either limit.
const MOST_KEYS: usize = 4096;
const MOST_PASTE: usize = 1 << 20;

static KEPT: Mutex<Vec<Typed>> = Mutex::new(Vec::new());

/// Keeps what was typed for `take`.
pub fn keep(typed: Vec<Typed>) {
    let Ok(mut kept) = KEPT.lock() else { return };
    for unit in typed {
        let (keys, paste) = kept.iter().fold((0, 0), |(k, p), t| match t {
            Typed::Key(_) => (k + 1, p),
            Typed::Paste(text) => (k, p + text.len()),
        });
        let fits = match &unit {
            Typed::Key(_) => keys < MOST_KEYS,
            Typed::Paste(text) => paste + text.len() <= MOST_PASTE,
        };
        if fits {
            kept.push(unit);
        }
    }
}

/// What was kept since the last call.
pub fn take() -> Vec<Typed> {
    KEPT.lock().map(|mut kept| std::mem::take(&mut *kept)).unwrap_or_default()
}

/// Gives the kept keys and pastes to the window, in order. True when there
/// was something, so that the window is drawn again.
pub fn replay(app: &mut App) -> bool {
    let typed = take();
    let any = !typed.is_empty();
    for unit in typed {
        if app.quit {
            break;
        }
        match unit {
            Typed::Key(key) => app.key(key),
            Typed::Paste(text) => app.paste(&text),
        }
    }
    any
}

fn find(bytes: &[u8], what: &[u8], from: usize) -> Option<usize> {
    bytes.get(from..)?.windows(what.len()).position(|w| w == what).map(|n| from + n)
}

/// Whether the bytes end inside a bracketed paste.
pub fn in_paste(said: &[u8]) -> bool {
    let mut i = 0;
    while let Some(start) = find(said, START, i) {
        match find(said, END, start + START.len()) {
            Some(end) => i = end + END.len(),
            None => return true,
        }
    }
    false
}

/// The end of the escape sequence that starts at `at`, or None when the bytes
/// stop inside it. Strings (DCS, OSC) are only the two shapes the terminal
/// answers with; any other ESC P or ESC ] is Alt and a key, and ESC ESC is a
/// lone Escape, so that a typed key cannot swallow what follows.
fn sequence_end(bytes: &[u8], at: usize) -> Option<usize> {
    match *bytes.get(at + 1)? {
        b'[' => {
            let mut j = at + 2;
            while let Some(&b) = bytes.get(j) {
                match b {
                    0x20..=0x3f => j += 1,
                    0x40..=0x7e => return Some(j + 1),
                    // Not a sequence after all: it ends where it broke.
                    _ => return Some(j),
                }
            }
            None
        }
        b'P' | b']' => {
            let shapes: &[&[u8]] = if bytes[at + 1] == b'P' { &[b">|"] } else { &[b"10;", b"11;"] };
            let head = &bytes[(at + 2).min(bytes.len())..];
            let like = |shape: &&&[u8]| { let seen = head.len().min(shape.len()); head[..seen] == shape[..seen] };
            let Some(shape) = shapes.iter().find(like) else { return Some(at + 2) };
            // A cut shape is still an answer in the making.
            let mut i = at + 2 + shape.len();
            while i < bytes.len() {
                match bytes[i] {
                    0x07 => return Some(i + 1),
                    0x1b if bytes.get(i + 1) == Some(&b'\\') => return Some(i + 2),
                    _ => i += 1,
                }
            }
            None
        }
        b'O' => (bytes.len() > at + 2).then_some(at + 3),
        0x1b => Some(at + 1),
        _ => Some(at + 2),
    }
}

/// Whether a whole escape sequence is one of the terminal's answers to the
/// questions of `term::ask`: name, text colour, background, size in pixels, size in cells
/// and Device Attributes.
fn is_answer(sequence: &[u8]) -> bool {
    match sequence {
        [0x1b, b'P', b'>', b'|', ..] => true,
        [0x1b, b']', b'1', b'0' | b'1', b';', ..] => true,
        [0x1b, b'[', b'?', .., b'c'] => true,
        [0x1b, b'[', b'4' | b'8', b';', rest @ .., b't'] => rest.iter().all(|b| b.is_ascii_digit() || *b == b';'),
        _ => false,
    }
}

/// Splits what was read into the terminal's answers and the rest. Both keep
/// their order. A bracketed paste is never looked into: it goes to the rest
/// whole, an answer in it is text. A cut answer stays with the answers, any
/// other sequence cut at the end with the rest.
pub fn split_answers(said: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let (mut answers, mut rest) = (Vec::new(), Vec::new());
    // Device Attributes is the last question: nothing cut after its reply is an answer.
    let mut last = false;
    let mut i = 0;
    while i < said.len() {
        if said[i] != 0x1b {
            rest.push(said[i]);
            i += 1;
        } else if said[i..].starts_with(START) {
            let end = find(said, END, i + START.len()).map_or(said.len(), |at| at + END.len());
            rest.extend_from_slice(&said[i..end]);
            i = end;
        } else {
            match sequence_end(said, i) {
                Some(end) if is_answer(&said[i..end]) => {
                    last |= said[i..end].starts_with(b"\x1b[?");
                    answers.extend_from_slice(&said[i..end]);
                    i = end;
                }
                Some(end) => {
                    rest.extend_from_slice(&said[i..end]);
                    i = end;
                }
                None => {
                    let tail = &said[i..];
                    let cut = !last && cut_answer(tail);
                    if cut { answers.extend_from_slice(tail) } else { rest.extend_from_slice(tail) }
                    break;
                }
            }
        }
    }
    (answers, rest)
}

/// What bytes a terminal sent for keys mean, in order. See the module text for
/// what is known.
pub fn events_from_bytes(bytes: &[u8]) -> Vec<Typed> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(START) {
            let from = i + START.len();
            let end = find(bytes, END, from);
            out.push(Typed::Paste(String::from_utf8_lossy(&bytes[from..end.unwrap_or(bytes.len())]).into_owned()));
            i = end.map_or(bytes.len(), |at| at + END.len());
            continue;
        }
        let (keys, used) = one_key(&bytes[i..]);
        out.extend(keys.into_iter().map(Typed::Key));
        i += used.max(1);
        if used == 0 {
            // Cut sequence at the end: nothing more can be told.
            break;
        }
    }
    out
}

/// The key of the first bytes and how many bytes it used; 0 used when a
/// sequence is cut.
fn one_key(bytes: &[u8]) -> (Vec<KeyEvent>, usize) {
    let key = |code, modifiers| vec![KeyEvent::new(code, modifiers)];
    let b = bytes[0];
    match b {
        0x1b if bytes.len() == 1 => (key(KeyCode::Esc, KeyModifiers::NONE), 1),
        0x1b => {
            let Some(end) = sequence_end(bytes, 0) else { return (Vec::new(), 0) };
            let sequence = &bytes[..end];
            let keys = match sequence {
                [0x1b] => key(KeyCode::Esc, KeyModifiers::NONE),
                [0x1b, b'[', body @ .., last] => csi_key(body, *last).into_iter().collect(),
                [0x1b, b'O', last] => csi_key(&[], *last).into_iter().collect(),
                [0x1b, b'P' | b']', b'>' | b'1', ..] if end > 3 => Vec::new(),
                [0x1b, other] => {
                    let (inner, _) = one_key(&[*other]);
                    inner.into_iter().map(|k| KeyEvent::new(k.code, k.modifiers | KeyModifiers::ALT)).collect()
                }
                _ => Vec::new(),
            };
            (keys, end)
        }
        b'\r' | b'\n' => (key(KeyCode::Enter, KeyModifiers::NONE), 1),
        b'\t' => (key(KeyCode::Tab, KeyModifiers::NONE), 1),
        0x7f | 0x08 => (key(KeyCode::Backspace, KeyModifiers::NONE), 1),
        0x00 => (key(KeyCode::Char(' '), KeyModifiers::CONTROL), 1),
        0x01..=0x1a => (key(KeyCode::Char((b + 0x60) as char), KeyModifiers::CONTROL), 1),
        0x1c..=0x1f => (Vec::new(), 1),
        _ => {
            let length = match b {
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf7 => 4,
                _ => 1,
            };
            match bytes.get(..length).and_then(|part| std::str::from_utf8(part).ok()).and_then(|text| text.chars().next()) {
                Some(c) => {
                    let shift = if c.is_uppercase() { KeyModifiers::SHIFT } else { KeyModifiers::NONE };
                    (key(KeyCode::Char(c), shift), length)
                }
                None => (Vec::new(), 1),
            }
        }
    }
}

/// Whether bytes cut at the end are the start of an answer.
fn cut_answer(tail: &[u8]) -> bool {
    let sizes: [&[u8]; 3] = [b"\x1b[?", b"\x1b[4;", b"\x1b[8;"];
    let strings: [&[u8]; 3] = [b"\x1bP>|", b"\x1b]10;", b"\x1b]11;"];
    sizes.iter().any(|s| tail.starts_with(s)) || strings.iter().any(|s| tail.starts_with(s) || (tail.len() >= 2 && s.starts_with(tail)))
}

fn csi_key(body: &[u8], last: u8) -> Option<KeyEvent> {
    let text = std::str::from_utf8(body).ok()?;
    let mut numbers = text.split(';').map(|part| part.parse::<u32>().ok());
    let first = numbers.next().flatten();
    let modifiers = numbers.next().flatten().map(|m| m.saturating_sub(1)).unwrap_or(0);
    let mut mods = KeyModifiers::NONE;
    if modifiers & 1 != 0 { mods |= KeyModifiers::SHIFT }
    if modifiers & 2 != 0 { mods |= KeyModifiers::ALT }
    if modifiers & 4 != 0 { mods |= KeyModifiers::CONTROL }
    let code = match last {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'Z' => return Some(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)),
        b'~' => match first? {
            1 | 7 => KeyCode::Home,
            2 => KeyCode::Insert,
            3 => KeyCode::Delete,
            4 | 8 => KeyCode::End,
            5 => KeyCode::PageUp,
            6 => KeyCode::PageDown,
            _ => return None,
        },
        b'u' => match first? {
            13 => KeyCode::Enter,
            9 => KeyCode::Tab,
            27 => KeyCode::Esc,
            127 => KeyCode::Backspace,
            c => KeyCode::Char(char::from_u32(c)?),
        },
        _ => return None,
    };
    Some(KeyEvent::new(code, mods))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &[u8] = b"\x1bP>|VTE(8401)\x1b\\\x1b]10;rgb:e0e0/e0e0/e0e0\x1b\\\x1b]11;rgb:1e1e/1e1e/2020\x1b\\\x1b[4;748;1100t\x1b[8;34;110t\x1b[?61;1;21;22;28c";

    fn chars(typed: &[Typed]) -> String {
        typed.iter().filter_map(|t| if let Typed::Key(KeyEvent { code: KeyCode::Char(c), .. }) = t { Some(*c) } else { None }).collect()
    }

    fn codes(typed: &[Typed]) -> Vec<KeyCode> {
        typed.iter().filter_map(|t| if let Typed::Key(k) = t { Some(k.code) } else { None }).collect()
    }

    #[test]
    fn keys_before_between_and_after_the_answer_are_kept_in_order() {
        let at = ANSWER.iter().position(|b| *b == b']').unwrap() - 1;
        let mut said = b"ab".to_vec();
        said.extend_from_slice(&ANSWER[..at]);
        said.extend_from_slice(b"cd");
        said.extend_from_slice(&ANSWER[at..]);
        said.extend_from_slice(b"ef");
        let (answers, rest) = split_answers(&said);
        assert_eq!((answers.as_slice(), rest.as_slice()), (ANSWER, &b"abcdef"[..]));
        assert_eq!(chars(&events_from_bytes(&rest)), "abcdef");
    }

    #[test]
    fn the_answer_alone_leaves_no_key() {
        let (answers, rest) = split_answers(ANSWER);
        assert_eq!((answers.as_slice(), rest.len()), (ANSWER, 0));
    }

    #[test]
    fn arrows_and_other_keys_typed_meanwhile_stay_whole() {
        let mut said = b"\x1b[A".to_vec();
        said.extend_from_slice(ANSWER);
        said.extend_from_slice(b"\x1b[5~\x1bOB\r");
        let (answers, rest) = split_answers(&said);
        assert_eq!(answers, ANSWER);
        assert_eq!(codes(&events_from_bytes(&rest)), [KeyCode::Up, KeyCode::PageUp, KeyCode::Down, KeyCode::Enter]);
    }

    #[test]
    fn a_lone_escape_before_the_reply_is_a_key_and_the_reply_is_whole() {
        let (answers, rest) = split_answers(b"\x1b\x1b[?61c");
        assert_eq!((answers.as_slice(), rest.as_slice()), (&b"\x1b[?61c"[..], &b"\x1b"[..]));
        assert_eq!(codes(&events_from_bytes(&rest)), [KeyCode::Esc]);
        assert_eq!(codes(&events_from_bytes(b"\x1b\x1bx")), [KeyCode::Esc, KeyCode::Char('x')]);
    }

    #[test]
    fn alt_p_and_alt_bracket_do_not_open_a_string() {
        let mut said = b"\x1b]\x1bPq".to_vec();
        said.extend_from_slice(ANSWER);
        said.extend_from_slice(b"zz");
        let (answers, rest) = split_answers(&said);
        assert_eq!(answers, ANSWER);
        assert_eq!(rest, b"\x1b]\x1bPqzz");
        let typed = events_from_bytes(&rest);
        assert_eq!(chars(&typed), "]Pqzz");
        assert!(typed.iter().take(2).all(|t| matches!(t, Typed::Key(k) if k.modifiers == KeyModifiers::ALT || k.modifiers == KeyModifiers::ALT | KeyModifiers::SHIFT)));
    }

    #[test]
    fn a_paste_is_one_unit_and_an_answer_inside_it_is_text() {
        let mut said = b"a\x1b[200~x\x1b[8;1000;1000t\r:y\x1b[201~b".to_vec();
        said.extend_from_slice(ANSWER);
        assert!(!in_paste(&said));
        let (answers, rest) = split_answers(&said);
        assert_eq!(answers, ANSWER);
        let typed = events_from_bytes(&rest);
        assert_eq!(typed.len(), 3);
        assert_eq!(typed[1], Typed::Paste("x\x1b[8;1000;1000t\r:y".into()));
        assert_eq!(chars(&typed), "ab");
    }

    #[test]
    fn an_open_paste_is_seen_and_kept_whole() {
        let said = b"\x1b[200~abc\x1b[?61c";
        assert!(in_paste(said));
        let (answers, rest) = split_answers(said);
        assert!(answers.is_empty());
        assert_eq!(events_from_bytes(&rest), [Typed::Paste("abc\x1b[?61c".into())]);
        assert!(!in_paste(b"\x1b[200~a\x1b[201~"));
    }

    #[test]
    fn a_sequence_cut_at_the_end_is_not_a_key_and_a_lone_escape_is() {
        assert_eq!(events_from_bytes(b"a\x1b[").len(), 1);
        assert_eq!(events_from_bytes(b"a\x1b[1;").len(), 1);
        assert_eq!(codes(&events_from_bytes(b"a\x1b"))[1], KeyCode::Esc);
        // A cut answer is still an answer, a cut key sequence stays with the keys.
        assert_eq!(split_answers(b"a\x1b[?61;1"), (b"\x1b[?61;1".to_vec(), b"a".to_vec()));
        assert_eq!(split_answers(b"a\x1b]11;rgb"), (b"\x1b]11;rgb".to_vec(), b"a".to_vec()));
        assert_eq!(split_answers(b"a\x1b[1;"), (Vec::new(), b"a\x1b[1;".to_vec()));
    }

    #[test]
    fn text_and_controls_are_read_as_keys() {
        let typed = events_from_bytes("é\x03\x1bx".as_bytes());
        let keys: Vec<(KeyCode, KeyModifiers)> = typed.iter().filter_map(|t| if let Typed::Key(k) = t { Some((k.code, k.modifiers)) } else { None }).collect();
        assert_eq!(keys[0].0, KeyCode::Char('é'));
        assert_eq!(keys[1], (KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(keys[2], (KeyCode::Char('x'), KeyModifiers::ALT));
    }
}
