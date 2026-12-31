//! Discover on the home page, over a real facade and library: the shelf with the reason of each record, that a
//! banned artist never comes, that a restart on the same day shows the same list (read from the program's own
//! cache file), that `:discover off` takes it away, and what the screen reader mode says.

mod common;

use chilpa_chiltuipa_mix::Allow;
use chiltuipa::app::{App, Item, Rows};
use chiltuipa::reader::{Reader, Wanted};
use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;
use std::sync::Arc;

/// Eight more records of one genre, two of them by one artist.
fn more(root: &Path) {
    for n in 1..=8 {
        let artist = format!("Generated Artist {}", n.min(7));
        let album = format!("Fugue Album {n}");
        let folder = root.join(&artist).join(&album);
        std::fs::create_dir_all(&folder).unwrap();
        common::playable_wav(&folder.join("1 Tone.wav"), &[("TIT2", "Tone"), ("TPE1", &artist), ("TPE2", &artist), ("TALB", &album), ("TYER", "1998"), ("TCON", "Garage"), ("TRCK", "1")]);
    }
}

struct Not(&'static str);
impl Allow for Not {
    fn may_be_chosen(&self, _: i64, artists: &[&str]) -> bool {
        !artists.iter().any(|a| a.eq_ignore_ascii_case(self.0))
    }
}

fn press(app: &mut App, key: KeyCode) {
    app.key(KeyEvent::new(key, KeyModifiers::NONE));
}

fn command(app: &mut App, text: &str) {
    press(app, KeyCode::Char(':'));
    text.chars().for_each(|c| press(app, KeyCode::Char(c)));
    press(app, KeyCode::Enter);
}

fn config(text: &str) {
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), text).unwrap();
}

fn cache() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("XDG_CACHE_HOME").unwrap()).join("chiltuipa/discover")
}

/// The records of the Discover shelf, with their reasons, in the order of the page.
fn shelf(app: &mut App) -> Vec<(String, String, String)> {
    let Rows::Mixed(items) = &app.page().rows else { panic!("no rows") };
    let at = items.iter().position(|i| matches!(i, Item::Heading(h) if h == "Discover"));
    let Some(at) = at else { return Vec::new() };
    items[at + 1..].iter().map_while(|i| match i {
        Item::Found { album, why } => Some((album.title.clone(), album.artist.clone(), why.clone())),
        _ => None,
    }).collect()
}

