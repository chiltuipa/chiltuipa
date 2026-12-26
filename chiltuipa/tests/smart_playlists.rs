//! Chilpa's smart playlists next to the playlists, and the order of the list and of the songs: what the
//! listener sees and does, on ratatui's test backend over a real facade and library.

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn shows(screen: &str, words: &[&str]) {
    for word in words {
        assert!(screen.contains(word), "{word:?} is not on\n{screen}");
    }
}

/// The rules "the artist is this one", as Chilpa keeps them.
fn by_artist(artist: &str) -> String {
    format!(r#"{{"version":1,"root":{{"match_mode":"all","rules":[{{"kind":"condition","field":"artist","op":"is","value":{{"type":"text","value":"{artist}"}}}}]}},"sort":{{"field":"title"}}}}"#)
}

fn make_smart(app: &mut App, name: &str, artist: &str) -> i64 {
    let said: serde_json::Value = serde_json::from_str(&app.api.save_smart_list(0, name, "", &by_artist(artist))).unwrap();
    assert_eq!(said["error"], "", "{said}");
    said["id"].as_i64().unwrap()
}

/// The three songs of the first record, by title: Dew, Gate, Lark. Read through a smart playlist that is gone again.
fn anna_tracks(app: &mut App) -> Vec<chilpa_api::TrackRow> {
    let id = make_smart(app, "tmp", "Anna Bell");
    let rows = app.api.reader().unwrap().smart_list_page(id).1;
    app.api.delete_smart_list(id);
    rows
}

/// The lines of the page that are rows of one kind, in order.
fn playlist_names(app: &mut App) -> Vec<String> {
    let Rows::Mixed(items) = &app.page().rows else { panic!("the page has no rows") };
    items.iter().filter_map(|item| match item {
        Item::Playlist { name, .. } | Item::Smart { name, .. } => Some(name.clone()),
        _ => None,
    }).collect()
}

#[test]
fn a_smart_playlist_stands_in_the_list_says_what_it_is_and_shows_its_rules() {
    let _turn = turn();
    let mut app = app(true, false);
    make_smart(&mut app, "Anna only", "Anna Bell");
    press(&mut app, ":playlist new Evening\n");
    settle(&mut app, 80, 24);
    press(&mut app, ":playlists\n");
    let list = settle(&mut app, 80, 24);
    shows(&list, &["Evening", "Anna only", "smart playlist", "Smart playlists", "Playlists by name; O changes the order"]);
    assert_eq!(playlist_names(&mut app), ["Evening", "Anna only"]);
    // The cursor is on the first row and Enter opens it; the next row is the smart one.
    press(&mut app, "j\n");
    let page = settle(&mut app, 80, 24);
    assert_eq!(app.tabs.current().screen, Screen::SmartPlaylist);
    shows(&page, &["Anna only · smart playlist · 3 tracks", "All of these", "Dew", "Gate", "Lark"]);
    assert!(!page.contains("Moss"), "{page}");
    // The rules are told in words, not as code.
    assert!(!page.contains("match_mode") && !page.contains("\"field\""), "{page}");
}

#[test]
fn play_it_add_it_to_the_queue_and_keep_it_as_a_playlist() {
    let _turn = turn();
    let mut app = app(true, false);
    make_smart(&mut app, "Anna only", "Anna Bell");
    press(&mut app, ":playlists\n\n");
    settle(&mut app, 80, 24);
    press(&mut app, "A");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Added 3 tracks to the queue from Anna only");
    assert_eq!(app.api.queue_rows().len(), 3);
    press(&mut app, ":playlist play\n");
    wait(&mut app, "it plays", |app| app.now.playing);
    assert_eq!(app.notice, "Playing Anna only");
    // Kept: a playlist of its own, with the songs as they are now; the smart one stays.
    press(&mut app, "W");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Kept Anna only as a playlist of 3 tracks");
    press(&mut app, "\u{1b}");
    let list = settle(&mut app, 80, 24);
    shows(&list, &["Anna only"]);
    let kept = app.api.cached_playlists();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].track_count, 3);
    assert_eq!(app.api.playlist_rows(kept[0].id).len(), 3);
}

#[test]
fn delete_asks_once_and_only_y_says_yes() {
    let _turn = turn();
    let mut app = app(true, false);
    make_smart(&mut app, "Anna only", "Anna Bell");
    press(&mut app, ":playlists\nj");
    settle(&mut app, 80, 24);
    press(&mut app, "D");
    shows(&settle(&mut app, 80, 24), &["Delete the smart playlist Anna only?", "y deletes, n keeps it"]);
    press(&mut app, "\n x");
    shows(&settle(&mut app, 80, 24), &["Delete the smart playlist Anna only?"]);
    assert!(app.api.smart_lists_json().contains("Anna only"), "nothing was deleted by Enter or another key");
    press(&mut app, "n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Kept Anna only");
    press(&mut app, "D");
    settle(&mut app, 80, 24);
    press(&mut app, "y");
    shows(&settle(&mut app, 80, 24), &["Deleted the smart playlist Anna only"]);
    assert!(!app.api.smart_lists_json().contains("Anna only"));
}

