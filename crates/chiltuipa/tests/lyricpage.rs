//! The lyrics page over a real facade and library: `:lyrics` opens, follows the sung line of a
//! timed file, keeps the terminal cursor on it, changes with the track and stays quiet between
//! two lines.

mod common;

use chiltuipa::reader::{Reader, Wanted};
use common::{app, settle, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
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

/// Timed words for the first and third tracks, plus untimed words on Stones/1 Moss.
fn words(root: &Path) {
    let long = "long ".repeat(80);
    let lrc = format!("[00:00.00]First line\n[00:03.00]Second line\n[00:06.00]{WIDE}\n[00:09.00]{long}\n");
    std::fs::write(root.join("Anna Bell/Morning Field/1 Dew.lrc"), lrc).unwrap();
    let lark: String = (0..8).map(|i| format!("[00:{:02}.00]Lark line {}\n", i * 3, i + 1)).collect();
    std::fs::write(root.join("Anna Bell/Morning Field/3 Lark.lrc"), lark).unwrap();
    let moss: String = (1..=8).map(|i| format!("Plain line {i}\n")).collect();
    std::fs::write(root.join("夜の庭園/Stones/1 Moss.lrc"), moss).unwrap();
}

fn play(app: &mut chiltuipa::app::App, root: &Path, track: &str, title: &str) {
    // Built part by part: with "/" inside, Windows does not find the song in the library.
    let path = root.join("music").join("Anna Bell").join("Morning Field").join(format!("{track}.wav")).display().to_string();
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
    assert_eq!(app.notice, "Following paused; press f or :lyrics follow");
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
            ("Timing", "Paused; press f or :lyrics follow"),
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

    // Scroll down into the lyrics, then change to another timed song: it opens at the top (0), not in the middle.
    press(&mut app, "G");
    assert!(app.sheet.as_ref().unwrap().top > 0);
    play(&mut app, &root, "3 Lark", "Lark");
    wait(&mut app, "Lark lyrics show", |app| {
        app.sheet.as_ref().is_some_and(|s| s.lines.iter().any(|(_, t)| t == "Lark line 1"))
    });
    assert_eq!(app.sheet.as_ref().unwrap().top, 0, "a new song starts at the top, never at the last song's scroll");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));

    // Switching to a song without lyrics keeps ui.lyrics.follow off without offering follow.
    play(&mut app, &root, "2 Gate", "Gate");
    wait(&mut app, "the new track has no lyrics", |app| {
        app.sheet.as_ref().is_some_and(|s| s.lines.first().is_some_and(|(k, v)| k == "Lyrics" && v == "No lyrics"))
    });
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));
    assert!(!app.hints().contains("Follow lyrics"), "no follow hint on No lyrics: {}", app.hints());

    // Simulate a restart while ui.lyrics.follow is false: opening :lyrics shows how to follow again.
    drop(app);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let mut app = common::app(false, false);
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the second line is sung after restart", |app| app.lyric_at == 1);
    draw_at(&mut app, &mut term, 60, 9);
    app.tick();
    let sheet = app.sheet.as_ref().unwrap();
    assert_eq!(sheet.top, 0, "a new start with follow off stays at the top");
    assert_eq!(sheet.lines[1], ("Timing".to_string(), "Paused; press f or :lyrics follow".to_string()));
    assert!(app.hints().contains("Follow lyrics"), "hint offers follow after restart: {}", app.hints());

    // Pressing `f` follows the sung line again and saves ui.lyrics.follow = true.
    press(&mut app, "f");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("true"));
    assert_eq!(app.notice, "Follows the music");
    assert_eq!(app.sheet.as_ref().unwrap().top, 3, "f returns to the sung line");
    assert_eq!(app.sheet.as_ref().unwrap().lines[1], ("Timing".to_string(), "Follows the music".to_string()));

    // Scrolling by hand again and using `:lyrics follow` also resumes following.
    press(&mut app, "gg");
    assert_eq!(app.sheet.as_ref().unwrap().top, 0);
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));
    press(&mut app, ":lyrics follow\n");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("true"));
    assert_eq!(app.notice, "Follows the music");
    assert_eq!(app.sheet.as_ref().unwrap().top, 3, ":lyrics follow returns to the sung line");
}

#[test]
fn ui_lyrics_follow_is_written_only_when_it_changes() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    assert_eq!(app.api.preference("ui.lyrics.follow"), None);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the words show", |app| app.lyric_at >= 0);

    // Running `:lyrics follow` when already following does not write ui.lyrics.follow.
    press(&mut app, ":lyrics follow\n");
    assert_eq!(app.api.preference("ui.lyrics.follow"), None);

    // Holding down a scroll key pauses and announces once; repeats do not rewrite or re-announce.
    app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));
    assert_eq!(app.notice, "Following paused; press f or :lyrics follow");
    for _ in 0..4 {
        app.key(KeyEvent::new_with_kind(KeyCode::Down, KeyModifiers::NONE, KeyEventKind::Repeat));
        assert!(app.notice.is_empty(), "held scroll key does not re-announce: {}", app.notice);
    }

    // Holding down `f` resumes once; repeats do not re-trigger `lyrics_follow`.
    app.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("true"));
    assert_eq!(app.notice, "Follows the music");
    for _ in 0..4 {
        app.key(KeyEvent::new_with_kind(KeyCode::Char('f'), KeyModifiers::NONE, KeyEventKind::Repeat));
        assert!(app.notice.is_empty(), "held f does not re-announce: {}", app.notice);
    }
}

