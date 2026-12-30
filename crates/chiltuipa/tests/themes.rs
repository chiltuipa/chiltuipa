//! The themes (#25) on the test backend: what each puts on the cells, that the words on the screen are
//! the same in every theme, and the command.

mod common;

use chiltuipa::app::App;
use chiltuipa::cells::Depth;
use chiltuipa::ui::theme::{palette, palette_for, Theme, ALL};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, style::{Color, Modifier}};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn drawn(app: &mut App) -> ratatui::Terminal<TestBackend> {
    let mut screen = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    screen
}

#[test]
fn the_words_are_the_same_in_every_theme_and_the_cells_follow_the_theme() {
    let _turn = turn();
    let mut app = app(true, false);
    for theme in ALL {
        app.config.theme = Theme::Terminal;
        let plain = settle(&mut app, 80, 24);
        app.config.theme = theme;
        assert_eq!(settle(&mut app, 80, 24), plain, "{theme:?}: a state must not live in color alone");
        let screen = drawn(&mut app);
        let buffer = screen.backend().buffer();
        let cells: Vec<_> = buffer.content().iter().collect();
        let wide_tail = |i: usize| i > 0 && cells[i - 1].symbol().chars().next().is_some_and(|c| unicode_width::UnicodeWidthChar::width(c) == Some(2));
        match theme {
            Theme::Terminal => assert!(cells.iter().all(|c| c.bg == Color::Reset), "no background of its own"),
            Theme::None => assert!(cells.iter().all(|c| c.fg == Color::Reset && c.bg == Color::Reset), "no color at all"),
            _ => {
                let bare: Vec<_> = cells.iter().enumerate().filter(|(i, c)| c.bg == Color::Reset && !wide_tail(*i)).map(|(i, _)| (i % 80, i / 80)).collect();
                assert!(bare.is_empty(), "{theme:?} leaves {bare:?}");
            }
        }
        // The chosen row: reversed in the two themes without a palette, accent background under the
        // background color in the others. It is on some rows and not on all of them.
        let chosen = |c: &ratatui::buffer::Cell| match palette_for(theme, Some(Depth::True)) {
            None => c.modifier.contains(Modifier::REVERSED),
            Some(p) => c.bg == rgb(p.row) && c.fg == rgb(p.ink),
        };
        let rows_with = |want: bool| (0..24usize).filter(|y| cells[y * 80..y * 80 + 80].iter().any(|c| chosen(c) == want && !c.symbol().trim().is_empty())).count();
        assert!(rows_with(true) >= 1, "{theme:?}: no chosen row is marked");
        assert!(rows_with(false) > rows_with(true), "{theme:?}: other rows must not carry the mark");
        assert!(cells.iter().filter(|c| chosen(c)).all(|c| !c.symbol().is_empty()));
    }
}

#[test]
fn no_color_turns_every_theme_off() {
    let _turn = turn();
    let mut app = app(false, false);
    for theme in ALL {
        app.config.theme = theme;
        let screen = drawn(&mut app);
        assert!(screen.backend().buffer().content().iter().all(|c| c.fg == Color::Reset && c.bg == Color::Reset), "{theme:?}");
    }
}

#[test]
fn the_theme_command_sets_says_and_refuses() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, ":theme \u{7}pink\n");
    assert!(app.command.as_ref().is_some_and(|l| l.error.contains("Unknown theme pink") && !l.error.chars().any(char::is_control)), "{:?}", app.command.as_ref().map(|l| &l.error));
    press(&mut app, "\u{1b}:theme high-contrast\n");
    assert_eq!(app.config.theme, Theme::HighContrast);
    assert!(settle(&mut app, 80, 24).contains("Theme: high-contrast"));
    press(&mut app, ":theme pink\n");
    assert_eq!(app.config.theme, Theme::HighContrast, "a bad name changes nothing");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Unknown theme pink") && screen.contains("dark, light"), "{screen}");
    press(&mut app, "\u{1b}:theme\n");
    assert!(settle(&mut app, 80, 24).contains("Theme: high-contrast"));
}

fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::Rgb(r, g, b)
}

/// A success does not look like an error: red is for the player's error and the trouble of an output (#223).
#[test]
fn a_notice_is_plain_and_an_error_of_the_player_is_not() {
    let _turn = turn();
    let mut app = app(true, false);
    app.config.theme = Theme::Dark;
    let bad = rgb(palette(Theme::Dark).unwrap().bad);
    let text = rgb(palette(Theme::Dark).unwrap().text);
    // The colour of the first letter of the words on the screen.
    let colour = |app: &mut App, words: &str| {
        let mut screen = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        let cells = screen.backend().buffer().content();
        let rows: Vec<String> = cells.chunks(100).map(|row| row.iter().map(|c| c.symbol()).collect()).collect();
        let (y, row) = rows.iter().enumerate().find(|(_, row)| row.contains(words)).unwrap_or_else(|| panic!("no {words} in {rows:#?}"));
        cells[y * 100 + row[..row.find(words).unwrap()].chars().count()].fg
    };
    settle(&mut app, 100, 24);
    app.notice = "Added 1 track to Evening".into();
    assert_eq!(colour(&mut app, "Added 1 track"), text);
    app.outputs_trouble = "The device is gone".into();
    assert_eq!(colour(&mut app, "The device is gone"), bad);
    app.outputs_trouble.clear();
    app.now.error = "The song could not be played".into();
    assert_eq!(colour(&mut app, "The song could not be played"), bad);
}

/// The red theme (the look of 0.1.0): the chosen row is white on Chilpa's red, a failure is not red.
#[test]
fn the_red_theme_has_a_red_row_and_a_failure_of_another_tone() {
    let p = palette_for(Theme::Red, Some(Depth::True)).unwrap();
    assert_eq!((p.back, p.row, p.ink), ([0, 0, 0], [216, 50, 58], [255, 255, 255]));
    assert_ne!(p.bad, p.accent);
    assert_ne!(p.bad, p.changed);
    let cube = palette_for(Theme::Red, Some(Depth::Indexed)).unwrap();
    assert_ne!(cube.row, p.row, "256 colors use the nearest color of the cube that reaches the ratio");
    assert_eq!(Theme::parse("red"), Some(Theme::Red));
}

#[test]
fn chilpa_theme_and_named_chilpa_slug_work_via_command() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, ":theme chilpa\n");
    assert_eq!(app.config.theme, Theme::Chilpa);
    assert_eq!(app.config.chilpa_theme, "");
    assert!(settle(&mut app, 80, 24).contains("Theme: chilpa"));

    press(&mut app, "\u{1b}:theme nord\n");
    assert_eq!(app.config.theme, Theme::Chilpa);
    assert_eq!(app.config.chilpa_theme, "nord");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Theme: nord"), "{screen}");

    press(&mut app, "\u{1b}:theme dark\n");
    assert_eq!(app.config.theme, Theme::Dark);
    assert_eq!(app.config.chilpa_theme, "");
    assert!(settle(&mut app, 80, 24).contains("Theme: dark"));
}

#[test]
fn bundled_themes_and_reload_work() {
    let _turn = turn();
    let mut app = app(true, false);
    for slug in ["bunny", "ribbon", "turbo", "borland"] {
        press(&mut app, &format!("\u{1b}:theme {slug}\n"));
        assert_eq!(app.config.theme, Theme::Chilpa);
        assert_eq!(app.config.chilpa_theme, slug);
        assert!(chiltuipa::ui::theme_file::load_for_slug(slug).unwrap().is_some());
        assert!(settle(&mut app, 80, 24).contains(&format!("Theme: {slug}")));
    }
    press(&mut app, "\u{1b}:theme reload\n");
    assert_eq!(app.config.chilpa_theme, "borland");
    assert!(settle(&mut app, 80, 24).contains("Theme: borland"));
}
