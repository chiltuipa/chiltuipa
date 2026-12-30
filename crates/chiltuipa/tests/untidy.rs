//! The "untidy" library (#286) in the window: whatever the files hold, every page is drawn, every row has a name,
//! nothing from a tag steers the terminal, a cover that cannot be shown says so, and a screen reader hears whole
//! sentences. `settle` fails a test when a page never comes to rest, so nothing is asked for without end.

mod common;

use chiltuipa::app::{App, Item, Rows};
use chiltuipa::reader::{Reader, Wanted};
use chilpa_api::Album;
use common::{app, long_names, settle, turn_with, untidy, untidy_names};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::time::{Duration, Instant};

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// `text` without what the screen leaves out or adds: spaces (the second cell of a wide character is one), control
/// characters and characters that draw nothing.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && !c.is_control() && !chilpa_chiltuipa_playlists::is_invisible(*c)).collect()
}

/// The beginning of a name, which every width used here has room for.
fn start(name: &str) -> String {
    plain(name).chars().take(8).collect()
}

/// The window at rest, once drawn; no cell holds a character that steers the terminal.
fn drawn(app: &mut App, width: u16, height: u16) -> String {
    settle(app, width, height);
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let text = common::text(screen.backend());
    for cell in screen.backend().buffer().content() {
        let steers = |c: char| c.is_control() || (chilpa_chiltuipa_playlists::is_invisible(c) && !matches!(c, '\u{200c}' | '\u{200d}'));
        assert!(!cell.symbol().chars().any(steers), "{:?} at {width}x{height}\n{text}", cell.symbol());
    }
    text
}

/// The window on the list of albums.
fn albums() -> App {
    let mut app = app(true, true);
    app.standin_kept = Duration::ZERO;
    settle(&mut app, 120, 40);
    assert!(matches!(app.page().rows, Rows::Albums(_)), "the albums come first in these tests");
    app
}

/// Puts the cursor on the only row of the list with the record `title`.
fn on_record(app: &mut App, title: &str) -> Album {
    let mut found = Vec::new();
    for at in 0..app.page().rows.len() {
        if let Some(Item::Album(album)) = app.item(at) {
            if album.title == title { found.push((at, album)); }
        }
    }
    assert_eq!(found.len(), 1, "rows with {title:?}: {found:?}");
    let (at, album) = found.remove(0);
    app.page().cursor = at;
    album
}

/// What the row at `at` is called, for the rows that have a name of their own.
fn name_at(app: &mut App, at: usize) -> Option<String> {
    match app.item(at)? {
        Item::Track { row, .. } => Some(row.title),
        Item::Album(album) => Some(album.title),
        Item::Artist(artist) => Some(artist.name),
        Item::Heading(name) | Item::Edition { label: name, .. } => Some(name),
        _ => None,
    }
}

#[test]
fn every_page_is_drawn_at_every_size() {
    let _turn = turn_with(untidy);
    let mut app = albums();
    for (width, height) in [(40, 12), (80, 24), (150, 45)] {
        for (key, page) in [('1', "home"), ('2', "albums"), ('3', "artists"), ('4', "tracks")] {
            press(&mut app, KeyCode::Char(key));
            let first = drawn(&mut app, width, height);
            assert!(!app.page().rows.is_empty(), "{page} at {width}x{height}\n{first}");
            press(&mut app, KeyCode::End);
            drawn(&mut app, width, height);
            press(&mut app, KeyCode::Home);
        }
    }
}

#[test]
fn every_record_opens_and_every_row_has_a_name_on_the_screen() {
    let _turn = turn_with(untidy);
    let mut app = albums();
    let count = app.page().rows.len();
    assert!(count > 30, "only {count} records");
    for at in 0..count {
        app.page().cursor = at;
        let record = name_at(&mut app, at).expect("a record");
        let screen = drawn(&mut app, 120, 40);
        assert!(!plain(&record).is_empty() && plain(&screen).contains(&start(&record)), "{record:?} is not in the list\n{screen}");
        press(&mut app, KeyCode::Enter);
        let screen = drawn(&mut app, 120, 40);
        let rows = app.page().rows.len();
        assert!(rows > 0, "{record:?} opens empty\n{screen}");
        for row in 0..rows {
            let name = name_at(&mut app, row).unwrap_or_else(|| panic!("row {row} of {record:?}"));
            assert!(!plain(&name).is_empty(), "row {row} of {record:?} has no name\n{screen}");
            assert!(plain(&screen).contains(&start(&name)), "{name:?} of {record:?} is not on the page\n{screen}");
        }
        press(&mut app, KeyCode::Esc);
        settle(&mut app, 120, 40);
    }
}