#[test]
fn the_list_has_orders_one_key_goes_through_them_and_the_choice_is_kept() {
    let _turn = turn();
    let mut app = app(true, false);
    // Three playlists with one, three and two songs; they are made in this order, so that "name" and
    // "most songs first" differ.
    for (name, songs) in [("Alpha", 1usize), ("Charlie", 3), ("Bravo", 2)] {
        press(&mut app, &format!(":playlist new {name}\n"));
        settle(&mut app, 80, 24);
        let id = app.api.cached_playlists().into_iter().find(|p| p.name == name).unwrap().id;
        let ids: Vec<i64> = anna_tracks(&mut app).into_iter().take(songs).map(|row| row.id).collect();
        app.api.add_track_ids_to_playlist(id, &ids);
    }
    // One more, made seconds later (Chilpa dates a playlist to the second): the newest.
    std::thread::sleep(std::time::Duration::from_millis(2200));
    press(&mut app, ":playlist new Delta\n");
    settle(&mut app, 80, 24);
    press(&mut app, ":playlists\n");
    settle(&mut app, 80, 24);
    assert_eq!(playlist_names(&mut app), ["Alpha", "Bravo", "Charlie", "Delta"]);
    press(&mut app, "O");
    let page = settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Playlists by last changed, newest first");
    shows(&page, &["Playlists by last changed, newest first"]);
    assert_eq!(playlist_names(&mut app)[0], "Delta", "the one made last is first: {page}");
    press(&mut app, "O");
    let page = settle(&mut app, 80, 24);
    shows(&page, &["Playlists by most songs first"]);
    assert_eq!(playlist_names(&mut app), ["Charlie", "Bravo", "Alpha", "Delta"]);
    // Kept: a new window opens in the order that was chosen.
    chilpa_api::settle_preferences(std::time::Duration::from_secs(10));
    let mut again = common::app(true, false);
    press(&mut again, ":playlists\n");
    shows(&settle(&mut again, 80, 24), &["Playlists by most songs first"]);
    assert_eq!(playlist_names(&mut again), ["Charlie", "Bravo", "Alpha", "Delta"]);
    // Three more presses come back round to the name.
    press(&mut again, "OOO");
    shows(&settle(&mut again, 80, 24), &["Playlists by name"]);
}

#[test]
fn the_songs_of_a_playlist_have_orders_the_playlist_is_not_changed_and_playing_follows_the_page() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, ":playlist new Mixed\n");
    settle(&mut app, 80, 24);
    let id = app.api.cached_playlists()[0].id;
    // Added in this order: Lark, Dew, Gate (not the order of their titles).
    let songs = anna_tracks(&mut app);
    let wanted: Vec<i64> = ["Lark", "Dew", "Gate"].iter().map(|t| songs.iter().find(|row| row.title == *t).unwrap().id).collect();
    app.api.add_track_ids_to_playlist(id, &wanted);
    press(&mut app, ":playlists\n\n");
    let own = settle(&mut app, 80, 24);
    assert!(own.find("Lark").unwrap() < own.find("Dew").unwrap() && own.find("Dew").unwrap() < own.find("Gate").unwrap(), "{own}");
    // O: newest added first, then title.
    press(&mut app, "O");
    let added = settle(&mut app, 80, 24);
    shows(&added, &["by newest added first"]);
    assert!(added.find("Gate").unwrap() < added.find("Dew").unwrap() && added.find("Dew").unwrap() < added.find("Lark").unwrap(), "{added}");
    press(&mut app, "O");
    let titled = settle(&mut app, 80, 24);
    shows(&titled, &["by title"]);
    assert!(titled.find("Dew").unwrap() < titled.find("Gate").unwrap() && titled.find("Gate").unwrap() < titled.find("Lark").unwrap(), "{titled}");
    assert_eq!(app.api.playlist_track_order(id), "title", "Chilpa keeps it, so the desktop shows the same");
    // Playing follows the order shown: the first row is Dew.
    press(&mut app, "\n");
    wait(&mut app, "it plays", |app| app.now.playing && app.now.title == "Dew");
    // The command plays in the order shown, not in the playlist's own. The own order starts with Lark; Dew
    // (title order) is playing now. Newest added first shows Gate first: neither Lark nor Dew, so only the
    // right rows can make Gate play.
    app.api.set_playlist_track_order(id, "added");
    press(&mut app, "\u{1b}");
    press(&mut app, ":playlists\n\n");
    let newest = settle(&mut app, 80, 24);
    assert!(newest.find("Gate").unwrap() < newest.find("Dew").unwrap() && newest.find("Dew").unwrap() < newest.find("Lark").unwrap(), "{newest}");
    press(&mut app, ":playlist play\n");
    wait(&mut app, "the command plays the first row shown", |app| app.now.playing && app.now.title == "Gate");
    // The other way round, as Chilpa's window keeps it: Lark first, shown and heard.
    app.api.set_playlist_track_order(id, "title-desc");
    press(&mut app, "\u{1b}");
    press(&mut app, ":playlists\n\n");
    let reversed = settle(&mut app, 80, 24);
    shows(&reversed, &["by title, reversed"]);
    assert!(reversed.find("Lark").unwrap() < reversed.find("Gate").unwrap() && reversed.find("Gate").unwrap() < reversed.find("Dew").unwrap(), "{reversed}");
    press(&mut app, ":playlist play\n");
    wait(&mut app, "reversed plays Lark first", |app| app.now.playing && app.now.title == "Lark");
    app.api.set_playlist_track_order(id, "title");
    // The playlist itself is as it was.
    let stored: Vec<String> = app.api.playlist_rows(id).into_iter().map(|row| row.title).collect();
    assert_eq!(stored, ["Lark", "Dew", "Gate"]);
    // Round to the playlist's own order again: five more presses (artist, album, length, plays, own).
    press(&mut app, "OOOOO");
    let round = settle(&mut app, 80, 24);
    assert!(!round.contains("· by "), "{round}");
}

