//! Song Swarm as the listener meets it: `R` and `:swarm` on a song, a record, an artist or a playlist,
//! another list, saving it as a playlist, the mouse, the screen reader mode, and what is said when there
//! is no song. On ratatui's test backend over a real facade and a
//! library of made-up music in four styles.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn_with, wait};
use chiltuipa::reader::{Reader, Wanted};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::backend::TestBackend;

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

/// The titles of the songs of the open mix, in order.
fn titles(app: &mut App) -> Vec<String> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some(row.title.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// The titles of the open playlist, in order.
fn playlist_titles(app: &mut App) -> Vec<String> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Track { row, .. } = i { Some(row.title.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// The terminal cursor after one frame, and the screen.
fn cursor(app: &mut App) -> ((u16, u16), String) {
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let at = screen.get_cursor_position().unwrap();
    ((at.x, at.y), common::text(screen.backend()))
}

/// Finds the first jazz song (the cursor lands on it) and starts a mix of `len` songs from it.
fn start(app: &mut App, len: usize) -> String {
    press(app, ":search Jazz song 1\n");
    settle(app, 100, 24);
    press(app, &format!(":swarm {len}\n"));
    settle(app, 100, 24)
}

#[test]
fn a_mix_from_a_song_lists_it_first_with_title_artist_and_reason() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let page = settle(&mut app, 100, 24);
    shows(&page, &["Song Swarm", "Songs that fit Jazz song 1 · 8 songs · the library has no more fitting music", "The song you started from", "Same genre (Jazz"]);
    // The genre carried an escape sequence; none of it reaches the screen.
    assert!(!page.contains('\u{1b}'), "an escape is on\n{page}");
    // The first song is the one the mix started from, the rest of its style come next, and nothing else.
    let list = titles(&mut app);
    assert_eq!(list.len(), 8, "{list:?}");
    assert_eq!(list[0], "Jazz song 1", "{list:?}");
    assert!(list.iter().all(|t| t.starts_with("Jazz")), "{list:?}");
    assert!(app.notice.contains("8 songs fit; the library has no more fitting music"), "{}", app.notice);
    // The cursor is on the selected row, which reads title, artist, reason.
    let ((x, y), screen) = cursor(&mut app);
    let line: &str = screen.lines().nth(usize::from(y)).unwrap();
    shows(line, &[&list[0], "·", "The song you started from"]);
    assert!(x > 0);
    // Enter plays from that row, the list as the queue.
    press(&mut app, "j\n");
    wait(&mut app, "the mix plays", |app| app.now.playing && app.now.title.starts_with("Jazz"));
    assert_eq!(app.now.count, list.len());
}

#[test]
fn again_gives_other_songs_and_a_mix_can_be_saved_in_order() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 5);
    let first = titles(&mut app);
    assert_eq!(first.len(), 5, "{first:?}");
    press(&mut app, "X");
    let page = settle(&mut app, 100, 24);
    shows(&page, &["Songs that fit", "Another list from the same song"]);
    let second = titles(&mut app);
    // A draw: a small library has nothing else to give, so the songs may be the same ones; all still fit.
    assert!(!second.is_empty() && second.iter().all(|t| t.starts_with("Jazz")), "{first:?} then {second:?}");
    // The command does the same.
    press(&mut app, ":mix again\n");
    settle(&mut app, 100, 24);
    assert!(!titles(&mut app).is_empty());

    // Save: the picker has the name "Like ..." typed; Enter makes it, in the list's order.
    let shown = titles(&mut app);
    press(&mut app, "W");
    let picker = settle(&mut app, 100, 24);
    shows(&picker, &["Make a playlist named Like Jazz song"]);
    press(&mut app, "\n");
    shows(&settle(&mut app, 100, 24), &["Added 5 tracks to Like Jazz song"]);
    press(&mut app, ":playlists\n");
    settle(&mut app, 100, 24);
    press(&mut app, "\n");
    shows(&settle(&mut app, 100, 24), &["Like Jazz song"]);
    assert_eq!(playlist_titles(&mut app), shown);
}