#[test]
fn long_and_unusual_names_are_all_there() {
    let _turn = turn_with(untidy);
    let mut app = albums();
    let titles: Vec<String> = app.api.albums(1000, 0).iter().map(|album| plain(&album.title)).collect();
    for name in untidy_names() {
        assert!(titles.contains(&plain(&name)), "{name:?} is not in the library: {titles:?}");
    }
    // A name longer than the window is cut with a sign, and the row stays one row.
    for name in long_names() {
        let at = (0..app.page().rows.len()).find(|at| name_at(&mut app, *at).is_some_and(|title| title == name)).expect("a long name");
        app.page().cursor = at;
        let screen = drawn(&mut app, 80, 24);
        let row = screen.lines().find(|line| plain(line).contains(&start(&name))).unwrap_or_else(|| panic!("no row\n{screen}"));
        assert!(row.contains('…'), "{row}");
    }
}

#[test]
fn a_cover_is_drawn_or_the_place_says_that_there_is_none() {
    let _turn = turn_with(untidy);
    let mut app = albums();
    for name in ["Wide", "Tall", "Tiny", "Inside"] {
        on_record(&mut app, &format!("Untidy {name}"));
        let screen = drawn(&mut app, 110, 30);
        let path = app.beside().0;
        assert!(app.drawn.iter().any(|(shown, at)| *shown == path && !at.is_empty()), "{name}: {path:?} is not drawn: {:?}\n{screen}", app.drawn);
    }
    for name in ["None", "Broken", "Empty", "Huge", "Inside Broken"] {
        on_record(&mut app, &format!("Untidy {name}"));
        let screen = drawn(&mut app, 110, 30);
        assert!(screen.contains("no cover"), "{name}: an empty place without a word\n{screen}");
        // A picture that failed is not asked for again.
        for _ in 0..5 {
            app.tick();
            drawn(&mut app, 110, 30);
            assert!(!app.gallery.waiting(), "{name}: asked again");
        }
    }
    // What these two show depends on the system and on where covers are looked for; the page comes to rest with them.
    for name in ["Photos", "Locked"] {
        on_record(&mut app, &format!("Untidy {name}"));
        drawn(&mut app, 110, 30);
    }
}

#[test]
fn three_editions_are_one_row_with_the_cover_of_the_hidden_one() {
    let _turn = turn_with(untidy);
    let mut app = albums();
    let shown = on_record(&mut app, "Layers");
    drawn(&mut app, 120, 40);
    assert!(app.api.album(shown.id).unwrap().artwork_path.is_empty(), "the best edition has no cover of its own");
    let cover = app.beside().0;
    assert!(std::path::Path::new(&cover).ends_with("Layers [CD]/cover.png"), "{cover:?}");
    press(&mut app, KeyCode::Enter);
    let screen = drawn(&mut app, 120, 40);
    let labels: Vec<String> = (0..app.page().rows.len()).filter_map(|at| name_at(&mut app, at)).collect();
    assert_eq!(labels.len(), 3, "{labels:?}\n{screen}");
    for (label, format) in labels.iter().zip(["DSD64", "24-96", "16-44.1"]) {
        assert!(label.contains(format), "the best comes first: {labels:?}");
    }
}

#[test]
fn a_song_without_a_title_has_the_name_of_its_file() {
    let _turn = turn_with(untidy);
    let mut app = albums();
    let record = on_record(&mut app, "Untidy Titles");
    assert_eq!(record.year, None);
    let blank = app.api.album_track_rows(record.id).iter().filter(|row| row.title.trim().is_empty()).count();
    assert_eq!(blank, 2, "the library itself keeps a blank title, which is what this test is about");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 120, 40);
    let mut titles: Vec<String> = (0..app.page().rows.len()).filter_map(|at| name_at(&mut app, at)).collect();
    titles.sort();
    assert_eq!(titles, ["05_some_song-name_(320kbps).mp3", "Late Train", "Nameless", "Odd Bytes", "Spaces", "Track 07"]);
}

#[test]
fn songs_without_a_number_show_none() {
    let _turn = turn_with(untidy);
    let mut app = albums();
    on_record(&mut app, "Unnumbered");
    press(&mut app, KeyCode::Enter);
    let screen = drawn(&mut app, 120, 40);
    for title in ["Ash", "Beech", "Cedar"] {
        assert!(screen.contains(title) && !screen.contains(&format!("0  {title}")), "{title}\n{screen}");
    }
}