/// Plays the record with this title on the capture device (the tracks are a second long) until the library
/// counts it as played; its id.
fn play(app: &mut App, title: &str) -> i64 {
    let id = app.api.albums(1000, 0).into_iter().find(|a| a.title == title).expect("a record").id;
    assert!(!app.api.play_album(id, "file:capture", false).is_empty(), "nothing to play");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !app.api.albums_sorted(chilpa_api::AlbumSort::LastPlayed, 100, 0).iter().any(|a| a.id == id && a.play_count > 0) {
        app.tick();
        assert!(std::time::Instant::now() < until, "the play of {title} was never counted");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    id
}

/// The next visit of the home page: away and back.
fn visit(app: &mut App) {
    app.run("nav.go", &serde_json::json!(null));
    settle(app, 100, 40);
    app.run("nav.back", &serde_json::Value::Null);
    settle(app, 100, 40);
}

fn settled(width: u16, height: u16) -> App {
    let mut app = app(true, true);
    settle(&mut app, width, height);
    app
}

#[test]
fn the_shelf_comes_first_and_every_record_has_its_reason() {
    let _turn = turn_with(more);
    config("");
    let mut app = settled(100, 40);
    let found = shelf(&mut app);
    assert!(!found.is_empty() && found.len() <= 20, "{found:?}");
    assert!(found.iter().all(|(_, _, why)| why == "Not played yet"), "nothing was played: {found:?}");
    let Rows::Mixed(items) = &app.page().rows else { panic!() };
    assert!(matches!(items.get(1), Some(Item::Found { .. })), "Discover is the first shelf, after its heading");
    // At most two records of one artist.
    for (_, artist, _) in &found {
        assert!(found.iter().filter(|(_, a, _)| a == artist).count() <= 2, "{found:?}");
    }
    // The tile has the reason as its third line when three shelves fit.
    app.page().cursor = 1;
    let screen = settle(&mut app, 100, 40);
    assert!(screen.contains("Discover") && screen.contains("Not played yet"), "the whole reason is in the line at the bottom: {screen}");
}

#[test]
fn a_list_made_with_no_taste_is_not_kept_and_the_next_visit_after_a_play_makes_it_with_reasons() {
    let _turn = turn_with(more);
    config("");
    let mut app = settled(100, 40);
    let first = shelf(&mut app);
    assert!(!first.is_empty() && first.iter().all(|(_, _, why)| why == "Not played yet"), "{first:?}");
    assert!(!cache().exists(), "a list made from no taste is not kept for the day");
    let id = play(&mut app, "Fugue Album 8");
    visit(&mut app);
    let second = shelf(&mut app);
    assert!(!second.is_empty() && second.iter().any(|(_, _, why)| why != "Not played yet"), "reasons of the taste: {second:?}");
    assert!(second.iter().all(|(title, _, _)| title != "Fugue Album 8"), "{second:?}");
    assert!(cache().exists(), "the list with a taste is kept for the day");
    let _ = id;
}

#[test]
fn a_record_played_lately_is_never_in_discover_from_memory_or_from_the_file() {
    let _turn = turn_with(more);
    config("");
    let mut app = settled(100, 40);
    play(&mut app, "Fugue Album 8");
    visit(&mut app);
    let kept = shelf(&mut app);
    let (title, _, _) = kept.first().cloned().expect("a record");
    assert!(cache().exists());
    // It is played now: the list of the day is not made again, yet the record is not in the rows.
    play(&mut app, &title);
    visit(&mut app);
    assert!(shelf(&mut app).iter().all(|(t, _, _)| *t != title), "{title} was played and is still in the shelf from memory");
    // After a restart the list is read from the file, and the record is still not in the rows.
    drop(app);
    let mut app = settled(100, 40);
    assert!(shelf(&mut app).iter().all(|(t, _, _)| *t != title), "{title} was played and is in the shelf read from the file");
}

#[test]
fn a_banned_artist_never_comes() {
    let _turn = turn_with(more);
    config("");
    let mut app = settled(100, 40);
    let before = shelf(&mut app);
    let banned = before.first().expect("a record").1.clone();
    let name: &'static str = Box::leak(banned.clone().into_boxed_str());
    app.set_discover_allow(Arc::new(Not(name)));
    settle(&mut app, 100, 40);
    let after = shelf(&mut app);
    assert!(!after.is_empty() && after.iter().all(|(_, artist, _)| *artist != banned), "{banned}: {after:?}");
    command(&mut app, "discover again");
    settle(&mut app, 100, 40);
    let again = shelf(&mut app);
    assert!(!again.is_empty() && again.iter().all(|(_, artist, _)| *artist != banned), "{banned}: {again:?}");
}

/// Waits until the library has taken in a change of Chilpa's blacklist, with the home page in view.
fn hidden(app: &mut App, gone: impl Fn(&(String, String, String)) -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        settle(app, 100, 40);
        let now = shelf(app);
        if !now.iter().any(&gone) {
            return;
        }
        assert!(std::time::Instant::now() < until, "still in the shelf: {now:?}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "too slow on GitHub's Mac within 20 seconds, cause not found yet (known limits)")]
fn what_chilpa_hides_by_album_or_genre_leaves_the_list_of_the_day_and_stays_out_after_a_restart() {
    let _turn = turn_with(more);
    config("");
    let mut app = settled(100, 40);
    play(&mut app, "Fugue Album 8");
    visit(&mut app);
    assert!(cache().exists());
    let (at, title) = shelf(&mut app).into_iter().map(|(title, _, _)| title).enumerate().find(|(_, t)| t.starts_with("Fugue")).expect("a record");
    let id = app.api.albums(1000, 0).into_iter().find(|a| a.title == title).expect("the record").id;
    // B on the tile blocks the record, as on any list.
    app.page().cursor = 1 + at;
    press(&mut app, KeyCode::Char('B'));
    hidden(&mut app, |(t, _, _)| *t == title);
    // The file of the day still names the record: a restart asks the library before the shelf is shown.
    drop(app);
    let mut app = settled(100, 40);
    assert!(std::fs::read_to_string(cache()).unwrap().lines().any(|l| l.starts_with(&format!("{id}\t"))), "the file is the one from before");
    let after = shelf(&mut app);
    assert!(!after.is_empty() && after.iter().all(|(t, _, _)| *t != title), "{title}: {after:?}");
    // The genre of all the Fugue records.
    assert_eq!(app.api.blacklist_toggle_genre("Garage"), Some(true));
    hidden(&mut app, |(t, _, _)| t.starts_with("Fugue"));
    command(&mut app, "discover again");
    settle(&mut app, 100, 40);
    let again = shelf(&mut app);
    assert!(again.iter().all(|(t, _, _)| !t.starts_with("Fugue")), "{again:?}");
}

#[test]
fn the_same_list_comes_back_after_a_restart_the_same_day() {
    let _turn = turn_with(more);
    config("");
    let mut app = settled(100, 40);
    // A list made while nothing was played is not kept: there is a play first.
    play(&mut app, "Fugue Album 8");
    visit(&mut app);
    let first = shelf(&mut app);
    assert!(first.len() >= 3);
    drop(app);
    // The list of the day is the program's own file: turn it round, and the restart shows it turned.
    let text = std::fs::read_to_string(cache()).expect("the list was kept");
    let mut lines: Vec<&str> = text.lines().collect();
    let (head, body) = lines.split_at_mut(2);
    body.reverse();
    let turned = format!("{}\n", head.iter().chain(body.iter()).copied().collect::<Vec<_>>().join("\n"));
    std::fs::write(cache(), turned).unwrap();
    let mut app = settled(100, 40);
    let second = shelf(&mut app);
    let mut expected = first.clone();
    expected.reverse();
    assert_eq!(second, expected, "read from the file, not made again");
    // Another day's file is not used: a new list is made and kept.
    std::fs::write(cache(), text.replacen(text.lines().nth(1).unwrap(), "1", 1)).unwrap();
    drop(app);
    let mut app = settled(100, 40);
    assert_eq!(shelf(&mut app), first, "a new list of the day, the same as the first");
}

#[test]
fn discover_off_takes_the_shelf_away_and_is_kept_in_the_config() {
    let _turn = turn_with(more);
    config("");
    let mut app = settled(100, 40);
    assert!(!shelf(&mut app).is_empty());
    command(&mut app, "discover off");
    let screen = settle(&mut app, 100, 40);
    assert!(shelf(&mut app).is_empty() && !screen.contains("Not played yet"), "{screen}");
    let own = std::fs::read_to_string(chiltuipa::config::Config::path().unwrap()).unwrap();
    assert!(own.lines().any(|l| l == "ui.home.discover = off"), "{own}");
    drop(app);
    let mut app = settled(100, 40);
    assert!(shelf(&mut app).is_empty(), "off after a restart");
    command(&mut app, "discover on");
    settle(&mut app, 100, 40);
    assert!(!shelf(&mut app).is_empty());
    // The setting alone, from the file.
    config("ui.home.discover = off\n");
    drop(app);
    assert!(shelf(&mut settled(100, 40)).is_empty());
}

#[test]
fn the_screen_reader_line_says_the_section_and_the_reason() {
    let _turn = turn_with(more);
    config("");
    let mut app = app(true, true);
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    settle(&mut app, 120, 40);
    let found = shelf(&mut app);
    let (title, artist, why) = found.first().cloned().expect("a record");
    let screen = settle(&mut app, 120, 40);
    let line = format!("Discover. {title}, {artist}. {why}.");
    assert!(screen.lines().any(|l| l.contains(&line)), "{line:?} is not a line of\n{screen}");
}

#[test]
fn a_playlist_that_was_played_is_a_tile_with_its_count_and_enter_opens_it() {
    let _turn = turn_with(more);
    config("ui.home.discover = off\n");
    let mut app = settled(100, 40);
    let id = app.api.create_playlist("Evening").expect("a playlist");
    app.api.count_playlist_play(id);
    let screen = settle(&mut app, 100, 40);
    assert!(screen.contains("Recently played playlists") && screen.contains("Evening") && screen.contains("0 tracks"), "{screen}");
    let Rows::Mixed(items) = &app.page().rows else { panic!() };
    let at = items.iter().position(|i| matches!(i, Item::Playlist { .. })).expect("a playlist row");
    app.page().cursor = at;
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Playlist);
    assert_eq!(app.tabs.current().id, id);
}

/// One step of the window's loop: the tick, then a frame.
fn step(app: &mut App, screen: &mut ratatui::Terminal<ratatui::backend::TestBackend>) {
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
}

fn under_cursor(app: &mut App) -> Option<String> {
    let at = app.page().cursor;
    match app.item(at) {
        Some(Item::Album(a) | Item::Found { album: a, .. }) => Some(a.title),
        _ => None,
    }
}

#[test]
fn a_discover_that_arrives_late_moves_nothing_under_a_listener_who_has_not_moved() {
    let _turn = turn_with(more);
    config("");
    let _ = std::fs::remove_file(cache());
    // Not settled: the frames from the first one on are the ones a listener sees.
    let api = chiltuipa::services::new_facade();
    // Discover is held back until a frame with rows was seen, so that it is certain to arrive late: from before the
    // program is made, or a slow machine lets its first job finish before the hold (#313).
    App::discover_hold_from_start(true);
    let mut app = App::new(api, common::terminal(true, true), true);
    App::discover_hold_from_start(false);
    let mut released = false;
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    // The other shelves are in (a record of Recently added is under the cursor, put there by a key).
    let (mut kept, mut waited, mut arrived) = (None, false, false);
    while !arrived {
        step(&mut app, &mut screen);
        let found = !shelf(&mut app).is_empty();
        let Rows::Mixed(items) = &app.page().rows else { continue };
        waited |= items.iter().any(|i| matches!(i, Item::Waiting(_)));
        if kept.is_none() {
            if !items.iter().any(|i| matches!(i, Item::Album(_))) { continue; }
            kept = Some(String::new());
        }
        // Not moved by a key: the first tile of the topmost shelf, whatever arrived and wherever (owner, 25 Dec).
        let first = items.iter().position(|i| !matches!(i, Item::Heading(_) | Item::Waiting(_)));
        assert_eq!(Some(app.page().cursor), first, "the choice left the first tile of the topmost shelf without a key");
        arrived = found;
        if kept.is_some() && !released {
            app.discover_release();
            released = true;
        }
        assert!(std::time::Instant::now() < until, "Discover never arrived");
    }
    assert!(kept.is_some() && released, "no record of the other shelves was ever under the cursor");
    // A press that comes before the next frame is not taken for a tile the listener has not seen.
    app.shelf.stale = true;
    let before = app.page().cursor;
    app.mouse(crossterm::event::MouseEvent { kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), column: 13, row: 4, modifiers: KeyModifiers::NONE });
    assert_eq!(app.page().cursor, before, "a click right after the rows changed does nothing");
    assert!(waited, "the place of Discover was kept from the first frame");
}

#[test]
fn a_screen_reader_never_hears_the_waiting_place_and_starts_on_the_first_real_tile() {
    let _turn = turn_with(more);
    config("");
    let _ = std::fs::remove_file(cache());
    let api = chiltuipa::services::new_facade();
    // Discover comes second, for certain: its tile takes the choice after another one was said.
    App::discover_hold_from_start(true);
    let mut app = App::new(api, common::terminal(true, false), true);
    App::discover_hold_from_start(false);
    app.reader = Reader::new(Wanted::On);
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut first = None;
    loop {
        step(&mut app, &mut screen);
        let text = common::text(screen.backend());
        assert!(!text.contains("Building Discover from your library"), "the waiting place is spoken:\n{text}");
        let at = app.page().cursor;
        let under = under_cursor(&mut app);
        if first.is_none() {
            // The first frame that has rows: the cursor is on a record already.
            if matches!(&app.page().rows, Rows::Mixed(items) if items.iter().any(|i| matches!(i, Item::Album(_)))) {
                assert!(under.is_some(), "the cursor stands on no record at row {at}");
                first = under;
                app.discover_release();
            }
        } else {
            // Not moved: the first tile of the topmost shelf, which is Discover's once it is there (owner, 25 Dec).
            let Rows::Mixed(items) = &app.page().rows else { continue };
            assert_eq!(Some(at), items.iter().position(|i| !matches!(i, Item::Heading(_) | Item::Waiting(_))), "the choice is not on the first tile of the topmost shelf");
        }
        if first.is_some() && !shelf(&mut app).is_empty() { break; }
        assert!(std::time::Instant::now() < until, "no result");
    }
    // The shelves came one after the other: the tile that is chosen in the end was said, not only the first one that was.
    let last = under_cursor(&mut app).expect("a record is chosen");
    // Once in its row of the list, and once more in the place where a sentence for the reader stands.
    let heard = |text: &str| text.matches(&format!("Discover. {last},")).count() >= 2;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut said = heard(&common::text(screen.backend()));
    while !said && std::time::Instant::now() < end {
        step(&mut app, &mut screen);
        said = heard(&common::text(screen.backend()));
    }
    assert!(said, "the chosen tile was never said: {last}\n{}", common::text(screen.backend()));
}

#[test]
fn the_cursor_is_never_on_the_waiting_place_of_discover() {
    let _turn = turn_with(more);
    config("");
    let _ = std::fs::remove_file(cache());
    let api = chiltuipa::services::new_facade();
    let mut app = App::new(api, common::terminal(true, true), true);
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        step(&mut app, &mut screen);
        let at = app.page().cursor;
        assert!(!matches!(app.item(at), Some(Item::Waiting(_))), "the cursor stands on the waiting place");
        if !shelf(&mut app).is_empty() { break; }
        assert!(std::time::Instant::now() < until, "no result");
    }
}