#[test]
fn no_song_to_start_from_is_said_in_words() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    // On the page of an unknown word, nothing plays and nothing is under the cursor.
    press(&mut app, ":search nothing has this name\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    shows(&settle(&mut app, 100, 24), &["Put the cursor on a song, a record, an artist or a playlist"]);
    press(&mut app, ":swarm\n");
    shows(&settle(&mut app, 100, 24), &["Put the cursor on a song, a record, an artist or a playlist"]);
    press(&mut app, "\u{1b}");
    press(&mut app, ":mix 500\n");
    shows(&settle(&mut app, 100, 24), &["A Song Swarm has 1 to 100 songs"]);
    press(&mut app, "\u{1b}");
    press(&mut app, ":swarm again\n");
    shows(&settle(&mut app, 100, 24), &["Open a Song Swarm first"]);
    press(&mut app, "\u{1b}");
    // Keys that belong to a mix do nothing elsewhere.
    press(&mut app, "XW");
    assert!(app.picker.is_none());
}

#[test]
fn nothing_redraws_while_the_mix_is_idle() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 25);
    // What the start of the window moved may be drawn a moment later (`pictures_every`), on a busy machine only now.
    common::quiet(&mut app);
    for _ in 0..5 {
        assert!(!app.tick(), "a tick says something changed with nothing going on");
        assert!(!app.busy());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The tab `:go NAME` leads to, its rows read.
fn go(app: &mut App, name: &str) {
    press(app, &format!(":go {name}\n"));
    settle(app, 100, 24);
}

#[test]
fn a_record_an_artist_and_a_playlist_start_one_from_their_first_song() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 5);
    let list = titles(&mut app);
    press(&mut app, ":swarm save\n");
    settle(&mut app, 100, 24);
    press(&mut app, "\n");
    settle(&mut app, 100, 24);
    press(&mut app, ":playlists\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let page = settle(&mut app, 100, 24);
    shows(&page, &[&format!("Songs that fit {}", list[0])]);
    for place in ["albums", "artists"] {
        go(&mut app, place);
        press(&mut app, "g");
        settle(&mut app, 100, 24);
        let under = app.beside();
        press(&mut app, "R");
        settle(&mut app, 100, 24);
        let Rows::Mixed(items) = &app.page().rows else { panic!("no list from {place}") };
        let Some(Item::Pick { row, .. }) = items.iter().find(|i| matches!(i, Item::Pick { .. })) else { panic!("no song from {place}") };
        // The first song of what was under the cursor: its record, or the artist itself.
        assert!([&row.album, &row.artist].contains(&&under.1), "{place}: {under:?} gave {} of {}", row.title, row.artist);
    }
}

#[test]
fn the_everyday_keys_work_on_its_rows() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 5);
    press(&mut app, "j");
    settle(&mut app, 100, 24);
    // The menu of the song, a rating, the choice of a playlist, and back.
    press(&mut app, "o");
    assert!(app.menu.is_some(), "a song of the list has a menu");
    press(&mut app, "\u{1b}");
    press(&mut app, "P");
    shows(&settle(&mut app, 100, 24), &["Add 1 track to a playlist"]);
    press(&mut app, "\u{1b}");
    press(&mut app, "*4");
    shows(&settle(&mut app, 100, 24), &["4"]);
    let title = titles(&mut app)[1].clone();
    let page = settle(&mut app, 100, 24);
    let line = page.lines().find(|l| l.contains(&title)).unwrap();
    assert!(line.contains('★'), "the stars stand on the row: {line:?}");
    // A sheet or a page over it takes the keys: no other list is made under it.
    let before = titles(&mut app);
    press(&mut app, "?X\u{1b}");
    settle(&mut app, 100, 24);
    press(&mut app, ":settings\nX\u{1b}");
    settle(&mut app, 100, 24);
    assert_eq!(titles(&mut app), before);
    // Going back shows where it was started from.
    press(&mut app, "\u{1b}");
    app.key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    assert!(!settle(&mut app, 100, 24).contains("Songs that fit"));
}

