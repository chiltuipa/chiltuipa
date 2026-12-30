//! The home page as shelves of covers, on ratatui's test backend with covers drawn in characters:
//! what it shows at two sizes, how the cursor moves between tiles and shelves, the key that
//! changes the view and that the choice is kept in the program's own config, and that the screen
//! reader mode shows the lines.

mod common;

use chiltuipa::app::{App, Item, Rows};
use chiltuipa::reader::{Reader, Wanted};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn shelves() -> App {
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), "ui.home.discover = off\n").unwrap();
    app(true, true)
}

/// Two shelves of the two records (a heading, then the records), the second in the other order.
fn two_shelves(app: &mut App) {
    let Rows::Mixed(items) = &app.page().rows else { panic!("no rows") };
    let records: Vec<Item> = items.iter().filter(|i| matches!(i, Item::Album(_))).cloned().collect();
    assert_eq!(records.len(), 2);
    let rows = [Item::Heading("First shelf".into()), records[0].clone(), records[1].clone(), Item::Heading("Second shelf".into()), records[1].clone(), records[0].clone()];
    app.page().rows = Rows::Mixed(rows.to_vec());
    app.page().cursor = 1;
}

fn title_of(app: &mut App) -> String {
    let at = app.page().cursor;
    match app.item(at) {
        Some(Item::Album(album)) => album.title,
        _ => panic!("the cursor is not on a record"),
    }
}

#[test]
fn shelves_show_headings_and_titles_at_two_sizes() {
    let _turn = turn();
    for (width, height) in [(80, 24), (120, 40)] {
        let mut app = shelves();
        let screen = settle(&mut app, width, height);
        for word in ["Recently added", "Morning", "Stones", "Anna Bell"] {
            assert!(screen.contains(word), "{word:?} is not on {width}x{height}\n{screen}");
        }
        assert!(screen.contains("▸Morning"), "the cursor tile has a marker\n{screen}");
        // A record is not a line with its year any more: that is in the one line for the tile under the cursor.
        assert_eq!(screen.matches("2020").count(), 1, "{screen}");
    }
}

#[test]
fn the_keys_move_along_a_shelf_and_down_to_the_same_column() {
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 80, 24);
    two_shelves(&mut app);
    settle(&mut app, 80, 24);
    assert_eq!(title_of(&mut app), "Morning Field");
    press(&mut app, "l");
    assert_eq!(app.page().cursor, 2, "the next record of the shelf");
    press(&mut app, "l");
    assert_eq!(app.page().cursor, 2, "the end of a shelf stays");
    press(&mut app, "j");
    assert_eq!(app.page().cursor, 5, "the same column of the next shelf");
    press(&mut app, "k");
    assert_eq!(app.page().cursor, 2);
    press(&mut app, "h");
    assert_eq!(app.page().cursor, 1);
    app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.page().cursor, 4, "Tab: the first tile of the next shelf");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("Second shelf") && screen.contains("▸Stones"), "{screen}");
}

#[test]
fn v_switches_to_lines_and_the_choice_is_kept_after_a_restart() {
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 80, 24);
    press(&mut app, "v");
    assert_eq!(app.notice, "Home: lines");
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("2020"), "lines show the year of a record:\n{screen}");
    let own = std::fs::read_to_string(chiltuipa::config::Config::path().unwrap()).unwrap();
    assert!(own.lines().any(|l| l == "ui.home.view = lines"), "{own}");
    drop(app);
    let mut app = common::app(true, true);
    let screen = settle(&mut app, 80, 24);
    assert!(screen.contains("2020") && !screen.contains("▸"), "the lines again after a restart:\n{screen}");
    press(&mut app, "v");
    assert_eq!(app.notice, "Home: shelves");
    assert!(settle(&mut app, 80, 24).contains("▸Morning"));
}

#[test]
fn the_screen_reader_mode_shows_the_lines_and_says_so() {
    let _turn = turn();
    let mut app = shelves();
    app.reader = Reader::new(Wanted::On);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("2020") && !screen.contains("▸"), "{screen}");
    press(&mut app, "v");
    assert_eq!(app.notice, "Home: lines");
    let own = std::fs::read_to_string(chiltuipa::config::Config::path().unwrap()).unwrap_or_default();
    assert!(!own.contains("ui.home.view = columns"), "the choice is not changed in the screen reader mode: {own}");
}

