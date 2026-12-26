//! Discover on a home page whose library never stops changing (a server that is synced for many minutes): the
//! list that is there stays on the page while it is checked or made anew, the work is one job at a time and
//! rests between two jobs, and the cursor can go up to the tiles.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::turn_with;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;
use std::time::{Duration, Instant};

fn more(root: &Path) {
    for n in 1..=8 {
        let artist = format!("Generated Artist {}", n.min(7));
        let album = format!("Fugue Album {n}");
        let folder = root.join(&artist).join(&album);
        std::fs::create_dir_all(&folder).unwrap();
        common::playable_wav(&folder.join("1 Tone.wav"), &[("TIT2", "Tone"), ("TPE1", &artist), ("TPE2", &artist), ("TALB", &album), ("TYER", "1998"), ("TCON", "Garage"), ("TRCK", "1")]);
    }
}

fn config(text: &str) {
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), text).unwrap();
}

fn tiles(app: &mut App) -> usize {
    let Rows::Mixed(items) = &app.page().rows else { return 0 };
    items.iter().filter(|i| matches!(i, Item::Found { .. })).count()
}

fn waiting(app: &mut App) -> bool {
    let Rows::Mixed(items) = &app.page().rows else { return false };
    items.iter().any(|i| matches!(i, Item::Waiting(_)))
}

fn step(app: &mut App, screen: &mut ratatui::Terminal<ratatui::backend::TestBackend>) {
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
}

/// One more song in the folder, and the folder read again: the library has changed.
fn change(app: &mut App, music: &Path, n: u32) {
    let folder = music.join("Zed").join(format!("Live {n}"));
    std::fs::create_dir_all(&folder).unwrap();
    common::tiny_wav(&folder.join("1 Tone.wav"), &[("TIT2", &format!("Live {n}")), ("TPE1", "Zed"), ("TPE2", "Zed"), ("TALB", &format!("Live {n}")), ("TYER", "2001"), ("TRCK", "1")]);
    let _ = app.api.start_scan(music);
}

/// A library that changes every 200 ms for `seconds`: the tiles come within `within` seconds and, once there, every
/// frame has them and never the waiting place.
fn changing(played: bool, within: u64, seconds: u64) -> App {
    let turn = turn_with(more);
    config("");
    let music = turn.join("music");
    let api = chiltuipa::services::new_facade();
    let mut app = App::new(api, common::terminal(true, true), true);
    if played {
        let id = app.api.albums(1000, 0).into_iter().find(|a| a.title == "Fugue Album 8").expect("a record").id;
        assert!(!app.api.play_album(id, "file:capture", false).is_empty());
        let until = Instant::now() + Duration::from_secs(20);
        while !app.api.albums_sorted(chilpa_api::AlbumSort::LastPlayed, 100, 0).iter().any(|a| a.id == id && a.play_count > 0) {
            app.tick();
            assert!(Instant::now() < until, "the play was never counted");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
    let (start, mut last, mut n, mut came) = (Instant::now(), Instant::now() - Duration::from_secs(1), 0, None::<Instant>);
    while start.elapsed() < Duration::from_secs(seconds) {
        if last.elapsed() >= Duration::from_millis(200) {
            n += 1;
            change(&mut app, &music, n);
            last = Instant::now();
        }
        step(&mut app, &mut screen);
        if tiles(&mut app) > 0 {
            came.get_or_insert_with(Instant::now);
        }
        if came.is_some() {
            assert!(tiles(&mut app) > 0, "the tiles went away again after {:?}", start.elapsed());
            assert!(!waiting(&mut app), "the waiting place came back over a list after {:?}", start.elapsed());
        } else {
            assert!(start.elapsed() < Duration::from_secs(within), "no tiles after {within} s");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(came.is_some(), "the tiles never came");
    app
}

#[test]
fn a_library_that_changes_all_the_time_still_shows_discover_without_plays() {
    let app = changing(false, 8, 14);
    assert!(app.discover_jobs() <= 3, "one making and a check at most in this time, not one for every change: {}", app.discover_jobs());
}

#[test]
fn a_library_that_changes_all_the_time_still_shows_discover_with_plays() {
    let app = changing(true, 8, 14);
    assert!(app.discover_jobs() <= 3, "{}", app.discover_jobs());
}

#[test]
#[cfg_attr(windows, ignore = "a timing on GitHub's Windows machine, cause not found yet (known limits)")]
fn up_from_the_first_shelf_reaches_discover_while_it_is_checked() {
    let mut app = changing(false, 8, 6);
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
    for _ in 0..5 { step(&mut app, &mut screen); }
    let at = match &app.page().rows {
        Rows::Mixed(items) => items.iter().position(|i| matches!(i, Item::Album(_))),
        _ => None,
    }.expect("a record of another shelf");
    app.page().cursor = at;
    for _ in 0..3 { step(&mut app, &mut screen); }
    app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    let on = app.page().cursor;
    assert!(matches!(app.item(on), Some(Item::Found { .. })), "Up did not reach Discover, cursor {on}");
}