#[test]
fn a_click_selects_a_song_of_the_list_and_a_second_one_plays_from_it() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 5);
    let screen = settle(&mut app, 100, 24);
    let list = titles(&mut app);
    let y = screen.lines().position(|l| l.contains(&format!("{}  ", list[2]))).unwrap() as u16;
    let click = |app: &mut App| app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 10, row: y, modifiers: KeyModifiers::NONE });
    assert!(click(&mut app));
    assert!(matches!({ let at = app.page().cursor; app.item(at) }, Some(Item::Pick { row, .. }) if row.title == list[2]));
    settle(&mut app, 100, 24);
    assert!(click(&mut app));
    wait(&mut app, "the second click plays", |app| app.now.playing && !app.now.title.is_empty());
    assert_eq!((app.now.title.clone(), app.now.count), (list[2].clone(), 5));
}

#[test]
fn the_screen_reader_mode_says_the_row_with_its_reason_and_the_name_of_the_page() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    let said = |app: &mut App| {
        let page = settle(app, 100, 30);
        let place = app.reader.place;
        page.lines().skip(usize::from(place.y)).take(usize::from(place.height)).map(str::trim).collect::<Vec<_>>().join(" ")
    };
    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 30);
    press(&mut app, "R");
    let page = said(&mut app);
    shows(&page, &["Song Swarm"]);
    let list = titles(&mut app);
    press(&mut app, "j");
    shows(&said(&mut app), &[&list[1], "Same genre (Jazz"]);
    press(&mut app, "X");
    shows(&said(&mut app), &["Another list from the same song"]);
}

#[test]
fn on_the_queue_page_it_starts_from_the_song_under_the_cursor() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 4);
    let list = titles(&mut app);
    press(&mut app, "\n");
    wait(&mut app, "the list plays", |app| app.now.playing && !app.now.title.is_empty());
    press(&mut app, "q");
    settle(&mut app, 100, 24);
    press(&mut app, "g");
    let mut steps = 0;
    while !matches!({ let at = app.page().cursor; app.item(at) }, Some(Item::Track { row, .. }) if row.title == list[2]) {
        press(&mut app, "j");
        steps += 1;
        assert!(steps < 12, "{} is not on the queue page", list[2]);
    }
    press(&mut app, "R");
    shows(&settle(&mut app, 100, 24), &[&format!("Songs that fit {}", list[2])]);
}

#[test]
fn e_switches_the_infinite_play_of_chilpa() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 3);
    press(&mut app, "E");
    shows(&settle(&mut app, 100, 24), &["Infinite play is on: chiltuipa adds songs like the last one"]);
    assert!(app.api.infinite() && !app.now.playing, "the switch alone starts no music");
    press(&mut app, "E");
    shows(&settle(&mut app, 100, 24), &["Infinite play is off"]);
    assert!(!app.api.infinite());
    press(&mut app, ":swarm on\n");
    settle(&mut app, 100, 24);
    assert!(app.api.infinite());
    app.api.set_repeat(chilpa_api::Repeat::All);
    press(&mut app, ":swarm on\n");
    shows(&settle(&mut app, 140, 24), &["adds nothing while repeat is on"]);
    app.api.set_repeat(chilpa_api::Repeat::Off);
    press(&mut app, ":swarm off\n");
    settle(&mut app, 100, 24);
    assert!(!app.api.infinite());
}

/// The artists of the songs of the open list.
fn artists(app: &mut App) -> Vec<String> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some(row.artist.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn what_the_blacklist_of_chilpa_hides_is_in_no_list_also_when_it_changes_later() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 25);
    let blocked = "Velvet Moth";
    assert!(artists(&mut app).iter().any(|a| a == blocked));
    assert_eq!(app.api.blacklist_toggle_artist(blocked, ""), Some(true));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        settle(&mut app, 100, 24);
        let now = artists(&mut app);
        if !now.is_empty() && !now.iter().any(|a| a == blocked) { break }
        assert!(std::time::Instant::now() < end, "still in the open list: {now:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    start(&mut app, 25);
    let list = artists(&mut app);
    assert!(list.len() > 3 && !list.iter().any(|a| a == blocked), "{list:?}");
    app.api.blacklist_toggle_artist(blocked, "");
}