#[test]
fn a_click_on_a_tile_puts_the_cursor_there_and_the_wheel_moves_along_and_between_shelves() {
    use crossterm::event::{MouseEvent, MouseEventKind};
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 80, 24);
    two_shelves(&mut app);
    settle(&mut app, 80, 24);
    let mouse = |kind, column, row, modifiers| MouseEvent { kind, column, row, modifiers };
    // The body starts under the tab line: heading, then tiles 11 columns wide.
    app.mouse(mouse(MouseEventKind::Down(crossterm::event::MouseButton::Left), 13, 4, KeyModifiers::NONE));
    assert_eq!(app.page().cursor, 2, "the second tile of the first shelf");
    app.mouse(mouse(MouseEventKind::ScrollLeft, 13, 4, KeyModifiers::NONE));
    assert_eq!(app.page().cursor, 1);
    app.mouse(mouse(MouseEventKind::ScrollDown, 13, 4, KeyModifiers::SHIFT));
    assert_eq!(app.page().cursor, 2, "Shift and the wheel go along the shelf");
    app.mouse(mouse(MouseEventKind::ScrollDown, 13, 4, KeyModifiers::NONE));
    app.wheel();
    assert_eq!(app.page().cursor, 5, "the wheel goes a shelf down");
}

/// One shelf of `n` records (the first one over and over, with a long title when `long`).
fn one_shelf(app: &mut App, n: usize, long: bool) {
    let Rows::Mixed(items) = &app.page().rows else { panic!("no rows") };
    let Some(Item::Album(first)) = items.iter().find(|i| matches!(i, Item::Album(_))).cloned() else { panic!("no record") };
    let mut album = first;
    if long {
        album.title = "A record with a very long title".into();
        album.artist = "An artist with a very long name".into();
    }
    let mut rows = vec![Item::Heading("Long shelf".into())];
    rows.extend(std::iter::repeat_n(Item::Album(album), n));
    app.page().rows = Rows::Mixed(rows);
    app.page().cursor = 1;
}

fn line_of<'a>(screen: &'a str, word: &str) -> (usize, &'a str) {
    screen.lines().enumerate().find(|(_, l)| l.contains(word)).unwrap_or_else(|| panic!("{word:?} is not on\n{screen}"))
}

fn cells(line: &str) -> Vec<char> {
    line.chars().collect()
}

#[test]
fn the_heading_says_where_the_window_of_a_long_shelf_is() {
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 80, 24);
    one_shelf(&mut app, 24, false);
    let screen = settle(&mut app, 80, 24); // 7 tiles across
    let (_, heading) = line_of(&screen, "Long shelf");
    assert!(heading.trim_end().ends_with("1-7 of 24 ›"), "more on the right only: {heading:?}");
    assert!(!heading.contains('‹'), "{heading:?}");
    press(&mut app, "llllllll"); // the ninth tile: the window follows by one tile
    let screen = settle(&mut app, 80, 24);
    let (_, heading) = line_of(&screen, "Long shelf");
    assert!(heading.trim_end().ends_with("‹ 3-9 of 24 ›"), "{heading:?}");
    app.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
    let screen = settle(&mut app, 80, 24);
    let (_, heading) = line_of(&screen, "Long shelf");
    assert!(heading.trim_end().ends_with("‹ 18-24 of 24"), "more on the left only: {heading:?}");
    // A shelf that is whole says nothing.
    one_shelf(&mut app, 3, false);
    let screen = settle(&mut app, 80, 24);
    let (_, heading) = line_of(&screen, "Long shelf");
    assert!(!heading.contains(" of ") && !heading.contains('‹') && !heading.contains('›'), "{heading:?}");
}

