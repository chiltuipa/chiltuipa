//! The lyrics page over a real facade and library: `:lyrics` opens, follows the sung line of a
//! timed file, keeps the terminal cursor on it, changes with the track and stays quiet between
//! two lines.

mod common;

use common::{app, settle, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

fn press(app: &mut chiltuipa::app::App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

const WIDE: &str = "夜の庭園の石の上で月を見る夜の庭園の石の上で月を見る夜の庭園の石の上で月を見る";

/// Timed words for the first track: 3 seconds a line, one wide and one very long.
fn words(root: &Path) {
    let long = "long ".repeat(80);
    let lrc = format!("[00:00.00]First line\n[00:03.00]Second line\n[00:06.00]{WIDE}\n[00:09.00]{long}\n");
    std::fs::write(root.join("Anna Bell/Morning Field/1 Dew.lrc"), lrc).unwrap();
}

fn play(app: &mut chiltuipa::app::App, root: &Path, track: &str, title: &str) {
    let path = root.join(format!("music/Anna Bell/Morning Field/{track}.wav")).display().to_string();
    app.api.play_list(&[path], false);
    wait(app, "the track plays", |app| app.now.playing && app.now.title == title);
}

#[test]
fn lyrics_page_opens_with_nothing_playing_and_closes_with_escape() {
    let _turn = turn_with(words);
    let mut app = app(false, false);
    press(&mut app, ":lyrics\n");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Lyrics") && screen.contains("Nothing is playing"), "{screen}");
    press(&mut app, "\u{1b}");
    let screen = settle(&mut app, 100, 30);
    assert!(!screen.contains("Nothing is playing"), "{screen}");
    assert!(app.sheet.is_none());
}

#[test]
fn asking_for_other_lyrics_with_none_shown_says_so() {
    let _turn = turn_with(words);
    let mut app = app(false, false);
    press(&mut app, ":lyrics reject\n");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("no other lyrics"), "{screen}");
}

#[test]
fn the_sung_line_is_marked_scrolled_to_and_holds_the_cursor() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the second line is sung", |app| app.lyric_at == 1);
    // A short screen: the page has to scroll to keep the sung line in view.
    let mut term = ratatui::Terminal::new(TestBackend::new(60, 9)).unwrap();
    term.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    app.tick();
    term.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let screen = common::text(term.backend());
    let sheet = app.sheet.as_ref().unwrap();
    let rows: Vec<&(String, String)> = sheet.lines.iter().filter(|(k, _)| k.contains(':') || k.starts_with('>')).collect();
    assert_eq!(rows[0], &("00:00".to_string(), "First line".to_string()));
    assert_eq!(rows[1], &("> 00:03".to_string(), "Second line".to_string()));
    assert!(screen.contains("> 00:03") && screen.contains("Second line"), "{screen}");
    let at = screen.lines().position(|l| l.contains("> 00:03")).unwrap() as u16;
    let cursor = term.get_cursor_position().unwrap();
    assert_eq!(cursor.y, at, "the cursor is on the sung line:\n{screen}");
    // Later the next line is the sung one; the old mark is gone.
    wait(&mut app, "the third line is sung", |app| app.lyric_at == 2);
    app.tick();
    let sheet = app.sheet.as_ref().unwrap();
    assert_eq!(sheet.lines.iter().filter(|(k, _)| k.starts_with('>')).count(), 1);
    assert!(sheet.lines.iter().any(|(k, _)| k == "> 00:06"));
}

#[test]
fn wide_and_long_lines_fit_the_screen() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the last line is sung", |app| app.lyric_at == 3);
    let screen = settle(&mut app, 60, 20);
    assert!(screen.contains("> 00:09"), "{screen}");
    // The page asks the real terminal how wide it is; a test on Windows has one, of any width.
    let columns = if cfg!(windows) { crossterm::terminal::size().map_or(60, |(w, _)| usize::from(w)).max(60) } else { 60 };
    for (key, said) in &app.sheet.as_ref().unwrap().lines {
        assert!(key.width() + said.width() <= columns, "{key} {said}");
    }
    assert!(app.sheet.as_ref().unwrap().lines.iter().any(|(_, s)| s.contains('夜')));
}

#[test]
fn nothing_is_redrawn_between_two_lines() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the second line is sung", |app| app.lyric_at == 1);
    app.lyrics_tick();
    for _ in 0..5 {
        assert!(!app.lyrics_tick(), "the page changed without a new line");
    }
}

#[test]
fn a_track_without_words_is_quiet_and_says_so() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    play(&mut app, &root, "2 Gate", "Gate");
    press(&mut app, ":lyrics\n");
    // While the search runs the page may change once; then identical answers change nothing.
    let mut quiet = 0;
    for _ in 0..400 {
        if app.lyrics_tick() { quiet = 0 } else { quiet += 1 }
        app.tick();
        if quiet >= 5 { break; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(quiet >= 5, "the page keeps changing: {:?}", app.sheet.as_ref().map(|s| &s.lines));
    assert!(!app.lyrics_tick());
}

#[test]
fn changing_the_track_changes_the_page() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the first words show", |app| app.sheet.as_ref().is_some_and(|s| s.lines.iter().any(|(_, t)| t == "First line")));
    play(&mut app, &root, "2 Gate", "Gate");
    wait(&mut app, "the words of the old track go", |app| app.sheet.as_ref().is_some_and(|s| s.lines.iter().all(|(_, t)| t != "First line")));
    assert!(app.sheet.as_ref().unwrap().lines.iter().all(|(k, _)| !k.starts_with('>')));
}