#[test]
fn blocking_an_artist_takes_only_their_songs_out_of_the_open_list_and_keeps_the_cursor() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    start(&mut app, 25);
    let blocked = "Velvet Moth";
    let (songs, by) = (titles(&mut app), artists(&mut app));
    let left: Vec<String> = songs.iter().zip(&by).filter(|(_, a)| *a != blocked).map(|(t, _)| t.clone()).collect();
    assert!(left.len() < songs.len(), "{by:?}");
    // The cursor on the last song that stays, so that all of the blocked ones above it move it up.
    let at = by.iter().rposition(|a| a != blocked).unwrap();
    press(&mut app, &"j".repeat(at));
    let under = |app: &mut App| {
        let page = app.page();
        match &page.rows {
            Rows::Mixed(items) => items.get(page.cursor).and_then(|i| if let Item::Pick { row, .. } = i { Some(row.title.clone()) } else { None }),
            _ => None,
        }
    };
    assert_eq!(under(&mut app).as_ref(), Some(&songs[at]));
    assert_eq!(app.api.blacklist_toggle_artist(blocked, ""), Some(true));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while titles(&mut app) != left {
        settle(&mut app, 100, 24);
        assert!(std::time::Instant::now() < end, "{:?} is not {left:?}", titles(&mut app));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(under(&mut app).as_ref(), Some(&songs[at]));
    let screen = settle(&mut app, 100, 24);
    shows(&screen, &[&songs[at]]);
    // Unblocked, the songs are back where they were.
    assert_eq!(app.api.blacklist_toggle_artist(blocked, ""), Some(false));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while titles(&mut app) != songs {
        settle(&mut app, 100, 24);
        assert!(std::time::Instant::now() < end, "{:?} is not {songs:?}", titles(&mut app));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(under(&mut app).as_ref(), Some(&songs[at]));
}

#[test]
fn blacklist_switched_off_lets_blocked_artist_start_and_join_swarm() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    let blocked = "Velvet Moth";
    assert_eq!(app.api.blacklist_toggle_artist(blocked, ""), Some(true));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        start(&mut app, 25);
        if !artists(&mut app).iter().any(|a| a == blocked) {
            break;
        }
        assert!(std::time::Instant::now() < end, "still hidden: {:?}", artists(&mut app));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    // Switching the blacklist off must let Velvet Moth's song start a swarm and appear first.
    assert!(app.api.blacklist_set_enabled(false));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        press(&mut app, ":search Jazz song 5\n");
        let found = settle(&mut app, 100, 24);
        if found.contains("Jazz song 5") {
            break;
        }
        assert!(std::time::Instant::now() < end, "unhidden song never appeared in search:\n{found}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    press(&mut app, "R");
    let screen = settle(&mut app, 100, 24);
    let list = titles(&mut app);
    assert_eq!(list.first().map(String::as_str), Some("Jazz song 5"), "seed must be first when blacklist is off:\n{screen}");

    // Turning the blacklist back on hides Velvet Moth again.
    assert!(app.api.blacklist_set_enabled(true));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        start(&mut app, 25);
        if !artists(&mut app).iter().any(|a| a == blocked) {
            break;
        }
        assert!(std::time::Instant::now() < end, "still shown after turning blacklist on: {:?}", artists(&mut app));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Writes what Chilpa would have kept of an artist from an earlier look at its page, in Chilpa's own form.
/// Written as this program finds it: MusicBrainz on, Chilpa's own online service off (the second word of the key).
fn keep_similar(root: &std::path::Path, artist: &str, names: &[&str]) {
    let folder = root.join("cache").join("chilpa");
    std::fs::create_dir_all(&folder).unwrap();
    let names = names.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(",");
    let sql = format!(
        "CREATE TABLE IF NOT EXISTS artists(key TEXT PRIMARY KEY, until INTEGER NOT NULL, known TEXT NOT NULL) WITHOUT ROWID;
         INSERT INTO artists VALUES ('true:false::{}', 99999999999, '{{\"bio\":\"x\",\"similar\":[{names}]}}');",
        artist.to_lowercase()
    );
    let out = std::process::Command::new("sqlite3").arg(folder.join("artist-notes.db")).arg(sql).output().expect("the sqlite3 program is needed for this test");
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
#[cfg_attr(windows, ignore = "needs the sqlite3 program")]
fn similar_artists_that_chilpa_keeps_come_first_without_asking_anybody() {
    let root = turn_with(common::styles);
    // Folk and techno: nothing in the tags would bring them to a jazz song.
    keep_similar(&root, "Blue Harbor Trio", &["Nobody Here", "Willow Ferry"]);
    keep_similar(&root, "Willow Ferry", &["Grid Orchard"]);
    let mut app = app(true, false);
    let page = start(&mut app, 25);
    shows(&page, &["Similar to Blue Harbor Trio (your music server)", "Similar to Willow Ferry, who is similar to Blue Harbor"]);
    let list = titles(&mut app);
    // Eight of jazz, two of folk and two of techno; the metal fits by nothing.
    assert_eq!(list.len(), 12, "{list:?}");
    assert!(list[1].starts_with("Folk song") && !list.iter().any(|t| t.starts_with("Metal")), "{list:?}");
    // Fewer than 25: the line says why, and the notice says what could help.
    shows(&page, &["the library has no more fitting music"]);
    assert!(app.notice.contains(":swarm similar on"), "{}", app.notice);

    // The switch says what leaves the computer; kept answers that are still good are not asked for again.
    press(&mut app, ":swarm similar on\n");
    assert!(app.notice.contains("the names of the song's artist and of up to five like it go to"), "{}", app.notice);
    start(&mut app, 25);
    let now = titles(&mut app);
    assert_eq!(now.len(), 12, "{now:?}");
    assert!(now[1].starts_with("Folk song"), "{now:?}");
    assert!(!app.notice.contains(":swarm similar on"), "{}", app.notice);
    press(&mut app, ":swarm similar off\n");
    assert!(app.notice.contains("not asked for"), "{}", app.notice);
}

#[test]
fn every_start_is_a_new_draw_and_each_list_still_fits() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 24);
    let mut lists = std::collections::HashSet::new();
    for _ in 0..6 {
        press(&mut app, "R");
        settle(&mut app, 100, 24);
        let list = titles(&mut app);
        assert_eq!(list.len(), 8, "{list:?}");
        assert_eq!(list[0], "Jazz song 1", "{list:?}");
        assert!(list.iter().all(|t| t.starts_with("Jazz")), "{list:?}");
        lists.insert(list);
        press(&mut app, "\u{1b}");
        settle(&mut app, 100, 24);
    }
    assert!(lists.len() > 1, "six starts from one song gave one list: {lists:?}");
}

#[test]
fn swarm_playing_starts_from_the_playing_song_on_any_page() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    press(&mut app, ":swarm playing\n");
    shows(&settle(&mut app, 100, 24), &["Nothing is playing"]);
    press(&mut app, "\u{1b}");

    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, "\n");
    wait(&mut app, "jazz plays", |app| app.now.playing && app.now.title == "Jazz song 1");

    // Move to another page with a different song under the cursor, then run :swarm playing.
    press(&mut app, ":search Metal song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, ":swarm playing\n");
    let page = settle(&mut app, 100, 24);
    shows(&page, &["Song Swarm", "Songs that fit Jazz song 1"]);
    assert_eq!(titles(&mut app)[0], "Jazz song 1");
}

