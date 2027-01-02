//! Hangul wide-character alignment at 80 columns: delete confirmation,
//! now playing (title, artist, album), notice, and key help stay within the
//! window width with no split wide cells.

mod common;

use chiltuipa::app::App;
use chilpa_chiltuipa_playlists::Confirm;
use common::{app, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, buffer::Buffer, Terminal};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

fn draw_buffer(app: &mut App, width: u16, height: u16) -> Buffer {
    let mut screen = Terminal::new(TestBackend::new(width, height)).unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        app.tick();
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        if !app.busy() {
            break;
        }
        assert!(Instant::now() < until, "still busy");
        std::thread::sleep(Duration::from_millis(10));
    }
    screen.backend().buffer().clone()
}

/// Draws immediately without calling `app.tick()`, so tests can populate `app.now`
/// directly (as `tests/big_radio.rs` does).
fn draw_now(app: &mut App, width: u16, height: u16) -> Buffer {
    let mut screen = Terminal::new(TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    screen.backend().buffer().clone()
}

fn assert_buffer_aligned(buffer: &Buffer, what: &str) -> String {
    let (width, height) = (buffer.area.width, buffer.area.height);
    let mut out = String::new();
    for y in 0..height {
        let mut x = 0u16;
        while x < width {
            let sym = buffer[(x, y)].symbol();
            let w = sym.width();
            if w > 1 {
                assert!(
                    x + (w as u16) <= width,
                    "{what}: wide glyph {sym:?} (width {w}) at ({x}, {y}) overflows width {width}"
                );
                for offset in 1..(w as u16) {
                    let cont = buffer[(x + offset, y)].symbol();
                    assert_eq!(
                        cont, " ",
                        "{what}: expected placeholder space after wide glyph {sym:?} at ({x}, {y}), got {cont:?}"
                    );
                }
                out.push_str(sym);
                x += w as u16;
            } else {
                out.push_str(sym);
                x += 1;
            }
        }
        assert_eq!(x, width, "{what}: row {y} ended at column {x}, expected {width}");
        out.push('\n');
    }
    out
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

#[test]
fn hangul_delete_confirm_keeps_answer_and_fits_80_columns() {
    let _dir = turn();
    let mut app = app(false, false);
    app.confirm = Some(Confirm {
        id: 1,
        name: "아주긴한국어재생목록이름가나다라마바사아자차카타파하가나다라마바사아자차카타파하".into(),
        origin: String::new(),
        smart: false,
    });
    let buffer = draw_buffer(&mut app, 80, 24);
    let screen = assert_buffer_aligned(&buffer, "hangul delete confirm");
    assert!(screen.contains("y deletes, n keeps it"), "answer prompt must stay intact: {screen}");
}

#[test]
fn hangul_help_sheet_and_now_playing_stay_within_80_columns() {
    let _dir = turn();
    let mut app = app(false, false);
    // Let initial background work settle before setting `app.now` directly.
    let _ = draw_buffer(&mut app, 80, 24);

    app.now.playing = true;
    app.now.path = "/music/hangul-track.flac".into();
    app.now.title = "밤하늘의별빛처럼빛나는아주긴한국어노래제목".into();
    app.now.artist = "서울음악가와친구들오케스트라".into();
    app.now.album = "가을밤의선율과기억그리고희망".into();
    app.notice = "검색 결과를 불러왔습니다: 가나다라마바사아자차카타파하가나다라마바사아자차카타파하".into();
    let main_buffer = draw_now(&mut app, 80, 24);
    let main_screen = assert_buffer_aligned(&main_buffer, "hangul now playing and notice");
    let player_line = main_screen
        .lines()
        .find(|line| line.contains("밤하늘의별빛처럼"))
        .expect("player bar must draw the Hangul title start");
    assert!(
        player_line.contains('…'),
        "artist/album text must be cut with '…' at 80 columns: {player_line:?}"
    );
    assert!(
        player_line.contains("서울음악가"),
        "start of Hangul artist must be drawn beside title: {player_line:?}"
    );
    assert!(main_screen.contains("검색 결과를"), "Hangul notice rendered: {main_screen}");

    press(&mut app, "?");
    assert!(app.sheet.is_some(), "? opens the help sheet");
    let help_buffer = draw_now(&mut app, 80, 24);
    assert_buffer_aligned(&help_buffer, "hangul help sheet");
}

#[test]
fn hangul_plural_rule_is_single_form() {
    let rule = chilpa_i18n::PluralRule::for_language("ko");
    assert_eq!(rule, chilpa_i18n::PluralRule::Single);
    assert_eq!(rule.count(), 1);
    for n in [0, 1, 2, 10, 100] {
        assert_eq!(rule.index(n), 0, "Korean uses a single plural form for n={n}");
    }
}

#[test]
fn korean_ui_help_and_tabs_stay_aligned_at_80_columns() {
    let _dir = turn();
    chiltuipa::services::set_language_override("ko");
    let mut app = app(false, false);

    let main_buffer = draw_buffer(&mut app, 80, 24);
    let main_screen = assert_buffer_aligned(&main_buffer, "korean home screen");
    assert!(main_screen.contains("홈"), "Korean Home tab expected: {main_screen}");
    assert!(main_screen.contains("앨범"), "Korean Albums tab expected: {main_screen}");
    assert!(main_screen.contains("아티스트"), "Korean Artists tab expected: {main_screen}");
    assert!(main_screen.contains("트랙"), "Korean Tracks tab expected: {main_screen}");
    assert!(main_screen.contains("단축키"), "Korean key help hint expected: {main_screen}");

    press(&mut app, "?");
    assert!(app.sheet.is_some(), "? opens the Korean help sheet");
    let help_buffer = draw_now(&mut app, 80, 24);
    let help_screen = assert_buffer_aligned(&help_buffer, "korean help sheet");
    assert!(help_screen.contains("단축키"), "Korean help title expected: {help_screen}");

    chiltuipa::services::clear_language_override();
}
