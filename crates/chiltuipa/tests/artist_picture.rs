//! Selected artist pictures in Search and Artists (#394):
//! 1. chosen picture in Chilpa (`api.artist_art`),
//! 2. online artist photo (`PortraitRequest`) after cursor dwell only,
//! 3. cover of the best credited album (most played -> most songs with a picture file ->
//!    newest year -> title; non-compilation first), resolved off the drawing thread,
//! 4. fallback to today's `artist.artwork_path`.

mod common;

use chilpa_api::navigation::Screen;
use chilpa_api::{PortraitImage, PortraitOutcome};
use chiltuipa::app::artist_cover::{artist_key, Answer};
use chiltuipa::app::{App, Item, Rows};
use chiltuipa::reader::{Reader, Wanted};
use common::{app, playable_wav, settle, tiny_wav, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn png_file(path: &Path, rgb: [u8; 3]) {
    image::RgbImage::from_pixel(32, 32, image::Rgb(rgb)).save(path).unwrap();
}

struct AlbumSpec<'a> {
    folder: &'a str,
    album: &'a str,
    track_artist: &'a str,
    album_artist: &'a str,
    year: &'a str,
    tracks: usize,
    cover: Option<&'a str>,
    rgb: [u8; 3],
    playable: bool,
}

fn put_album(root: &Path, spec: AlbumSpec<'_>) {
    let dir = root.join(spec.folder);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(cover) = spec.cover {
        png_file(&dir.join(cover), spec.rgb);
    }
    for n in 1..=spec.tracks {
        let title = format!("{} Track {n}", spec.album);
        let file = dir.join(format!("{n:02} {title}.wav"));
        let tags = [
            ("TIT2", title.as_str()),
            ("TPE1", spec.track_artist),
            ("TPE2", spec.album_artist),
            ("TALB", spec.album),
            ("TYER", spec.year),
            ("TRCK", &n.to_string()),
        ];
        if spec.playable {
            playable_wav(&file, &tags);
        } else {
            tiny_wav(&file, &tags);
        }
    }
}