#[test]
fn reason_column_uses_full_width_when_right_side_has_no_cover() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, true);
    let playlist = "Long Evening Drives With Friends";
    press(&mut app, &format!(":playlist new {playlist}\n"));
    settle(&mut app, 100, 24);
    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, &format!("P{playlist}\n"));
    settle(&mut app, 100, 24);
    press(&mut app, ":search Metal song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, &format!("P{playlist}\n"));
    settle(&mut app, 100, 24);

    start(&mut app, 25);
    let page = settle(&mut app, 120, 30);
    shows(&page, &[&format!("Both artists are on your playlist {playlist}")]);
    assert!(!page.contains("no cover"), "right side should not reserve empty space:\n{page}");
}

#[test]
fn the_menu_of_a_song_starts_a_swarm_with_its_key_beside_it_and_keeps_one_as_a_playlist() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);
    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, "o");
    let menu = settle(&mut app, 100, 24);
    // What is inside the frame of the menu on the line that has the words.
    let inside = |menu: &str, words: &str| -> String {
        let line = menu.lines().find(|l| l.contains(words)).unwrap_or_else(|| panic!("no {words} on\n{menu}"));
        let parts: Vec<&str> = line.split('│').collect();
        parts.iter().find(|p| p.contains(words)).unwrap().trim_end().to_string()
    };
    assert!(inside(&menu, "Song Swarm").ends_with(" R"), "the key stands beside the name: {:?}", inside(&menu, "Song Swarm"));
    assert!(inside(&menu, "Play now").ends_with("↵"), "{menu}");
    assert!(!menu.contains("Keep as playlist"), "nothing to keep before a swarm\n{menu}");
    // The entry is right below "Play now".
    press(&mut app, "j\n");
    shows(&settle(&mut app, 100, 24), &["Songs that fit Jazz song 1"]);
    // On the page of the swarm the menu offers to keep it, and does.
    press(&mut app, "o");
    let menu = settle(&mut app, 100, 24);
    assert!(inside(&menu, "Keep as playlist").ends_with(" W"), "{menu}");
    let shown = titles(&mut app);
    let at = menu.lines().filter(|l| l.contains('│')).position(|l| l.contains("Keep as playlist")).unwrap();
    press(&mut app, &"j".repeat(at));
    press(&mut app, "\n");
    shows(&settle(&mut app, 100, 24), &["Make a playlist named Like Jazz song"]);
    press(&mut app, "\n");
    shows(&settle(&mut app, 100, 24), &[&format!("Added {} tracks to Like Jazz song", shown.len())]);
}