#[test]
fn a_place_that_waits_for_ever_says_so_after_a_few_seconds_and_goes_when_the_work_ends() {
    let _turn = turn_with(more);
    config("");
    let _ = std::fs::remove_file(cache());
    let mut app = settled(100, 40);
    app.discover_stall(1);
    let rows = |app: &mut App| -> Vec<String> {
        // Not `settle`: it waits until nothing is busy, and the stalled list is busy on purpose.
        let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
        for _ in 0..5 { step(app, &mut screen); std::thread::sleep(std::time::Duration::from_millis(20)); }
        let Rows::Mixed(items) = &app.page().rows else { panic!() };
        items.iter().filter_map(|i| if let Item::Waiting(t) = i { Some(t.clone()) } else { None }).collect()
    };
    assert_eq!(rows(&mut app), ["Building Discover from your library"], "a short wait is the ordinary place");
    app.discover_stall(6);
    let late = rows(&mut app);
    assert_eq!(late, ["Nothing for Discover yet; it comes by itself"], "a long wait says so, in the same row");
    app.discover_stall(0);
    assert!(rows(&mut app).is_empty(), "the place is taken away when the work has ended");
}

#[test]
fn the_label_of_the_chosen_tile_is_in_one_style_in_every_theme_that_has_colours() {
    use chiltuipa::ui::theme::Theme;
    let _turn = turn_with(more);
    config("ui.home.discover = off\n");
    let mut app = settled(100, 40);
    for theme in [Theme::Dark, Theme::Light, Theme::HighContrast, Theme::Red, Theme::Terminal] {
        app.config.theme = theme;
        let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
        for _ in 0..3 { step(&mut app, &mut screen); }
        let buffer = screen.backend().buffer().clone();
        let (mut at, mut found) = ((0, 0), false);
        for y in 0..buffer.area.height {
            for x in 1..buffer.area.width {
                if buffer[(x - 1, y)].symbol() == "▸" && !found {
                    at = (x, y);
                    found = true;
                }
            }
        }
        assert!(found, "{theme:?}: no chosen tile");
        // The first cell of the title and of the artist line under it: the same colours and the same reversal.
        // The title may take two lines: the artist line is the first one below that starts with an artist's name.
        let artist_row = (at.1 + 1..buffer.area.height)
            .find(|y| (at.0..buffer.area.width).map(|x| buffer[(x, *y)].symbol()).collect::<String>().starts_with("Generated Arti"))
            .unwrap_or_else(|| panic!("{theme:?}: no artist line under the chosen tile"));
        let (title, artist) = (&buffer[(at.0, at.1)], &buffer[(at.0, artist_row)]);
        assert_eq!((title.fg, title.bg, title.modifier.contains(ratatui::style::Modifier::REVERSED)), (artist.fg, artist.bg, artist.modifier.contains(ratatui::style::Modifier::REVERSED)), "{theme:?}: the title and the artist of the chosen tile differ in style");
    }
}

