//! The lyrics page over a real facade and library: `:lyrics` opens, follows the sung line of a
//! timed file, keeps the terminal cursor on it, changes with the track and stays quiet between
//! two lines.

mod common;

use common::{app, settle, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::path::Path;

fn press(app: &mut chiltuipa::app::App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn draw_at(app: &mut chiltuipa::app::App, term: &mut ratatui::Terminal<TestBackend>, width: u16, height: u16) -> String {
    term.backend_mut().resize(width, height);
    term.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    common::text(term.backend())
}

fn rows_of(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect()
}

const WIDE: &str = "夜の庭園の石の上で月を見る夜の庭園の石の上で月を見る夜の庭園の石の上で月を見る";
// Fitted to room = columns - (columns / 4 + 8): 67 (100 cols), 52 (80 cols), 37 (60 cols), 22 (40 cols).
const WIDE_100: &str = "夜の庭園の石の上で月を見る夜の庭園の石の上で月を見る夜の庭園の石の…";
const WIDE_80: &str = "夜の庭園の石の上で月を見る夜の庭園の石の上で月を見…";
const WIDE_60: &str = "夜の庭園の石の上で月を見る夜の庭園の…";
const WIDE_40: &str = "夜の庭園の石の上で月…";
const LONG_100: &str = "long long long long long long long long long long long long long l…";
const LONG_80: &str = "long long long long long long long long long long l…";
const LONG_60: &str = "long long long long long long long l…";
const LONG_40: &str = "long long long long l…";
const NOTE_60: &str = "This program does not ask Chilpa's l…";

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
    draw_at(&mut app, &mut term, 60, 9);
    app.tick();
    let screen = draw_at(&mut app, &mut term, 60, 9);
    let sheet = app.sheet.as_ref().unwrap();
    assert_eq!(
        sheet.lines,
        rows_of(&[
            ("Source", "file"),
            ("Timing", "Follows the music"),
            ("00:00", "First line"),
            ("> 00:03", "Second line"),
            ("00:06", WIDE_60),
            ("00:09", LONG_60),
        ])
    );
    assert!(screen.contains("> 00:03") && screen.contains("Second line"), "{screen}");
    let at = screen.lines().position(|l| l.contains("> 00:03")).unwrap() as u16;
    let cursor = term.get_cursor_position().unwrap();
    assert_eq!(cursor.y, at, "the cursor is on the sung line:\n{screen}");
    // Later the next line is the sung one; the old mark is gone.
    wait(&mut app, "the third line is sung", |app| app.lyric_at == 2);
    app.tick();
    let sheet = app.sheet.as_ref().unwrap();
    assert_eq!(
        sheet.lines,
        rows_of(&[
            ("Source", "file"),
            ("Timing", "Follows the music"),
            ("00:00", "First line"),
            ("00:03", "Second line"),
            ("> 00:06", WIDE_60),
            ("00:09", LONG_60),
        ])
    );
}

#[test]
fn wide_and_long_lines_fit_the_screen() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the last line is sung", |app| app.lyric_at == 3);
    let mut term = ratatui::Terminal::new(TestBackend::new(60, 20)).unwrap();
    draw_at(&mut app, &mut term, 60, 20);
    app.tick();
    let screen = draw_at(&mut app, &mut term, 60, 20);
    assert!(screen.contains("> 00:09"), "{screen}");
    assert_eq!(
        app.sheet.as_ref().unwrap().lines,
        rows_of(&[
            ("Source", "file"),
            ("Timing", "Follows the music"),
            ("00:00", "First line"),
            ("00:03", "Second line"),
            ("00:06", WIDE_60),
            ("> 00:09", LONG_60),
        ])
    );
}

#[test]
fn changing_only_the_width_refits_the_rows() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the words show", |app| app.lyric_at >= 0);
    let mut term = ratatui::Terminal::new(TestBackend::new(80, 20)).unwrap();
    draw_at(&mut app, &mut term, 80, 20);
    app.tick();
    let at = app.lyric_at;
    let key = |i: i32, when: &str| if at == i { format!("> {when}") } else { when.to_string() };
    let expected = |wide: &str, long: &str| {
        vec![
            ("Source".to_string(), "file".to_string()),
            ("Timing".to_string(), "Follows the music".to_string()),
            (key(0, "00:00"), "First line".to_string()),
            (key(1, "00:03"), "Second line".to_string()),
            (key(2, "00:06"), wide.to_string()),
            (key(3, "00:09"), long.to_string()),
        ]
    };
    assert_eq!(app.sheet.as_ref().unwrap().lines, expected(WIDE_80, LONG_80));
    assert!(!app.lyrics_tick(), "no redraw when the width stays the same");

    // Narrow only the width; height stays 20.
    draw_at(&mut app, &mut term, 40, 20);
    assert!(app.lyrics_tick(), "narrowing only the width rebuilds the rows");
    assert_eq!(app.sheet.as_ref().unwrap().lines, expected(WIDE_40, LONG_40));
    assert!(!app.lyrics_tick(), "no redraw once re-fitted");

    // Widen only the width; height stays 20, and the lines grow back out.
    draw_at(&mut app, &mut term, 100, 20);
    assert!(app.lyrics_tick(), "widening only the width rebuilds the rows");
    assert_eq!(app.sheet.as_ref().unwrap().lines, expected(WIDE_100, LONG_100));
    assert!(!app.lyrics_tick(), "no redraw once re-fitted");
}