fn fixture_music(root: &Path) {
    let entries = [
        // 1. Play Winner: "Few Plays" (1 track, 2010) will be played once; "Many Unplayed" has 5 tracks.
        ("pw_few", "Few Plays", "Play Winner", "Play Winner", "2010", 1, Some("a_played.png"), [200, 30, 30], true),
        ("pw_many", "Many Unplayed", "Play Winner", "Play Winner", "2022", 5, Some("z_unplayed.png"), [30, 200, 30], false),
        ("va_mix", "VA Mix", "Play Winner", "Various Artists", "2023", 1, Some("z_va.png"), [30, 30, 200], false),
        // 2. Song Winner: 6-track album has NO picture; 4-track album has picture and beats 2-track 2024 album.
        ("sw_none", "Huge No Cover", "Song Winner", "Song Winner", "2023", 6, None, [0, 0, 0], false),
        ("sw_most", "Most Songs With Cover", "Song Winner", "Song Winner", "2018", 4, Some("a_most_songs.png"), [220, 120, 40], false),
        ("sw_new", "Fewer Songs Newer", "Song Winner", "Song Winner", "2024", 2, Some("z_fewer.png"), [40, 120, 220], false),
        ("va_mix_sw", "VA Mix SW", "Song Winner", "Various Artists", "2024", 8, Some("z_va_sw.png"), [90, 90, 90], false),
        // 3. Year Tie: equal plays (0) and songs (2) -> newest year (2021) wins.
        ("yt_old", "Alpha Old", "Year Tie", "Year Tie", "2010", 2, Some("z_old.png"), [10, 10, 10], false),
        ("yt_new", "Zebra New", "Year Tie", "Year Tie", "2021", 2, Some("a_new.png"), [240, 240, 10], false),
        // 4. Title Tie: equal plays (0), songs (2), year (2019) -> title ascending ("Alpha" before "Zebra").
        ("tt_z", "Zebra", "Title Tie", "Title Tie", "2019", 2, Some("z_title.png"), [80, 10, 80], false),
        ("tt_a", "Alpha", "Title Tie", "Title Tie", "2019", 2, Some("a_title.png"), [10, 180, 180], false),
        // 5. Guest Only: only appears on a compilation, no credited album.
        ("va_guest", "VA Guest Mix", "Guest Only", "Various Artists", "2020", 2, Some("guest_va.png"), [120, 80, 40], false),
        // 6. Prolific Band: 300 albums total (298 single-track albums whose covers sort after,
        //    1 unpictured 5-track album, and 1 pictured 4-track winner whose path sorts first).
        ("prolific_epic", "Unpictured Epic", "Prolific Band", "Prolific Band", "2022", 5, None, [0, 0, 0], false),
        ("prolific_000_win", "Crown Jewel", "Prolific Band", "Prolific Band", "2015", 4, Some("a_crown.png"), [250, 200, 50], false),
    ];
    for (folder, album, track_artist, album_artist, year, tracks, cover, rgb, playable) in entries {
        put_album(root, AlbumSpec { folder, album, track_artist, album_artist, year, tracks, cover, rgb, playable });
    }
    for n in 1..=298 {
        let folder = format!("prolific_{n:03}");
        let album = format!("Catalog {n:03}");
        let cover = format!("p_{n:03}.png");
        put_album(
            root,
            AlbumSpec {
                folder: &folder,
                album: &album,
                track_artist: "Prolific Band",
                album_artist: "Prolific Band",
                year: "2005",
                tracks: 1,
                cover: Some(&cover),
                rgb: [100, 100, 100],
                playable: false,
            },
        );
    }
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn set_online(app: &mut App, offline: bool, musicbrainz: bool) {
    assert!(app.api.adjust("integrations.offline", if offline { "true" } else { "false" }));
    assert!(app.api.adjust("integrations.musicbrainz.enabled", if musicbrainz { "true" } else { "false" }));
    let prev = chilpa_stream::network::current();
    chilpa_stream::network::configure(chilpa_stream::network::Policy {
        offline,
        musicbrainz,
        ..prev
    });
}

fn open_artists_tab(app: &mut App) {
    app.run("nav.nextTab", &serde_json::Value::Null);
    let until = Instant::now() + Duration::from_secs(10);
    while app.tabs.current().screen != Screen::Artists || app.busy() {
        app.tick();
        assert!(Instant::now() < until, "Artists tab never loaded");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn select_artist_in_artists(app: &mut App, name: &str) {
    let rows = app.page().rows.len();
    let idx = (0..rows)
        .find(|&i| app.item(i).is_some_and(|it| matches!(it, Item::Artist(a) if a.name == name)))
        .unwrap_or_else(|| panic!("artist {name} not found in Artists"));
    app.page().cursor = idx;
    settle(app, 100, 30);
}

fn search_and_select_artist(app: &mut App, name: &str) {
    for c in format!("/artist {name}\n").chars() {
        key(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        settle(app, 100, 30);
        let rows = app.page().rows.len();
        if let Some(idx) = (0..rows).find(|&i| app.item(i).is_some_and(|it| matches!(it, Item::Artist(a) if a.name == name))) {
            app.page().cursor = idx;
            settle(app, 100, 30);
            return;
        }
        assert!(Instant::now() < until, "artist {name} not found in search");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn play_album_once(app: &mut App, title: &str) {
    let id = app.api.albums(1000, 0).into_iter().find(|a| a.title == title).expect("album").id;
    assert!(!app.api.play_album(id, "file:capture", false).is_empty());
    let until = Instant::now() + Duration::from_secs(20);
    while !app.api.albums_sorted(chilpa_api::AlbumSort::LastPlayed, 100, 0).iter().any(|a| a.id == id && a.play_count > 0) {
        app.tick();
        assert!(Instant::now() < until, "play of {title} never counted");
        std::thread::sleep(Duration::from_millis(20));
    }
    app.api.stop();
    app.api.clear_queue();
}

#[test]
fn each_step_of_the_order_works_in_artists_and_search() {
    let _turn = turn_with(fixture_music);
    let mut app = app(true, true);
    set_online(&mut app, true, false);
    app.artist_album_dwell = Duration::ZERO;
    app.artist_dwell = Duration::ZERO;

    play_album_once(&mut app, "Few Plays");
    app.api.mark_library_changed();
    settle(&mut app, 100, 30);

    // Check Step 3 across all rules in Artists tab.
    open_artists_tab(&mut app);

    select_artist_in_artists(&mut app, "Play Winner");
    assert!(app.beside().0.ends_with("a_played.png"), "most played album must win: {:?}", app.beside());

    select_artist_in_artists(&mut app, "Song Winner");
    assert!(app.beside().0.ends_with("a_most_songs.png"), "most songs with a picture file must win: {:?}", app.beside());

    select_artist_in_artists(&mut app, "Year Tie");
    assert!(app.beside().0.ends_with("a_new.png"), "newest year must break tie: {:?}", app.beside());

    select_artist_in_artists(&mut app, "Title Tie");
    assert!(app.beside().0.ends_with("a_title.png"), "alphabetical title must break tie: {:?}", app.beside());

    // Check Step 3 and Step 4 in Search (including Guest Only who has only VA compilations).
    search_and_select_artist(&mut app, "Song Winner");
    assert!(app.beside().0.ends_with("a_most_songs.png"), "search must also pick best credited album: {:?}", app.beside());

    search_and_select_artist(&mut app, "Guest Only");
    assert!(app.beside().0.ends_with("guest_va.png"), "Step 4 fallback shows today's picture for compilation-only artist: {:?}", app.beside());

    // Step 2: portrait photo overrides Step 3 when online lookups are on, and hits + misses are cached.
    let tmp = common::TempDir::new(common::base_temp().join(format!("chiltuipa-artpic-step-{}", std::process::id())));
    let portrait_png = tmp.join("portrait.png");
    let chosen_png = tmp.join("chosen.png");
    png_file(&portrait_png, [10, 220, 120]);
    png_file(&chosen_png, [220, 10, 220]);

    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = calls.clone();
    let p_str = portrait_png.to_string_lossy().to_string();
    app.artist_pictures.set_portrait_hook(Some(Box::new(move |name, cb| {
        calls_c.fetch_add(1, Ordering::SeqCst);
        let outcome = if name == "Song Winner" {
            PortraitOutcome::Found
        } else {
            PortraitOutcome::Missing
        };
        let path = if outcome == PortraitOutcome::Found { p_str.clone() } else { String::new() };
        cb(PortraitImage { path, outcome, ..Default::default() });
        None
    })));
    set_online(&mut app, false, true);

    search_and_select_artist(&mut app, "Song Winner");
    settle(&mut app, 100, 30);
    assert_eq!(app.beside().0, portrait_png.to_string_lossy());
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Miss is cached for "Year Tie": falls back to Step 3 and does not ask twice.
    search_and_select_artist(&mut app, "Year Tie");
    settle(&mut app, 100, 30);
    assert!(app.beside().0.ends_with("a_new.png"));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    search_and_select_artist(&mut app, "Song Winner");
    settle(&mut app, 100, 30);
    assert_eq!(app.beside().0, portrait_png.to_string_lossy());
    assert_eq!(calls.load(Ordering::SeqCst), 2, "cached hit must not ask again");
    search_and_select_artist(&mut app, "Year Tie");
    settle(&mut app, 100, 30);
    assert_eq!(calls.load(Ordering::SeqCst), 2, "cached miss must not ask again");

    // Step 1: chosen artist picture overrides Step 2 and Step 3.
    assert!(app.api.choose_artist_art("Song Winner", Some(&chosen_png)));
    search_and_select_artist(&mut app, "Song Winner");
    settle(&mut app, 100, 30);
    let expected = app.api.artist_art("Song Winner");
    assert!(!expected.is_empty());
    assert_eq!(app.beside().0, expected, "Step 1 chosen picture must beat Step 2 and Step 3");
}

#[test]
fn offline_and_musicbrainz_off_ask_nothing() {
    let _turn = turn_with(fixture_music);
    let mut app = app(true, true);
    set_online(&mut app, true, true);
    app.artist_album_dwell = Duration::ZERO;
    app.artist_dwell = Duration::ZERO;

    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = calls.clone();
    let tmp = common::TempDir::new(common::base_temp().join(format!("chiltuipa-artpic-off-{}", std::process::id())));
    let portrait_png = tmp.join("portrait.png");
    png_file(&portrait_png, [30, 190, 90]);
    let p_str = portrait_png.to_string_lossy().to_string();

    app.artist_pictures.set_portrait_hook(Some(Box::new(move |_name, cb| {
        calls_c.fetch_add(1, Ordering::SeqCst);
        cb(PortraitImage { path: p_str.clone(), outcome: PortraitOutcome::Found, ..Default::default() });
        None
    })));

    open_artists_tab(&mut app);
    select_artist_in_artists(&mut app, "Song Winner");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "offline=true must ask nothing");
    assert_eq!(app.artist_pictures.portrait_requests_sent(), 0);
    assert!(app.beside().0.ends_with("a_most_songs.png"));

    // Also test offline=false, musicbrainz=false.
    set_online(&mut app, false, false);
    select_artist_in_artists(&mut app, "Year Tie");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "musicbrainz=false must ask nothing");
    assert_eq!(app.artist_pictures.portrait_requests_sent(), 0);

    // Turning online lookups back on must still ask (previous offline skip was not cached as a miss).
    set_online(&mut app, false, true);
    settle(&mut app, 100, 30);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(!app.beside().0.ends_with("a_new.png"));
    assert_eq!(app.beside().0, portrait_png.to_string_lossy());
}

#[test]
fn late_answer_never_lands_on_another_artist() {
    let _turn = turn_with(fixture_music);
    let mut app = app(true, true);
    set_online(&mut app, false, true);
    app.artist_album_dwell = Duration::ZERO;
    app.artist_dwell = Duration::ZERO;

    let tmp = common::TempDir::new(common::base_temp().join(format!("chiltuipa-artpic-late-{}", std::process::id())));
    let late_png = tmp.join("late.png");
    png_file(&late_png, [200, 10, 10]);

    type PendingPortrait = Arc<Mutex<Option<Box<dyn FnOnce(PortraitImage) + Send>>>>;
    let held_cb: PendingPortrait = Arc::new(Mutex::new(None));
    let held_c = held_cb.clone();
    app.artist_pictures.set_portrait_hook(Some(Box::new(move |name, cb| {
        if name == "Song Winner" {
            *held_c.lock().unwrap() = Some(cb);
        } else {
            cb(PortraitImage { path: String::new(), outcome: PortraitOutcome::Missing, ..Default::default() });
        }
        None
    })));

    open_artists_tab(&mut app);
    select_artist_in_artists(&mut app, "Song Winner");
    let gen_a = app.artist_pictures.current_gen();
    assert!(held_cb.lock().unwrap().is_some(), "request for Song Winner should be in flight");

    // Move to Year Tie while Song Winner's portrait is still unanswered.
    select_artist_in_artists(&mut app, "Year Tie");
    assert!(app.beside().0.ends_with("a_new.png"));

    // Late portrait callback for Song Winner fires now.
    let cb = held_cb.lock().unwrap().take().unwrap();
    cb(PortraitImage {
        path: late_png.to_string_lossy().into(),
        outcome: PortraitOutcome::Found,
        ..Default::default()
    });
    // Also inject a late Step 3 album cover for Song Winner.
    app.artist_pictures.sender().send(Answer::AlbumCover {
        key: artist_key("Song Winner"),
        gen: gen_a,
        library_gen: 0,
        path: Some(late_png.to_string_lossy().into()),
    }).unwrap();

    settle(&mut app, 100, 30);
    assert!(app.beside().0.ends_with("a_new.png"), "late answers must never land on Year Tie: {:?}", app.beside());
}

#[test]
fn two_artists_quickly_after_each_other_asks_portrait_only_for_resting_artist() {
    let _turn = turn_with(fixture_music);
    let mut app = app(true, true);
    set_online(&mut app, false, true);
    app.artist_album_dwell = Duration::ZERO;
    app.artist_dwell = Duration::from_millis(250);

    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let asked_c = asked.clone();
    app.artist_pictures.set_portrait_hook(Some(Box::new(move |name, cb| {
        asked_c.lock().unwrap().push(name.to_string());
        cb(PortraitImage { path: String::new(), outcome: PortraitOutcome::Missing, ..Default::default() });
        None
    })));

    open_artists_tab(&mut app);
    // Start on artist 0, tick without dwelling, then move immediately to artist 1 and rest.
    let first = match app.item(0) { Some(Item::Artist(a)) => a.name, other => panic!("{other:?}") };
    let second = match app.item(1) { Some(Item::Artist(a)) => a.name, other => panic!("{other:?}") };
    assert_ne!(first, second);

    app.page().cursor = 0;
    app.tick();
    assert!(asked.lock().unwrap().is_empty(), "must not ask before dwell");

    key(&mut app, KeyCode::Down);
    app.tick();
    assert!(asked.lock().unwrap().is_empty(), "must not ask immediately after move");

    let until = Instant::now() + Duration::from_secs(5);
    while asked.lock().unwrap().is_empty() {
        app.tick();
        assert!(Instant::now() < until, "resting artist never asked");
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(*asked.lock().unwrap(), vec![second]);
}

#[test]
fn artist_with_300_albums_resolves_off_drawing_thread_and_screen_reader_is_unchanged() {
    let _turn = turn_with(fixture_music);
    let mut app = app(true, true);
    set_online(&mut app, true, false);
    app.artist_album_dwell = Duration::ZERO;

    open_artists_tab(&mut app);
    let rows = app.page().rows.len();
    let idx = (0..rows)
        .find(|&i| app.item(i).is_some_and(|it| matches!(it, Item::Artist(a) if a.name == "Prolific Band")))
        .expect("Prolific Band");
    app.page().cursor = idx;

    // Drawing before background lookup finishes must return immediately (never blocked on 300 albums)
    // and still show Step 4's last-sorted fallback cover (p_298.png) while Step 3 runs off-thread.
    let t0 = Instant::now();
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    assert!(t0.elapsed() < Duration::from_millis(200), "draw blocked: {:?}", t0.elapsed());
    assert!(
        app.beside().0.ends_with("p_298.png"),
        "Step 4 initial fallback should be p_298.png before Step 3 resolves: {:?}",
        app.beside()
    );

    settle(&mut app, 100, 30);
    assert!(
        app.beside().0.ends_with("a_crown.png"),
        "300-album artist must pick Crown Jewel, not last-sorted p_298.png: {:?}",
        app.beside()
    );

    // Screen reader output is unaffected by artist pictures.
    app.reader = Reader::new(Wanted::On);
    let before = settle(&mut app, 100, 30);
    app.artist_pictures.library_changed();
    let after = settle(&mut app, 100, 30);
    assert_eq!(before, after);
}

#[test]
fn home_shelf_artist_tiles_use_resolved_picture_without_requesting_for_list() {
    let _turn = turn_with(fixture_music);
    let mut app = app(true, true);
    set_online(&mut app, false, true);
    app.artist_album_dwell = Duration::ZERO;
    app.artist_dwell = Duration::ZERO;

    let tmp = common::TempDir::new(common::base_temp().join(format!("chiltuipa-artpic-shelf-{}", std::process::id())));
    let chosen_a = tmp.join("chosen_a.png");
    let chosen_b = tmp.join("chosen_b.png");
    png_file(&chosen_a, [200, 100, 20]);
    png_file(&chosen_b, [20, 100, 200]);
    assert!(app.api.choose_artist_art("Song Winner", Some(&chosen_a)));
    assert!(app.api.choose_artist_art("Year Tie", Some(&chosen_b)));
    let expected_a = app.api.artist_art("Song Winner");
    let expected_b = app.api.artist_art("Year Tie");

    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = calls.clone();
    app.artist_pictures.set_portrait_hook(Some(Box::new(move |_name, cb| {
        calls_c.fetch_add(1, Ordering::SeqCst);
        cb(PortraitImage { path: String::new(), outcome: PortraitOutcome::Missing, ..Default::default() });
        None
    })));

    let artists = app.api.artists(100, 0);
    let a1 = artists.iter().find(|a| a.name == "Song Winner").cloned().unwrap();
    let a2 = artists.iter().find(|a| a.name == "Year Tie").cloned().unwrap();
    let a3 = artists.iter().find(|a| a.name == "Title Tie").cloned().unwrap();

    // Move to the Home screen before resetting portrait calls, then put Item::Artist tiles
    // onto Home shelves: only the cursor tile can trigger portrait lookup, never the whole shelf.
    for _ in 0..10 {
        if app.tabs.current().screen == Screen::Home {
            break;
        }
        app.run("nav.previousTab", &serde_json::Value::Null);
    }
    assert_eq!(app.tabs.current().screen, Screen::Home);
    settle(&mut app, 100, 30);
    calls.store(0, Ordering::SeqCst);
    app.page().rows = Rows::Mixed(vec![
        Item::Heading("Artists".into()),
        Item::Artist(a1),
        Item::Artist(a2),
        Item::Artist(a3),
    ]);
    app.page().cursor = 1;
    settle(&mut app, 100, 30);
    assert!(app.drawn.iter().any(|(p, _)| p == &expected_a), "chosen picture of cursor tile must draw on shelf: {:?}", app.drawn);
    assert!(app.drawn.iter().any(|(p, _)| p == &expected_b), "chosen picture of non-cursor tile must draw on shelf: {:?}", app.drawn);
    assert_eq!(calls.load(Ordering::SeqCst), 0, "Step 1 tile and non-cursor tiles must not trigger portrait lookup");
}

#[test]
fn artist_picture_while_drawing_reads_cached_state_only() {
    let _turn = turn_with(fixture_music);
    let mut app = app(true, true);
    set_online(&mut app, true, false);
    app.artist_album_dwell = Duration::ZERO;

    let tmp = common::TempDir::new(common::base_temp().join(format!("chiltuipa-artpic-cache-{}", std::process::id())));
    let chosen = tmp.join("chosen_tile.png");
    png_file(&chosen, [120, 40, 200]);
    assert!(app.api.choose_artist_art("Title Tie", Some(&chosen)));
    let expected = app.api.artist_art("Title Tie");
    assert!(!expected.is_empty());

    // An unvisited artist has nothing cached in ArtistPictures yet: drawing must not read the library
    // or check files on disk, so it returns the passed fallback verbatim.
    assert_eq!(
        app.artist_picture("Title Tie", "uncached-fallback.png"),
        "uncached-fallback.png",
        "artist_picture must read cached state only and never hit the library while drawing"
    );

    // Once visited under the cursor and settled, Step 1 is cached off-thread and artist_picture returns it.
    open_artists_tab(&mut app);
    select_artist_in_artists(&mut app, "Title Tie");
    assert_eq!(app.artist_picture("Title Tie", "uncached-fallback.png"), expected);
}

fn find_library_db(dir: &Path) -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_library_db(&path) {
                return Some(found);
            }
        } else if path.extension().is_some_and(|e| e == "db")
            && path.file_name().is_some_and(|n| n.to_string_lossy().contains("library"))
        {
            return Some(path);
        }
    }
    None
}

#[test]
#[ignore]
fn artist_picture_resolves_fast_and_off_drawing_thread_on_100k_songs() {
    let root = turn_with(fixture_music).clone();
    let db = find_library_db(&root.join("data")).expect("the library file");
    let copies: u32 = 330;
    let sql = format!(
        "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM c WHERE n<{copies}) \
         INSERT INTO tracks (source_id, external_id, title, artist, album_id, track_number, disc_number, duration_ms, sample_rate_hz, bit_depth, channels, codec, present, added_at) \
         SELECT source_id, external_id || '#bulk#' || n, title || ' ' || n, artist, album_id, track_number, disc_number, duration_ms, sample_rate_hz, bit_depth, channels, codec, present, added_at FROM tracks, c;"
    );
    let done = std::process::Command::new("sqlite3").arg(&db).arg(&sql).status().expect("sqlite3");
    assert!(done.success(), "sqlite3 bulk insert failed");

    let mut app = app(true, false);
    set_online(&mut app, true, false);
    app.artist_album_dwell = Duration::ZERO;
    open_artists_tab(&mut app);

    let rows = app.page().rows.len();
    let idx = (0..rows)
        .find(|&i| app.item(i).is_some_and(|it| matches!(it, Item::Artist(a) if a.name == "Prolific Band")))
        .expect("Prolific Band");
    app.page().cursor = idx;

    let started = Instant::now();
    let mut ticks = Vec::new();
    let mut resolved = String::new();
    while started.elapsed() < Duration::from_secs(15) {
        let t = Instant::now();
        app.tick();
        let (pic, _, _) = app.beside();
        ticks.push(t.elapsed());
        if pic.ends_with("a_crown.png") {
            resolved = pic;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let total = started.elapsed();
    let max_tick = ticks.iter().copied().max().unwrap_or_default();
    println!(
        "100k-song artist picture resolved in {:?} over {} ticks (max tick+beside {:?}): {}",
        total,
        ticks.len(),
        max_tick,
        resolved
    );
    assert!(resolved.ends_with("a_crown.png"), "did not resolve a_crown.png in 15s");
    assert!(max_tick < Duration::from_millis(50), "drawing/tick thread blocked for {max_tick:?}");
}
