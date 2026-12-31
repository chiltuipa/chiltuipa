//! A song that the blacklist hides starts no Song Swarm and gets into none (#451), although the page of its record still
//! shows it: hidden by its genre, its record or its composer, with an artist or without, on a record or on none. Its own
//! program, because the first test of a program decides what the library holds.

mod common;

use chilpa_api::navigation::{Route, Screen};
use chilpa_api::{Filter, TrackOrder};
use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;
use std::time::{Duration, Instant};

const GONE: &str = "That song is not in the library any more";

/// The four styles, and five songs that have no other copy.
fn music(root: &Path) {
    common::styles(root);
    let song = |file: &str, tags: &[(&str, &str)]| {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        common::long_wav(&path, tags);
    };
    song("Tar Barrel/Polka Shed/1 song.wav", &[("TIT2", "Rope Walk"), ("TPE1", "Tar Barrel"), ("TPE2", "Tar Barrel"), ("TALB", "Polka Shed"), ("TCON", "Polka"), ("TRCK", "1")]);
    song("Latch Key/Shut Record/1 song.wav", &[("TIT2", "Shut Gate"), ("TPE1", "Latch Key"), ("TPE2", "Latch Key"), ("TALB", "Shut Record"), ("TCON", "Folk"), ("TRCK", "1")]);
    song("Reed Basket/Written/1 song.wav", &[("TIT2", "Ink Well"), ("TPE1", "Reed Basket"), ("TPE2", "Reed Basket"), ("TALB", "Written"), ("TCON", "Folk"), ("TCOM", "Ada Quill"), ("TRCK", "1")]);
    song("Found Tape/1 song.wav", &[("TIT2", "Nobody Here"), ("TALB", "Found Tape"), ("TCON", "Polka"), ("TRCK", "1")]);
    // Beside the folders: on no record.
    song("Loose Tune.wav", &[("TIT2", "Loose Tune"), ("TCON", "Polka")]);
}

/// The ids Chilpa lists now, with the title and the record of each.
fn listed(app: &mut App) -> Vec<(i64, String, i64)> {
    let ids = app.api.reader().unwrap().snapshot(&Filter::default(), TrackOrder::Title).ids;
    app.api.track_rows(&ids).into_iter().flatten().map(|row| (row.id, row.title, row.album_id)).collect()
}

/// Goes to a page, and gives the screen.
fn go(app: &mut App, screen: Screen, id: i64, key: &str) -> String {
    app.tabs.go(Route { screen, id, key: key.to_string() });
    // The window reads a page when it comes to its tab.
    app.run("nav.nextTab", &serde_json::Value::Null);
    app.run("nav.previousTab", &serde_json::Value::Null);
    settle(app, 100, 24)
}

fn titles(app: &mut App) -> Vec<String> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some(row.title.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn a_hidden_song_starts_no_list_and_is_in_none() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    let all = listed(&mut app);
    let hidden: Vec<(i64, String, i64)> = ["Rope Walk", "Shut Gate", "Ink Well", "Nobody Here", "Loose Tune"].iter()
        .map(|title| all.iter().find(|(_, t, _)| t == title).unwrap_or_else(|| panic!("no {title} in {all:?}")).clone()).collect();
    for (id, title, _) in &hidden[3..] {
        assert_eq!(app.api.track_rows(&[*id]).remove(0).unwrap().artist, "", "{title} names nobody");
    }
    assert!(hidden[3].2 > 0 && hidden[4].2 == 0, "one on a record, one on none: {hidden:?}");

    assert_eq!(app.api.blacklist_toggle_genre("Polka"), Some(true));
    assert_eq!(app.api.blacklist_album_call("blacklist:block", hidden[1].2), Some(true));
    assert_eq!(app.api.blacklist_toggle_artist("Ada Quill", ""), Some(true));
    let end = Instant::now() + Duration::from_secs(30);
    while listed(&mut app).iter().any(|(id, ..)| hidden.iter().any(|(h, ..)| h == id)) {
        app.tick();
        assert!(Instant::now() < end, "Chilpa still lists one of them");
        std::thread::sleep(Duration::from_millis(20));
    }
    common::quiet(&mut app);

    // From the page of its record, as a listener does it.
    let page = go(&mut app, Screen::Album, hidden[0].2, "");
    assert!(page.contains("Rope Walk"), "the record shows all its songs:\n{page}");
    let row = (0..50).find(|&at| matches!(app.item(at), Some(Item::Track { row, .. }) if row.id == hidden[0].0)).expect("its row");
    app.page().cursor = row;
    app.key(KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
    let screen = settle(&mut app, 100, 24);
    assert!(app.tabs.current().key.starts_with(&format!("mix:{}:", hidden[0].0)), "{screen}");
    assert!(screen.contains(GONE), "{screen}");
    // The others by the page that `R` opens.
    for (n, (id, title, _)) in hidden.iter().enumerate() {
        let screen = go(&mut app, Screen::Source, 0, &format!("mix:{id}:8:{}", n + 1));
        assert!(screen.contains(GONE), "{title}:\n{screen}");
    }

    // A list as long as the library has none of them.
    let seed = all.iter().find(|(_, title, _)| title == "Folk song 1").expect("the seed").0;
    go(&mut app, Screen::Source, 0, &format!("mix:{seed}:100:9"));
    let list = titles(&mut app);
    assert!(list.len() > 3 && list[0] == "Folk song 1", "{list:?}");
    assert!(!list.iter().any(|t| hidden.iter().any(|(_, h, _)| h == t)), "{list:?}");
}