#[test]
fn menu_swarm_seeds_from_highlighted_playlist_album_artist_and_song_not_playing() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);

    // Create a playlist containing Jazz song 1.
    let pl_name = "Seed Test Playlist";
    press(&mut app, &format!(":playlist new {pl_name}\n"));
    settle(&mut app, 100, 24);
    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, &format!("P{pl_name}\n"));
    settle(&mut app, 100, 24);

    // Start playing Metal song 1 so any accidental fallback to the playing song is caught.
    press(&mut app, ":search Metal song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, "\n");
    wait(&mut app, "metal plays", |app| app.now.playing && app.now.title == "Metal song 1");

    // Helper: open `o` menu, move cursor to "Song Swarm", press Enter.
    let open_menu_swarm = |app: &mut App| {
        press(app, "o");
        let menu = settle(app, 100, 24);
        let at = menu
            .lines()
            .filter(|l| l.contains('│'))
            .position(|l| l.contains("Song Swarm"))
            .unwrap_or_else(|| panic!("no Song Swarm entry in menu:\n{menu}"));
        press(app, &"j".repeat(at));
        press(app, "\n");
        settle(app, 100, 24)
    };

    // 1. Playlist
    press(&mut app, ":playlists\n");
    settle(&mut app, 100, 24);
    press(&mut app, "g");
    while !matches!({ let at = app.page().cursor; app.item(at) }, Some(Item::Playlist { name, .. }) if name == pl_name) {
        press(&mut app, "j");
    }
    let page = open_menu_swarm(&mut app);
    shows(&page, &[&format!("Song Swarm from playlist: {pl_name}"), "Songs that fit Jazz song 1"]);
    assert_eq!(titles(&mut app)[0], "Jazz song 1");
    assert_ne!(titles(&mut app)[0], "Metal song 1");

    // 2. Album
    go(&mut app, "library");
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Albums);
    press(&mut app, "g");
    settle(&mut app, 100, 24);
    let under_album = app.beside();
    let page = open_menu_swarm(&mut app);
    shows(&page, &[&format!("Song Swarm from album: {}", under_album.1)]);
    let first_album_song = match &app.page().rows {
        Rows::Mixed(items) => items.iter().find_map(|i| if let Item::Pick { row, .. } = i { Some(row.clone()) } else { None }).unwrap(),
        _ => panic!("no mix rows for album"),
    };
    assert_eq!(first_album_song.album, under_album.1);

    // 3. Artist
    for _ in 0..10 {
        if app.tabs.current().screen == chilpa_api::navigation::Screen::Artists {
            break;
        }
        app.run("nav.nextTab", &serde_json::Value::Null);
    }
    settle(&mut app, 100, 24);
    assert_eq!(app.tabs.current().screen, chilpa_api::navigation::Screen::Artists);
    press(&mut app, "g");
    settle(&mut app, 100, 24);
    let under_artist = app.beside();
    let page = open_menu_swarm(&mut app);
    shows(&page, &[&format!("Song Swarm from artist: {}", under_artist.1)]);
    let first_artist_song = match &app.page().rows {
        Rows::Mixed(items) => items.iter().find_map(|i| if let Item::Pick { row, .. } = i { Some(row.clone()) } else { None }).unwrap(),
        _ => panic!("no mix rows for artist"),
    };
    assert_eq!(first_artist_song.artist, under_artist.1);

    // 4. Song
    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 24);
    let page = open_menu_swarm(&mut app);
    shows(&page, &["Song Swarm from song: Jazz song 1", "Songs that fit Jazz song 1"]);
    assert_eq!(titles(&mut app)[0], "Jazz song 1");

    // 5. Empty playlist via `o` menu must NOT fall back to the playing song.
    let empty_name = "Empty Seed Playlist";
    press(&mut app, &format!(":playlist new {empty_name}\n"));
    settle(&mut app, 100, 24);
    press(&mut app, ":playlists\n");
    settle(&mut app, 100, 24);
    press(&mut app, "g");
    let mut steps = 0;
    while !matches!({ let at = app.page().cursor; app.item(at) }, Some(Item::Playlist { name, .. }) if name == empty_name) {
        press(&mut app, "j");
        steps += 1;
        assert!(steps < 20, "{empty_name} not found in playlists");
    }
    let page = open_menu_swarm(&mut app);
    shows(&page, &[&format!("{empty_name} has nothing to play")]);
    assert!(!page.contains("Songs that fit Metal song 1"));
}

#[test]
fn r_seeds_from_highlighted_item_and_falls_back_to_playing_when_nothing_playable_is_highlighted() {
    let _turn = turn_with(common::styles);
    let mut app = app(true, false);

    // Play Metal song 1.
    press(&mut app, ":search Metal song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, "\n");
    wait(&mut app, "metal plays", |app| app.now.playing && app.now.title == "Metal song 1");

    // Highlight Jazz song 1 and press R -> seeds from highlighted song, not playing song.
    press(&mut app, ":search Jazz song 1\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let page = settle(&mut app, 100, 24);
    shows(&page, &["Song Swarm from song: Jazz song 1", "Songs that fit Jazz song 1"]);
    assert_eq!(titles(&mut app)[0], "Jazz song 1");

    // Nothing playable highlighted -> R falls back to playing song (Metal song 1).
    press(&mut app, ":search nothing has this name\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let page = settle(&mut app, 100, 24);
    shows(&page, &["Song Swarm from song: Metal song 1", "Songs that fit Metal song 1"]);
    assert_eq!(titles(&mut app)[0], "Metal song 1");
}
