//! A shortened command (#315): `:det` runs `:detach`, several that begin so are named and nothing runs, an
//! exact word wins, and a command that ends, replaces the music or toggles a stored thing is completed first and runs on the second Enter.

mod common;

use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn code(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn line(app: &mut chiltuipa::app::App, text: &str) {
    code(app, KeyCode::Char(':'));
    for c in text.chars() {
        code(app, KeyCode::Char(c));
    }
    code(app, KeyCode::Enter);
}

#[test]
fn a_short_word_runs_the_only_command_that_begins_so_and_the_notice_says_which() {
    let _turn = turn();
    for typed in ["det", "deta", "detac"] {
        let mut app = app(false, false);
        line(&mut app, typed);
        if chiltuipa::player::AVAILABLE {
            assert!(app.detach, "{typed} ran :detach");
            assert!(app.command.is_none(), "{typed}: the line is closed");
            assert_eq!(app.notice, ":detach", "{typed}: the notice says which one ran");
        } else {
            let line = app.command.as_ref().expect("the line stays open");
            assert!(!app.detach && !app.quit, "{typed}: window stays open and does not detach");
            assert_eq!(line.error, chiltuipa::player::unavailable(), "{typed}: says background play is unavailable");
        }
    }
    let mut app = app(false, false);
    line(&mut app, "detach");
    if chiltuipa::player::AVAILABLE {
        assert!(app.detach && app.notice.is_empty(), "the whole word runs as it always did");
    } else {
        let line = app.command.as_ref().expect("the line stays open");
        assert!(!app.detach && !app.quit, "window stays open and does not detach");
        assert_eq!(line.error, chiltuipa::player::unavailable(), "says background play is unavailable");
    }
}

#[test]
fn without_a_background_player_keep_playing_and_player_say_so() {
    if chiltuipa::player::AVAILABLE {
        assert_eq!(chiltuipa::player::keep_playing_unavailable(true, false), None);
        assert_eq!(chiltuipa::player::keep_playing_unavailable(true, true), None);
        return;
    }
    let expected = chiltuipa::player::unavailable();
    assert_eq!(chiltuipa::player::keep_playing_unavailable(true, false), Some(expected.clone()));
    assert_eq!(chiltuipa::player::keep_playing_unavailable(false, false), None);
    assert_eq!(chiltuipa::player::keep_playing_unavailable(true, true), None);

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_chiltuipa"))
        .arg("player")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("chiltuipa player runs");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn several_that_begin_so_are_named_nothing_runs_and_the_typed_text_stays() {
    let _turn = turn();
    let mut app = app(false, false);
    line(&mut app, "pl");
    let line = app.command.as_ref().expect("the line stays open");
    assert!(!app.detach && line.error.is_empty(), "no command ran and no error: {:?}", line.error);
    assert_eq!(line.text, "pl");
    assert!(line.hint.contains("plugins") && line.hint.contains("playlist"), "{:?}", line.hint);
    assert!(line.hint.contains(", "), "the names are told apart: {:?}", line.hint);
}

#[test]
fn an_exact_word_wins_over_a_longer_one() {
    let _turn = turn();
    let mut app = app(false, false);
    line(&mut app, "q");
    assert!(app.quit, ":q is :q though :quit and :qa begin with it");
}

#[test]
fn a_command_that_closes_something_is_completed_in_the_line_and_the_second_enter_runs_it() {
    let _turn = turn();
    let mut app = app(false, false);
    line(&mut app, "tabc");
    assert_eq!(app.command.as_ref().map(|l| l.text.as_str()), Some("tabclose"), "completed, not run");
    code(&mut app, KeyCode::Enter);
    assert!(app.command.is_none(), "the second Enter ran it");
    let mut app = common::app(false, false);
    line(&mut app, "qui");
    assert!(!app.quit, "a short :quit does not quit");
    assert_eq!(app.command.as_ref().map(|l| l.text.as_str()), Some("quit"));
    code(&mut app, KeyCode::Enter);
    assert!(app.quit);
}

/// What a short form may run at once: it ends nothing, replaces no music and changes no stored thing. A
/// command that is not here and not careful fails the test below until somebody decides which it is.
const HARMLESS: &[&str] = &["blacklist", "boss", "detach", "folders", "go", "headless", "help", "home", "intro", "language", "loop", "lyrics", "next", "outputs", "pause", "plugins", "prev", "queue", "radio", "servers", "settings"];

#[test]
fn every_short_form_of_a_real_command_is_careful_or_harmless_by_name() {
    use chiltuipa::app::short_command::{cautious, expand, Short};
    let _turn = turn();
    let mut app = app(false, false);
    code(&mut app, KeyCode::Char(':'));
    let choices = app.command.as_ref().expect("the line is open").choices.clone();
    let mut words: Vec<String> = Vec::new();
    for choice in &choices {
        let word = choice.split_whitespace().next().unwrap_or_default().trim_start_matches(':').to_string();
        if !word.is_empty() && !words.contains(&word) {
            words.push(word);
        }
    }
    assert!(words.len() > 40 && words.iter().any(|w| w == "detach") && words.iter().any(|w| w == "swarm"), "the list is the app's own: {words:?}");
    let mut undecided = Vec::new();
    for word in &words {
        // The shortest beginning of the word that is not a command itself and that no other command begins with.
        let short = (1..word.len()).filter(|&n| word.is_char_boundary(n)).map(|n| &word[..n]).find(|p| expand(p, &choices) == Short::One(word.clone()));
        let Some(short) = short else { continue };
        if !cautious(word) && !HARMLESS.contains(&word.as_str()) {
            undecided.push(format!("{word} (from :{short})"));
        }
    }
    assert!(undecided.is_empty(), "decide for each: careful (CAUTIOUS) or harmless (HARMLESS): {undecided:?}");
    for word in HARMLESS {
        assert!(!cautious(word), "{word} is on both lists");
        assert!(words.iter().any(|w| w == word), "{word} is no command any more");
    }
}

#[test]
fn a_short_word_does_not_start_or_replace_the_music_or_toggle_a_like() {
    let _turn = turn();
    for (typed, word) in [("sw", "swarm"), ("mi", "mix"), ("infi", "infinite"), ("li", "like")] {
        let mut app = app(false, false);
        line(&mut app, typed);
        assert_eq!(app.command.as_ref().map(|l| l.text.as_str()), Some(word), "{typed}: completed, not run");
    }
}

/// Chilpa 0.1.7 can go to the list the playing song came from; this window does not keep that place.
#[test]
fn a_place_that_is_not_here_is_not_offered_and_pushes_no_command_out() {
    let _turn = turn();
    let mut app = app(false, false);
    app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
    let all = app.command.as_ref().unwrap().choices.clone();
    assert!(all.iter().any(|c| c.trim() == "queue"), "{all:?}");
    for letter in "go ".chars() {
        app.key(KeyEvent::new(KeyCode::Char(letter), KeyModifiers::NONE));
    }
    let places = app.command.as_ref().unwrap().choices.clone();
    assert!(places.iter().any(|c| c == "go album") && places.iter().any(|c| c == "go settings"), "{places:?}");
    assert!(!all.iter().chain(&places).any(|c| c.trim() == "go source"), "{all:?} {places:?}");
}