/// Home with two tiles: a record nobody is named for, and a song with a blank title.
fn nobody_and_nameless(app: &mut App, why: Option<&str>) {
    let find = |app: &mut App, title: &str| app.api.albums(1000, 0).into_iter().find(|album| album.title == title).expect("a record");
    let loose = find(app, "Loose Songs");
    assert_eq!(loose.artist.trim(), "", "nobody is named");
    let titles = find(app, "Untidy Titles");
    let row = app.api.album_track_rows(titles.id).into_iter().find(|row| row.title.is_empty()).expect("a blank title");
    let record = match why {
        Some(why) => Item::Found { album: loose, why: why.into() },
        None => Item::Album(loose),
    };
    app.page().rows = Rows::Mixed(vec![Item::Heading("Shelf".into()), record, Item::Track { row, key: String::new() }]);
    app.page().cursor = 1;
}

/// The window on the home page, without the shelf that is made a moment later.
fn home() -> App {
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), "ui.home.discover = off\n").unwrap();
    app(true, true)
}

#[test]
fn a_tile_without_an_artist_or_a_title_still_says_something() {
    let _turn = turn_with(untidy);
    let mut app = home();
    settle(&mut app, 120, 40);
    nobody_and_nameless(&mut app, None);
    let screen = drawn(&mut app, 120, 40);
    for word in ["Loose", "Unknown artist", "Nameless"] {
        assert!(screen.contains(word), "{word:?}\n{screen}");
    }
}

/// The same window for a screen reader.
fn for_reader(mut app: App) -> App {
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    settle(&mut app, 120, 40);
    app
}

/// The lines a sentence for the screen reader stands in, as they are drawn now.
fn said(app: &mut App) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(120, 40)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let place = app.reader.place;
    common::text(screen.backend()).lines().skip(place.y.into()).take(place.height.into()).map(str::trim).collect::<Vec<_>>().join(" ").trim().to_string()
}

#[test]
fn a_screen_reader_hears_a_record_of_nobody_as_a_whole_sentence() {
    let _turn = turn_with(untidy);
    let mut app = for_reader(home());
    nobody_and_nameless(&mut app, Some("Not played yet"));
    let screen = drawn(&mut app, 120, 40);
    assert!(screen.contains("Loose Songs, Unknown artist. Not played yet."), "{screen}");
}

#[test]
fn a_screen_reader_hears_the_name_of_every_song() {
    let _turn = turn_with(untidy);
    let mut app = for_reader(albums());
    press(&mut app, KeyCode::Char('4'));
    settle(&mut app, 120, 40);
    press(&mut app, KeyCode::Home);
    drawn(&mut app, 120, 40);
    let count = app.page().rows.len();
    assert!(count > 30, "only {count} songs");
    for at in 1..count {
        press(&mut app, KeyCode::Char('j'));
        drawn(&mut app, 120, 40);
        assert_eq!(app.page().cursor, at);
        let title = name_at(&mut app, at).expect("a song");
        let words = said(&mut app);
        assert!(plain(&words).starts_with(&start(&title)), "{title:?} is said as {words:?}");
        assert!(!words.contains(", ,") && !words.contains(", ."), "a gap in {words:?}");
        app.tick();
        assert_eq!(said(&mut app), words, "nothing moves without a key");
    }
}

#[test]
fn a_song_with_a_blank_title_plays_under_the_name_of_its_file_and_a_screen_reader_hears_it() {
    let _turn = turn_with(untidy);
    let mut app = for_reader(albums());
    on_record(&mut app, "Untidy Titles");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 120, 40);
    let at = (0..app.page().rows.len()).find(|at| name_at(&mut app, *at).as_deref() == Some("Nameless")).expect("the song");
    app.page().cursor = at;
    settle(&mut app, 120, 40);
    press(&mut app, KeyCode::Enter);
    // The song is two seconds long, so the window is looked at all the time: the player's sentence is "STATE: TITLE".
    let until = Instant::now() + Duration::from_secs(60);
    let (mut named, mut heard) = (false, false);
    while !(named && heard) {
        app.tick();
        named |= app.now.playing && app.now.title == "Nameless";
        heard |= said(&mut app).contains(": Nameless");
        assert!(Instant::now() < until, "named: {named}, heard: {heard}; {:?}", app.now);
        std::thread::sleep(Duration::from_millis(10));
    }
}