#[test]
fn manual_scrolling_keeps_place_until_follow_is_asked() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the second line is sung", |app| app.lyric_at == 1);
    let mut term = ratatui::Terminal::new(TestBackend::new(60, 9)).unwrap();
    draw_at(&mut app, &mut term, 60, 9);
    app.tick();
    draw_at(&mut app, &mut term, 60, 9);
    assert_eq!(app.sheet.as_ref().unwrap().top, 3, "following starts on the sung line");

    // Scroll to the top by hand: following turns off (matching desktop Chilpa's ui.lyrics.follow).
    press(&mut app, "gg");
    assert_eq!(app.sheet.as_ref().unwrap().top, 0);
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));
    assert!(app.hints().contains("Follow lyrics"), "hint offers follow: {}", app.hints());

    // Advancing to the next sung line updates the mark without moving the scroll position.
    wait(&mut app, "the third line is sung", |app| app.lyric_at == 2);
    app.tick();
    draw_at(&mut app, &mut term, 60, 9);
    let sheet = app.sheet.as_ref().unwrap();
    assert_eq!(sheet.top, 0, "manual scroll stays put across a line change");
    assert_eq!(
        sheet.lines,
        rows_of(&[
            ("Source", "file"),
            ("Timing", "Follows the music"),
            ("00:00", "First line"),
            ("00:03", "Second line"),
            ("> 00:06", WIDE_60),
            ("00:09", LONG_60),
        ])
    );

    // Resizing only the width re-fits rows while still keeping the scrolled place.
    draw_at(&mut app, &mut term, 40, 9);
    assert!(app.lyrics_tick());
    let sheet = app.sheet.as_ref().unwrap();
    assert_eq!(sheet.top, 0, "manual scroll stays put across a width resize");
    assert_eq!(sheet.lines[4].1, WIDE_40);

    // Switching songs keeps ui.lyrics.follow off, as desktop Chilpa does.
    play(&mut app, &root, "2 Gate", "Gate");
    wait(&mut app, "the new track has no lyrics", |app| {
        app.sheet.as_ref().is_some_and(|s| s.lines.first().is_some_and(|(k, v)| k == "Lyrics" && v == "No lyrics"))
    });
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));

    // Play the timed song again: still unfollowed until asked.
    play(&mut app, &root, "1 Dew", "Dew");
    wait(&mut app, "the second line is sung again", |app| app.lyric_at == 1);
    draw_at(&mut app, &mut term, 60, 9);
    app.tick();
    assert_eq!(app.sheet.as_ref().unwrap().top, 0, "a new song keeps follow off");

    // Pressing `f` follows the sung line again and saves ui.lyrics.follow = true.
    press(&mut app, "f");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("true"));
    assert_eq!(app.sheet.as_ref().unwrap().top, 3, "f returns to the sung line");

    // Scrolling by hand again and using `:lyrics follow` also resumes following.
    press(&mut app, "gg");
    assert_eq!(app.sheet.as_ref().unwrap().top, 0);
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));
    press(&mut app, ":lyrics follow\n");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("true"));
    assert_eq!(app.sheet.as_ref().unwrap().top, 3, ":lyrics follow returns to the sung line");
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
    let mut term = ratatui::Terminal::new(TestBackend::new(60, 20)).unwrap();
    wait(&mut app, "the first words show", |app| app.lyric_at >= 0 && app.sheet.as_ref().is_some_and(|s| s.lines.iter().any(|(_, t)| t == "First line")));
    draw_at(&mut app, &mut term, 60, 20);
    app.tick();
    let at = app.lyric_at;
    let key = |i: i32, when: &str| if at == i { format!("> {when}") } else { when.to_string() };
    assert_eq!(
        app.sheet.as_ref().unwrap().lines,
        vec![
            ("Source".to_string(), "file".to_string()),
            ("Timing".to_string(), "Follows the music".to_string()),
            (key(0, "00:00"), "First line".to_string()),
            (key(1, "00:03"), "Second line".to_string()),
            (key(2, "00:06"), WIDE_60.to_string()),
            (key(3, "00:09"), LONG_60.to_string()),
        ]
    );
    play(&mut app, &root, "2 Gate", "Gate");
    wait(&mut app, "the words of the old track go", |app| {
        app.sheet.as_ref().is_some_and(|s| s.lines.first().is_some_and(|(k, v)| k == "Lyrics" && v == "No lyrics"))
    });
    draw_at(&mut app, &mut term, 60, 20);
    app.tick();
    assert_eq!(
        app.sheet.as_ref().unwrap().lines,
        rows_of(&[
            ("Lyrics", "No lyrics"),
            ("Notice", NOTE_60),
        ])
    );
}