#[test]
fn untimed_lyrics_keep_scroll_across_resize_and_never_touch_follow() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    let path = root.join("music/夜の庭園/Stones/1 Moss.wav").display().to_string();
    app.api.play_list(&[path], false);
    wait(&mut app, "Moss plays", |app| app.now.playing && app.now.title == "Moss");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "untimed lyrics show", |app| {
        app.sheet.as_ref().is_some_and(|s| s.lines.iter().any(|(_, t)| t == "Plain line 1"))
    });
    let mut term = ratatui::Terminal::new(TestBackend::new(60, 9)).unwrap();
    draw_at(&mut app, &mut term, 60, 9);
    app.tick();
    assert!(!app.hints().contains("Follow lyrics"));
    assert_eq!(app.api.preference("ui.lyrics.follow"), None);

    press(&mut app, "G");
    let scrolled = app.sheet.as_ref().unwrap().top;
    assert!(scrolled > 0);
    assert_eq!(app.api.preference("ui.lyrics.follow"), None, "untimed scroll never writes ui.lyrics.follow");

    // Resizing width keeps the manual scroll position instead of snapping back to the top.
    draw_at(&mut app, &mut term, 40, 9);
    assert!(app.lyrics_tick());
    assert_eq!(app.sheet.as_ref().unwrap().top, scrolled);
    press(&mut app, "f");
    assert_eq!(app.sheet.as_ref().unwrap().top, scrolled);
    assert_eq!(app.api.preference("ui.lyrics.follow"), None);
}

#[test]
fn f_keeps_its_keymap_and_user_binding_when_lyrics_are_paused() {
    let turn = turn_with(words);
    let root = turn.clone();
    // Letters keymap: `f` is `playback.favorite` ("Like Track").
    let mut app = app(false, false);
    app.api.keys_command("keymap", "letters");
    play(&mut app, &root, "1 Dew", "Dew");
    let album_id = app.api.albums(10, 0)[0].id;
    let id = app.api.album_tracks(album_id)[0].id;
    assert!(!app.favorite(id));
    press(&mut app, ":lyrics\n");
    wait(&mut app, "lyrics show in letters keymap", |app| app.lyric_at >= 0);
    app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));
    assert!(!app.hints().contains("f Follow lyrics"), "letters keymap must not advertise f: {}", app.hints());
    assert!(app.hints().contains(":lyrics follow"), "letters keymap offers :lyrics follow: {}", app.hints());
    assert_eq!(app.sheet.as_ref().unwrap().lines[1].1, "Paused; run :lyrics follow");

    press(&mut app, "f");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"), "f did not steal Like Track");
    assert!(app.favorite(id), "f liked the playing track");
    press(&mut app, ":lyrics follow\n");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("true"));

    // Custom binding in `ui.keys.own`: `f` runs the user's action (`playback.toggle`).
    drop(app);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let mut api = chiltuipa::services::new_facade();
    api.remember_preference("ui.keys.keymap", "");
    api.remember_preference("ui.keys.own", r#"{"playback.toggle":"f"}"#);
    drop(api);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let mut app = common::app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "lyrics show with custom f", |app| app.lyric_at >= 0);
    press(&mut app, "j");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"));
    assert!(!app.hints().contains("f Follow lyrics"), "custom f must not advertise f: {}", app.hints());
    assert!(!app.now.paused);
    press(&mut app, "f");
    wait(&mut app, "f paused playback", |app| app.now.paused);
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"), "custom f kept its binding");

    // Vi keymap chord `5f` does not trigger follow mid-chord.
    drop(app);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let mut api = chiltuipa::services::new_facade();
    api.remember_preference("ui.keys.own", "{}");
    drop(api);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let mut app = common::app(false, false);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "lyrics show for chord test", |app| app.lyric_at >= 0);
    press(&mut app, "j");
    press(&mut app, "5f");
    assert_eq!(app.api.preference("ui.lyrics.follow").as_deref(), Some("false"), "5f chord did not follow");
}