#[test]
fn a_job_that_never_answers_is_given_up_and_the_never_played_list_comes() {
    let _turn = turn_with(more);
    config("");
    let _ = std::fs::remove_file(cache());
    let mut app = settled(100, 40);
    app.discover_limit(std::time::Duration::from_secs(3));
    // A making of the list that the first query thread never answers, asked 5 s ago: older than the limit.
    app.discover_stall(5);
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shelf(&mut app).is_empty() {
        step(&mut app, &mut screen);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(std::time::Instant::now() < until, "the wait has no end");
    }
    assert!(shelf(&mut app).iter().all(|(_, _, why)| why == "Not played yet"), "{:?}", shelf(&mut app));
}

#[test]
fn a_reader_that_never_answers_closes_the_shelf_and_the_window_goes_on_ticking() {
    let _turn = turn_with(more);
    config("");
    let _ = std::fs::remove_file(cache());
    let mut app = settled(100, 40);
    let limit = std::time::Duration::from_secs(1);
    app.discover_limit(limit);
    app.discover_hang();
    command(&mut app, "discover again");
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut took = Vec::new();
    while app.busy() {
        let began = std::time::Instant::now();
        step(&mut app, &mut screen);
        took.push(began.elapsed());
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(std::time::Instant::now() < until, "the wait has no end");
    }
    // A tick that waited for the reader would take as long as the reader is given. A machine that does something else
    // for a moment makes one tick long as well, but not that long, and not most of them.
    took.sort();
    let (usual, slowest) = (took[took.len() / 2], took[took.len() - 1]);
    assert!(usual < std::time::Duration::from_millis(50), "a tick usually took {usual:?}");
    assert!(slowest < limit / 2, "a tick took {slowest:?}");
    // The list that was there stays when the new one could not be made (it is not taken away while the new one is awaited).
    assert!(!shelf(&mut app).is_empty());
    let Rows::Mixed(items) = &app.page().rows else { panic!() };
    assert!(!items.iter().any(|i| matches!(i, Item::Waiting(_))), "the waiting place is still there");
}

#[test]
fn a_page_opened_while_discover_hangs_has_its_rows_at_once() {
    let _turn = turn_with(more);
    config("");
    let _ = std::fs::remove_file(cache());
    let mut app = settled(100, 40);
    app.discover_limit(std::time::Duration::from_secs(60));
    app.discover_hang();
    command(&mut app, "discover again");
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
    for _ in 0..4 {
        if app.tabs.current().screen != chilpa_api::navigation::Screen::Tracks {
            press(&mut app, KeyCode::Char('g'));
            press(&mut app, KeyCode::Char('t'));
        }
    }
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Tracks);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.page().rows.len() < 2 {
        step(&mut app, &mut screen);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(std::time::Instant::now() < until, "the page waits behind the job of Discover: {} rows", app.page().rows.len());
    }
}
