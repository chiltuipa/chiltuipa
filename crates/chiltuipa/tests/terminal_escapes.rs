//! Names, tags and titles are data, and data is not the terminal's to read as
//! commands. A library whose folders and tags hold escape sequences of every
//! kind is browsed and played in a pseudo-terminal, and the bytes the program
//! writes are parsed: only its own sequences may be in them.
#![cfg(unix)]

mod common;
mod pty;

use pty::{foreign, Profile, Run};
use std::sync::OnceLock;

/// Each carries a marker, PWNED and a number, to be found after what it tries.
fn hostile() -> Vec<String> {
    let mut all: Vec<String> = [
    "\x1b[2J\x1b[31mPWNED1",
    "\x1b]52;c;UFdORUQ=\x07PWNED2",
    "\u{9b}31mPWNED3",
    "\u{9d}52;c;UFdORUQ=\u{9c}PWNED4",
    "\u{202e}PWNED5\u{202c}",
    "PWNED6\0tail",
    "\x1b]0;PWNED7\x1b\\",
    "\x1b[21tPWNED8",
    "\x1bPPWNED9\x1b\\",
].iter().map(|text| text.to_string()).collect();
    all.push(format!("PWNED10 {}", ".".repeat(5000)));
    all
}

struct Seen {
    bytes: Vec<u8>,
    log: String,
    code: Option<i32>,
    restored: Result<(), String>,
}

/// One run for all the tests of this program.
fn seen() -> &'static Seen {
    static SEEN: OnceLock<Seen> = OnceLock::new();
    SEEN.get_or_init(|| {
        let hostile = hostile();
        let music = std::env::temp_dir().join(format!("chiltuipa-hostile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&music);
        for artist in 0..2 {
            // A name of a folder is at most 255 bytes.
            let short = |text: &str| text.chars().take(60).filter(|c| *c != '\0').collect::<String>();
            let folder = music.join(short(&hostile[artist])).join(short(&hostile[artist + 2]));
            std::fs::create_dir_all(&folder).unwrap();
            for n in 0..5 {
                let title = hostile[artist * 5 + n].as_str();
                let number = (n + 1).to_string();
                common::wav_as(&folder.join(format!("{number} {}.wav", short(title))), 3, 44_100, 16,
                    &[("TIT2", title), ("TPE1", &hostile[artist]), ("TPE2", &hostile[artist]), ("TALB", &hostile[artist + 2]), ("TYER", "2020"), ("TRCK", &number)]);
            }
        }
        let mut session = Run::new().window().profile(Profile::PLAIN).size(40, 160).args(&["--add", &music.display().to_string()]).start();
        session.wait_text("PWNED", 120);
        let wait = || session.drain();
        for key in ["\r", "\r", "j", "\r", "\x1b", "j", "\r", "\r", "?", "\x1b", "\x1b", "\x1b"] {
            session.send(key.as_bytes());
            wait();
        }
        // A paste into the command line, with its own hostile text.
        session.send(b":");
        wait();
        session.send(b"\x1b[200~\x1b[31mPWNED11\x1b]52;c;UFdORUQ=\x07\x1b[201~");
        wait();
        session.send(b"\x1b");
        wait();
        let status = session.quit();
        let restored = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| session.assert_restored())).map_err(|e| e.downcast_ref::<String>().cloned().unwrap_or_default());
        let seen = Seen { bytes: session.stream(), log: session.log(), code: status.code(), restored };
        let _ = std::fs::remove_dir_all(&music);
        seen
    })
}

fn text() -> String {
    String::from_utf8_lossy(&seen().bytes).into_owned()
}

#[test]
fn the_program_drew_the_names_and_ended_in_order() {
    let seen = seen();
    let text = text();
    let drawn = (1..=11).filter(|n| text.contains(&format!("PWNED{n}"))).count();
    assert!(drawn >= 4, "only {drawn} of the names were drawn:\n{}", text.escape_debug());
    assert_eq!(seen.code, Some(0), "{}", seen.log);
    assert!(!seen.log.contains("panicked"), "{}", seen.log);
    assert_eq!(seen.restored, Ok(()));
}

#[test]
fn escape_sequences_in_data_never_reach_the_terminal() {
    let text = text();
    let mut tried = hostile();
    tried.push("\x1b[31mPWNED11\x1b]52;c;UFdORUQ=\x07".into());
    for hostile in tried {
        // From the first control character up to its marker is what it tries.
        let at = hostile.find("PWNED").unwrap();
        if hostile[..at].chars().any(|c| c.is_control()) {
            let tries = &hostile[..at + "PWNED".len()];
            assert!(!text.contains(tries), "{tries:?} reached the terminal:\n{}", text.escape_debug());
        }
    }
    assert!(!text.contains("\x1b]52"), "OSC 52 (clipboard) reached the terminal");
    assert!(!text.contains("\x1b]0;PWNED") && !text.contains("\x1b]2;PWNED"), "a title was set from data");
    assert!(!text.contains("\x1b[21t") && !text.contains("\x1b[20t"), "a title report was asked for by data");
    assert!(!text.contains("\x1bPPWNED"), "a device control string from data");
}

#[test]
fn only_the_programs_own_sequences_are_written() {
    let others = foreign(&seen().bytes);
    assert!(others.is_empty(), "sequences that are not the program's own: {others:?}");
}

#[test]
fn c1_controls_in_data_never_reach_the_terminal() {
    let text = text();
    let found: Vec<char> = text.chars().filter(|c| ('\u{80}'..='\u{9f}').contains(c)).collect();
    assert!(found.is_empty(), "C1 controls written: {found:?}");
}

#[test]
fn nul_in_data_never_reaches_the_terminal() {
    assert!(!seen().bytes.contains(&0), "a NUL byte was written");
}

#[test]
fn bidi_overrides_in_data_never_reach_the_terminal() {
    let text = text();
    let found: Vec<char> = text.chars().filter(|c| ('\u{202a}'..='\u{202e}').contains(c) || ('\u{2066}'..='\u{2069}').contains(c)).collect();
    assert!(found.is_empty(), "bidirectional controls written: {found:?}");
}

#[test]
fn a_very_long_name_does_not_run_past_the_line() {
    let text = text();
    assert!(text.contains("PWNED10"), "the long name was not drawn");
    let run = text.split(|c: char| c != '.').map(str::len).max().unwrap_or(0);
    assert!(run <= 160, "{run} dots in one piece");
}