#[test]
fn columns_follow_drawn_width_without_a_resize_event_and_when_growing() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    let mut term = ratatui::Terminal::new(TestBackend::new(40, 20)).unwrap();
    // No Event::Resize ever came; drawing at 40 columns sets App::columns before :lyrics opens.
    draw_at(&mut app, &mut term, 40, 20);
    assert_eq!(app.columns, 40);
    play(&mut app, &root, "1 Dew", "Dew");
    press(&mut app, ":lyrics\n");
    wait(&mut app, "words fitted on open without sheet draw", |app| {
        app.sheet.as_ref().is_some_and(|s| s.lines.iter().any(|(_, t)| t == WIDE_40))
    });
    // Close the sheet, grow the terminal without Event::Resize, and reopen :lyrics.
    press(&mut app, "\u{1b}");
    assert!(app.sheet.is_none());
    draw_at(&mut app, &mut term, 100, 20);
    assert_eq!(app.columns, 100);
    press(&mut app, ":lyrics\n");
    wait(&mut app, "words fitted to grown width", |app| {
        app.sheet.as_ref().is_some_and(|s| s.lines.iter().any(|(_, t)| t == WIDE_100))
    });
}

#[test]
fn screen_reader_speaks_the_pause_and_the_way_back() {
    let turn = turn_with(words);
    let root = turn.clone();
    let mut app = app(false, false);
    app.reader = Reader::new(Wanted::On);
    play(&mut app, &root, "1 Dew", "Dew");
    let mut term = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    draw_at(&mut app, &mut term, 100, 30);
    press(&mut app, ":lyrics\n");
    wait(&mut app, "the second line is sung in reader mode", |app| app.lyric_at == 1);
    app.tick();
    draw_at(&mut app, &mut term, 100, 30);

    let place_text = |app: &chiltuipa::app::App, term: &ratatui::Terminal<TestBackend>| {
        let screen = common::text(term.backend());
        let place = app.reader.place;
        screen.lines().skip(usize::from(place.y)).take(usize::from(place.height)).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
    };

    // Scrolling by hand says the pause and how to follow again, with the cursor on the sentence.
    press(&mut app, "j");
    draw_at(&mut app, &mut term, 100, 30);
    let said = place_text(&app, &term);
    assert!(said.contains("Following paused; press f or :lyrics follow"), "{said}");
    assert!(term.get_cursor_position().unwrap().y >= app.reader.place.y);

    // Another scroll does not repeat the pause sentence.
    press(&mut app, "j");
    draw_at(&mut app, &mut term, 100, 30);
    let next = place_text(&app, &term);
    assert!(!next.contains("Following paused"), "{next}");

    // Pressing `f` says that following resumed.
    press(&mut app, "f");
    draw_at(&mut app, &mut term, 100, 30);
    let resumed = place_text(&app, &term);
    assert!(resumed.contains("Follows the music"), "{resumed}");

    // Reopening after a restart with follow off also speaks the pause and how to follow again.
    press(&mut app, "j");
    drop(app);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let mut app = common::app(false, false);
    app.reader = Reader::new(Wanted::On);
    play(&mut app, &root, "1 Dew", "Dew");
    draw_at(&mut app, &mut term, 100, 30);
    press(&mut app, ":lyrics\n");
    wait(&mut app, "lyrics ready after restart", |app| {
        app.sheet.as_ref().is_some_and(|s| s.lines.iter().any(|(_, t)| t == "First line"))
    });
    draw_at(&mut app, &mut term, 100, 30);
    let reopened = place_text(&app, &term);
    assert!(reopened.contains("Following paused; press f or :lyrics follow"), "{reopened}");
}

#[cfg(unix)]
#[test]
fn remote_window_refuses_lyrics_and_follow_without_writing_preference() {
    use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_tui_player::{Config, Host};
    use chiltuipa::app::{App, Playback};
    use chiltuipa::player::{client::RemotePlayer, FacadeEngine};
    use std::os::unix::fs::PermissionsExt;

    struct Lock;
    impl HoldsProfileLock for Lock {}

    let turn = turn_with(words);
    let _root = turn.clone();
    let dir = std::env::temp_dir().join(format!("chiltuipa-lyrics-remote-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&dir), "test").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
    let host = Host::start(listener, || {
        let mut api = chiltuipa::services::new_facade();
        api.use_output("file:capture", false);
        FacadeEngine::new(api)
    }, Config::new("test", 9)).unwrap();
    let player = RemotePlayer::connect(&paths, "test", std::time::Duration::from_secs(10)).unwrap();
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    api.clear_queue();
    let mut app = App::with_playback(api, common::terminal(false, false), true, Playback::remote(player));
    settle(&mut app, 80, 24);

    press(&mut app, ":lyrics\n");
    assert!(app.sheet.is_none());
    assert!(app.notice.contains("background"), "{}", app.notice);

    press(&mut app, ":lyrics follow\n");
    assert!(app.sheet.is_none());
    assert_eq!(app.api.preference("ui.lyrics.follow"), None);
    assert!(app.command.as_ref().is_some_and(|c| c.error.contains("background")));

    host.handle().shutdown(false);
    let _ = host.wait();
    let _ = std::fs::remove_dir_all(&dir);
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