#[test]
fn the_covers_follow_their_heading_and_the_text_stops_short_of_the_next_tile() {
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 120, 40);
    two_shelves(&mut app);
    app.page().cursor = 4;
    let screen = settle(&mut app, 120, 40);
    let lines: Vec<&str> = screen.lines().collect();
    let (at, _) = line_of(&screen, "First shelf");
    assert_eq!(at, 1, "{screen}");
    assert!(!lines[at + 1].trim().is_empty(), "the covers follow at once: {:?}", lines[at + 1]);
    // A short title takes one line and the artist is right under it.
    one_shelf(&mut app, 5, false);
    let screen = settle(&mut app, 120, 40);
    let (first, _) = line_of(&screen, "▸Morning");
    assert!(screen.lines().nth(first + 1).expect("a line").contains("Anna"), "{screen}");
    // The line at the bottom brings what the tile does not show, and the keys name all four directions.
    let (_, note) = line_of(&screen, "2020 ·");
    assert!(note.contains("song") && !note.contains("Morning") && !note.contains("Anna"), "{note:?}");
    assert!(screen.contains("←→↑↓ hjkl move"), "{screen}");
    // A title that does not fit goes on in a second line, the artist stands under it, cut; the last column of the gap stays blank.
    one_shelf(&mut app, 5, true);
    let screen = settle(&mut app, 120, 40);
    let tile = app.shelf.tile.expect("shelves");
    assert_eq!(tile.text, 3, "room for two title lines: {tile:?}");
    let (step, left) = (usize::from(tile.width()), usize::from(tile.left));
    let (first, title) = line_of(&screen, "A record with");
    assert!(title.contains("▸A record with"), "{title:?}");
    let rest = cells(screen.lines().nth(first + 1).expect("a second line"));
    assert!(rest[left..left + step].iter().collect::<String>().starts_with("very long"), "{rest:?}");
    assert!(screen.contains("An artist with a very long name · 2020 ·"), "the artist was cut, so the line has it whole\n{screen}");
    let artist = cells(screen.lines().nth(first + 2).expect("a third line"));
    assert_eq!(artist[left + step - 2], '…', "{artist:?}");
    assert_eq!(artist[left + step - 1], ' ', "a blank column before the next tile: {artist:?}");
}

#[test]
fn a_record_without_a_title_or_a_cover_says_so_and_wide_letters_stay_in_their_tile() {
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 129, 29);
    one_shelf(&mut app, 3, false);
    let Rows::Mixed(rows) = &mut app.page().rows else { panic!("no rows") };
    let mut change = |at: usize, title: &str, artist: &str, cover: &str| {
        let Item::Album(album) = &mut rows[at] else { panic!("no record") };
        (album.title, album.artist, album.artwork_path) = (title.into(), artist.into(), cover.into());
    };
    change(1, "", "", "");
    change(2, "海辺の静かな午後と長い散歩", "架空の四重奏団", "/nowhere/cover.jpg");
    let screen = settle(&mut app, 129, 29);
    assert!(screen.contains("Unknown album") && screen.contains("Unknown artist"), "{screen}");
    assert!(screen.contains("┌─") && screen.contains("─┘") && screen.contains("海"), "{screen}");
    let tile = app.shelf.tile.expect("shelves");
    let mut test = ratatui::Terminal::new(ratatui::backend::TestBackend::new(129, 29)).unwrap();
    test.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    // The column before the next tile is blank in both text lines, though the letters are two cells wide.
    let (x, y) = (tile.left + 2 * tile.width() - 1, 1 + 1 + tile.cover_rows);
    for line in 0..tile.text {
        assert_eq!(test.backend().buffer()[(x, y + line)].symbol(), " ", "{screen}");
    }
}

#[test]
fn the_cursor_tile_has_a_bar_at_either_side_of_its_cover_without_colour() {
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 120, 40);
    one_shelf(&mut app, 5, false);
    for n in 0..2usize {
        let rows: Vec<Vec<char>> = settle(&mut app, 120, 40).lines().map(cells).collect();
        let tile = app.shelf.tile.expect("shelves");
        let (left, step, cover) = (usize::from(tile.left), usize::from(tile.width()), usize::from(tile.cover_cols));
        for (row, cells) in rows.iter().enumerate().skip(2).take(usize::from(tile.cover_rows)) {
            let at = left + n * step;
            assert_eq!((cells[at - 1], cells[at + cover]), ('▐', '▌'), "tile {n}, row {row}");
            let bars = (0..5).filter(|k| *k != n).filter(|k| cells[left + k * step + cover] == '▌' && *k + 1 != n).count();
            assert_eq!(bars, 0, "no other tile has one, row {row}");
        }
        let under = &rows[2 + usize::from(tile.cover_rows)];
        assert_ne!(under[left + n * step + cover], '▌', "the bars are as high as the cover");
        assert_eq!(under[left + n * step - 1], '▸');
        press(&mut app, "l");
    }
}