/// The program in a pseudo-terminal: keys go in as bytes, the screen comes out as text (printed with
/// `--nocapture`, for the pull request).
#[test]
#[cfg_attr(windows, ignore = "needs tmux")]
fn in_the_program_a_smart_playlist_is_listed_opened_ordered_and_played() {
    use std::process::Command;
    use std::time::{Duration, Instant};
    let turn = turn();
    let root = turn.clone();
    {
        let mut api = chiltuipa::services::new_facade();
        let said = api.save_smart_list(0, "Anna only", "", &by_artist("Anna Bell"));
        assert!(said.contains("\"error\":\"\""), "{said}");
        api.create_playlist("Evening");
    }
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let socket = root.join("tmux-smart");
    let tmux = |args: &[&str]| Command::new("tmux").arg("-S").arg(&socket).args(args).output().expect("tmux is needed for this test");
    let keys = |keys: &[&str]| {
        let mut args = vec!["send-keys", "-t", "chilpa"];
        args.extend(keys);
        assert!(tmux(&args).status.success());
    };
    let wait = |word: &str| {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            let screen = String::from_utf8_lossy(&tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned();
            if screen.contains(word) {
                println!("--- {word:?}\n{screen}");
                return;
            }
            assert!(Instant::now() < until, "{word:?} never came:\n{screen}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let command = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache {1}",
        root.display(), env!("CARGO_BIN_EXE_chiltuipa")
    );
    let started = tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
    assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    wait("Morning Field");
    std::thread::sleep(Duration::from_millis(2500));
    keys(&[":", "playlists", "Enter"]);
    wait("smart playlist");
    keys(&["O"]);
    wait("Playlists by last changed, newest first");
    keys(&["O", "O", "O", "O"]);
    wait("Playlists by name");
    keys(&["j", "Enter"]);
    wait("Anna only · smart playlist · 3 tracks");
    keys(&["Enter"]);
    wait("▶ Dew");
    keys(&["D"]);
    wait("y deletes, n keeps it");
    keys(&["n"]);
    wait("Kept Anna only");
    let _ = tmux(&["kill-server"]);
}

/// Times on a playlist of 100,000 made-up songs, run by hand (see docs/test-plan.md): the profile in the
/// environment holds the songs, `CHILTUIPA_BIG=1` turns it on. Prints milliseconds only.
#[test]
#[ignore = "needs a profile with 100,000 songs"]
fn a_playlist_of_a_hundred_thousand_songs_opens_orders_and_plays() {
    use std::time::Instant;
    if std::env::var("CHILTUIPA_BIG").is_err() {
        return;
    }
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    for old in api.cached_playlists() {
        api.delete_playlist(old.id);
    }
    api.create_playlist("Big");
    let id = api.cached_playlists().into_iter().find(|p| p.name == "Big").unwrap().id;
    let ids: Vec<i64> = (1..=100_000).collect();
    let started = Instant::now();
    api.add_track_ids_to_playlist(id, &ids);
    println!("BIG fill_ms={}", started.elapsed().as_millis());
    let mut app = App::new(api, common::terminal(true, false), true);
    press(&mut app, ":playlists\n\n");
    let started = Instant::now();
    settle(&mut app, 80, 24);
    println!("BIG open_ms={}", started.elapsed().as_millis());
    for (n, order) in ["added", "title", "artist", "album", "length", "plays"].iter().enumerate() {
        let started = Instant::now();
        press(&mut app, "O");
        settle(&mut app, 80, 24);
        println!("BIG sort {} {order} ms={}", n + 1, started.elapsed().as_millis());
    }
    let started = Instant::now();
    press(&mut app, ":playlist play\n");
    println!("BIG play_command_ms={}", started.elapsed().as_millis());
}