/// `n` shelves of the two records, each under its heading.
fn shelves_of(app: &mut App, n: usize) {
    let Rows::Mixed(items) = &app.page().rows else { panic!("no rows") };
    let records: Vec<Item> = items.iter().filter(|i| matches!(i, Item::Album(_))).cloned().collect();
    let rows: Vec<Item> = (1..=n).flat_map(|k| std::iter::once(Item::Heading(format!("Shelf {k}"))).chain(records.iter().cloned())).collect();
    app.page().rows = Rows::Mixed(rows);
}

#[test]
fn the_line_of_the_chosen_tile_has_a_row_of_its_own_at_every_height() {
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 80, 24);
    let mut drawn = 0;
    // Cells of the test terminal, of a common kitty font and of a tall and a small one: they decide the size of the covers.
    let cells = [(10u16, 20u16), (9, 21), (13, 30), (8, 16)];
    for (cell, shelves) in cells.into_iter().flat_map(|cell| (1..=3usize).map(move |n| (cell, n))) {
        app.gallery.renew(chiltuipa::art::Kind::Cells { shapes: chiltuipa::cells::Shapes::Octants, depth: chiltuipa::cells::Depth::True, cell });
        shelves_of(&mut app, shelves);
        for (width, height) in [80u16, 129, 160].into_iter().flat_map(|w| (20..=60u16).map(move |h| (w, h))) {
            // The cursor on the first tile of each shelf: the lowest one is where the line was seen over a label.
            for shelf in 0..shelves {
                app.page().cursor = 1 + shelf * 3;
                let screen = settle(&mut app, width, height);
                let Some(tile) = app.shelf.tile else { continue };
                drawn += 1;
                let at = format!("{width}x{height}, cell {cell:?}, {shelves} shelves, cursor on shelf {}", shelf + 1);
                let (area, line) = (app.shelf.area, app.shelf.area.bottom());
                for p in app.shelf.placed.iter().filter(|p| !p.heading) {
                    let labels = p.lines.saturating_sub(tile.cover_rows).min(tile.text);
                    assert!(labels == 0 || area.y + p.y + tile.cover_rows + labels <= line, "{at}: a label of row {} reaches the line\n{screen}", p.row);
                    assert!(area.y + p.y + p.lines <= line, "{at}: tile {p:?} reaches the line\n{screen}");
                }
                let said = screen.lines().nth(usize::from(line)).unwrap_or_default();
                assert!(said.contains("2020 · 3 songs") || said.contains("2023 · 3 songs"), "{at}: {said:?}\n{screen}");
            }
        }
    }
    assert!(drawn > 1200, "the shelves were drawn at most heights: {drawn}");
}

#[test]
fn the_lists_of_the_week_are_a_shelf_and_open_as_chilpas_own_list() {
    let _turn = turn();
    let mut app = shelves();
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains("Playlists of the week"), "{screen}");
    let Rows::Mixed(items) = &app.page().rows else { panic!("no rows") };
    let first = items.iter().position(|i| matches!(i, Item::Weekly { .. })).expect("a list of the week");
    let Item::Weekly { id, name, .. } = items[first].clone() else { unreachable!() };
    assert!(id < 0, "Chilpa's ids of these lists are below zero");
    app.page().cursor = first;
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains(&name), "the list is in view with the cursor on it: {name}\n{screen}");
    press(&mut app, "\n");
    let opened = settle(&mut app, 120, 40);
    assert!(opened.contains("Anna Bell"), "the songs of the list\n{opened}");
    let Rows::Mixed(songs) = &app.page().rows else { panic!("no rows") };
    assert!(!songs.is_empty() && songs.iter().all(|i| matches!(i, Item::Track { .. })));
}

#[test]
fn the_terminal_cursor_is_hidden_on_shelves() {
    let _turn = turn();
    let mut app = shelves();
    settle(&mut app, 120, 40);
    assert!(app.shelf.tile.is_some(), "drawn as shelves");
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    assert!(!screen.backend().cursor_visible(), "the terminal cursor is hidden on shelves");
}
