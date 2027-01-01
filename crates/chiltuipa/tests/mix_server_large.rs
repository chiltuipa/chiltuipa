//! Song Swarm on a large made-up Subsonic library: odd/missing genre on the seed, several copies
//! of the same recording, a server sync running while Song Swarm reads, Chilpa's infinite play
//! alongside Song Swarm, and a real shortage on a tiny library with copies.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::settle;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
struct ServerAlbum {
    id: String,
    name: String,
    artist: String,
    genre: String,
    year: i32,
    songs: Vec<(String, String)>,
}

struct SubsonicState {
    albums: Mutex<Vec<ServerAlbum>>,
    wav: Vec<u8>,
    sync_delay_ms: u64,
    hold_sync: AtomicBool,
    page_calls: AtomicUsize,
    sync_seen_busy: AtomicBool,
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\u{1b}' => KeyCode::Esc,
            '\t' => KeyCode::Tab,
            c => KeyCode::Char(c),
        };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn query_param<'a>(path: &'a str, key: &str) -> Option<&'a str> {
    let q = path.split_once('?')?.1;
    q.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then_some(v)
    })
}

fn json_ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn write_wav(mut stream: TcpStream, wav: &[u8], range: Option<(usize, Option<usize>)>, head: bool) {
    let (start, end) = match range {
        Some((s, e)) => (s.min(wav.len()), e.unwrap_or(wav.len() - 1).min(wav.len() - 1)),
        None => (0, wav.len() - 1),
    };
    let slice = if range.is_some() { &wav[start..=end] } else { wav };
    let head_line = if range.is_some() { "HTTP/1.1 206 Partial Content" } else { "HTTP/1.1 200 OK" };
    let extra = if range.is_some() {
        format!("Content-Range: bytes {start}-{end}/{}\r\n", wav.len())
    } else {
        String::new()
    };
    let header = format!(
        "{head_line}\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        slice.len()
    );
    let _ = stream.write_all(header.as_bytes());
    if !head {
        let _ = stream.write_all(slice);
    }
}

fn answer(stream: TcpStream, state: &SubsonicState) {
    let _ = stream.set_nonblocking(false);
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    let _ = reader.read_line(&mut first);
    let mut range = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        if let Some(r) = line.to_lowercase().strip_prefix("range: bytes=") {
            let (a, b) = r.trim().split_once('-').unwrap_or(("0", ""));
            range = Some((a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok()));
        }
    }
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let endpoint = path.split("/rest/").nth(1).unwrap_or("").split(['.', '?']).next().unwrap_or("");
    if endpoint == "stream" || endpoint == "download" {
        write_wav(stream, &state.wav, range, first.starts_with("HEAD"));
        return;
    }
    let mut stream = stream;
    let reply = match endpoint {
        "ping" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","type":"navidrome","serverVersion":"0.54.0"}}"#),
        "getMusicFolders" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","musicFolders":{"musicFolder":[{"id":1,"name":"Music"}]}}}"#),
        "getAlbumList2" | "getAlbumList" => {
            let offset: usize = query_param(path, "offset").and_then(|v| v.parse().ok()).unwrap_or(0);
            let size: usize = query_param(path, "size").and_then(|v| v.parse().ok()).unwrap_or(500);
            let call = state.page_calls.fetch_add(1, Ordering::SeqCst);
            if state.sync_delay_ms > 0 && call > 0 {
                state.sync_seen_busy.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(state.sync_delay_ms));
            }
            if state.hold_sync.load(Ordering::SeqCst) && call > 0 {
                state.sync_seen_busy.store(true, Ordering::SeqCst);
                let limit = Instant::now() + Duration::from_secs(30);
                while state.hold_sync.load(Ordering::SeqCst) && Instant::now() < limit {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            let albums = state.albums.lock().unwrap().clone();
            let slice = if offset < albums.len() {
                let end = (offset + size).min(albums.len());
                &albums[offset..end]
            } else {
                &[]
            };
            let list: Vec<serde_json::Value> = slice
                .iter()
                .map(|a| serde_json::json!({
                    "id": a.id,
                    "name": a.name,
                    "artist": a.artist,
                    "genre": a.genre,
                    "year": a.year,
                    "songCount": a.songs.len(),
                    "duration": a.songs.len() * 45,
                }))
                .collect();
            json_ok(&serde_json::json!({"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album": list}}}).to_string())
        }
        "getAlbum" => {
            let id = query_param(path, "id").unwrap_or("");
            let found = state.albums.lock().unwrap().iter().find(|a| a.id == id).cloned();
            if let Some(a) = found {
                let songs: Vec<serde_json::Value> = a.songs.iter().enumerate().map(|(i, (sid, title))| {
                    serde_json::json!({
                        "id": sid,
                        "title": title,
                        "album": a.name,
                        "artist": a.artist,
                        "albumId": a.id,
                        "genre": a.genre,
                        "year": a.year,
                        "duration": 45,
                        "track": i + 1,
                        "suffix": "wav"
                    })
                }).collect();
                json_ok(&serde_json::json!({"subsonic-response":{"status":"ok","version":"1.16.1","album":{
                    "id": a.id, "name": a.name, "artist": a.artist, "genre": a.genre, "year": a.year, "song": songs
                }}}).to_string())
            } else {
                json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#)
            }
        }
        "getArtists" | "getIndexes" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","artists":{"index":[]},"indexes":{"index":[]}}}"#),
        "getPlaylists" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlists":{"playlist":[]}}}"#),
        "getScanStatus" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","scanStatus":{"scanning":false,"count":1}}}"#),
        "getOpenSubsonicExtensions" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","openSubsonicExtensions":[]}}"#),
        "getCoverArt" => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        "getLicense" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","license":{"valid":true}}}"#),
        _ => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#),
    };
    let _ = stream.write_all(reply.as_bytes());
}

fn spawn_subsonic(state: Arc<SubsonicState>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let s = state.clone();
            std::thread::spawn(move || answer(stream, &s));
        }
    });
    addr
}

fn playable_song(dir: &Path) -> PathBuf {
    let path = dir.join("fixture.wav");
    common::long_wav(&path, &[("TIT2", "Tone"), ("TPE1", "Tone"), ("TPE2", "Tone"), ("TALB", "Tone"), ("TRCK", "1")]);
    path
}

fn setup_server(app: &mut App, address: &str) {
    press(app, "s");
    assert!(app.servers_page.is_some());
    press(app, "a1");
    common::wait(app, "address", |app| app.servers_page.as_ref().is_some_and(|p| p.step.name == "address" && !p.step.busy));
    std::thread::sleep(Duration::from_millis(800));
    press(app, &format!("{address}\n"));
    common::wait(app, "signin", |app| app.servers_page.as_ref().is_some_and(|p| p.step.name == "signin" && !p.step.busy));
    std::thread::sleep(Duration::from_millis(800));
    press(app, "lab\tlab-password\n");
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let ready = app.servers_page.as_ref().is_some_and(|p| !p.step.busy && matches!(p.step.name.as_str(), "libraries" | "password" | "done" | "idle"));
        if ready || !app.library_empty() {
            break;
        }
        app.tick();
        assert!(Instant::now() < until, "server setup stalled: {:?} {}", app.api.server_setup(), app.notice);
        std::thread::sleep(Duration::from_millis(20));
    }
    if app.servers_page.as_ref().is_some_and(|p| p.step.name == "password") {
        press(app, "y");
    }
    if app.servers_page.as_ref().is_some_and(|p| p.step.name == "libraries") {
        press(app, "\n");
    }
    let until = Instant::now() + Duration::from_secs(60);
    while app.library_empty() {
        app.tick();
        assert!(Instant::now() < until, "no synced tracks arrived");
        std::thread::sleep(Duration::from_millis(20));
    }
    if app.servers_page.is_some() {
        press(app, "\u{1b}");
    }
    settle(app, 100, 24);
}

fn large_server_albums() -> Vec<ServerAlbum> {
    let mut albums = vec![
        // Seed song with an odd/rare genre, plus 2 duplicate copies across editions.
        ServerAlbum {
            id: "al_seed".into(),
            name: "First Signal".into(),
            artist: "Harbor Five".into(),
            genre: "Skiffle Beat".into(),
            year: 1974,
            songs: vec![("tr_seed".into(), "Signal Fire".into()), ("tr_hf1".into(), "Harbor Dawn".into())],
        },
        ServerAlbum {
            id: "al_copy1".into(),
            name: "First Signal (Deluxe Edition)".into(),
            artist: "Harbor Five".into(),
            genre: "Skiffle Beat".into(),
            year: 1974,
            songs: vec![("tr_copy1".into(), "Signal Fire (2009 Remaster)".into()), ("tr_hf2".into(), "Harbor Tide".into())],
        },
        ServerAlbum {
            id: "al_copy2".into(),
            name: "Live at Dock".into(),
            artist: "Harbor Five".into(),
            genre: "Skiffle Beat".into(),
            year: 1976,
            songs: vec![("tr_copy2".into(), "Signal Fire - Live".into()), ("tr_hf3".into(), "Harbor Fog".into())],
        },
        ServerAlbum {
            id: "al_hf_extra".into(),
            name: "Harbor Nights".into(),
            artist: "Harbor Five".into(),
            genre: String::new(),
            year: 1978,
            songs: vec![("tr_hf4".into(), "Night Pier".into()), ("tr_hf5".into(), "Low Bell".into())],
        },
    ];
    // 12 other artists of a near genre in the 1970s, and 220 others, of which a quarter is of another near genre.
    for i in 0..12 {
        albums.push(ServerAlbum {
            id: format!("al_70s_{i}"),
            name: format!("Seventies LP {i}"),
            artist: format!("Seventies Band {i}"),
            genre: "Skiffle Synth".into(),
            year: 1970 + (i % 9),
            songs: vec![(format!("tr_70s_{i}"), format!("Seventies Track {i}"))],
        });
    }
    for i in 0..220 {
        let genre = ["Ambient", "Techno", "Classical", "Electric Skiffle"][i % 4];
        albums.push(ServerAlbum {
            id: format!("al_rest_{i}"),
            name: format!("Rest LP {i}"),
            artist: format!("Rest Band {i}"),
            genre: genre.into(),
            year: 1995 + (i % 25) as i32,
            songs: vec![(format!("tr_rest_{i}"), format!("Rest Track {i}"))],
        });
    }
    albums
}

fn swarm_titles(app: &mut App) -> Vec<String> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some(row.title.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

fn new_app_with_servers(dir: &Path) -> App {
    let config = chiltuipa::config::Config::path().expect("a config folder");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(config, "").unwrap();
    let _ = dir;
    let mut app = common::app(false, false);
    app.api.start_servers();
    app.api.use_output("file:capture", false);
    app
}

fn wait_sync_done(app: &mut App) {
    let until = Instant::now() + Duration::from_secs(60);
    while app.api.servers().iter().any(|s| s.syncing) {
        app.tick();
        assert!(Instant::now() < until, "sync never finished");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn subsonic_seed_with_odd_genre_and_copies_fills_25_and_does_not_clash_with_infinite() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "full");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(large_server_albums()),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state);
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);

    // Search for the well-known server song and start a Song Swarm from it.
    press(&mut app, ":search Signal Fire\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let screen = settle(&mut app, 100, 24);
    let list = swarm_titles(&mut app);
    assert_eq!(list.len(), 25, "expected 25 songs, got {}:\n{screen}", list.len());
    assert_eq!(list[0], "Signal Fire");
    // Duplicate copies of the seed count once and never appear again.
    assert!(!list.iter().any(|t| t.contains("2009 Remaster") || t.contains("Live")));
    assert!(screen.contains("widened to"), "{screen}");

    // Turn Chilpa's infinite play on, start playing the Song Swarm, and verify all 25 go into the queue.
    press(&mut app, ":infinite on\n");
    assert!(app.api.infinite());
    press(&mut app, "\n");
    common::wait(&mut app, "swarm plays", |a| a.now.playing && a.now.count >= 25);
    assert_eq!(app.now.count, 25, "full list queued, not 2 or 3");

    // Endless Song Swarm (:swarm WORDS) works alongside Chilpa's infinite play.
    press(&mut app, ":swarm harbor fog\n");
    common::wait(&mut app, "endless swarm plays", |a| a.now.playing && a.now.count >= 25 && a.play_running());
    assert!(app.api.infinite(), "Chilpa setting untouched");
    assert!(app.play_running(), "endless Song Swarm stays active");

    chilpa_api::settle_preferences(Duration::from_secs(10));
}

#[test]
fn server_sync_running_does_not_drop_waiting_song_swarm() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "sync");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(large_server_albums()),
        wav,
        sync_delay_ms: 400,
        hold_sync: AtomicBool::new(true),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state.clone());
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    state.hold_sync.store(false, Ordering::SeqCst);
    wait_sync_done(&mut app);
    state.sync_seen_busy.store(false, Ordering::SeqCst);
    state.hold_sync.store(true, Ordering::SeqCst);

    // Trigger a fresh sync and open a Song Swarm while the server sync is still running.
    let id = app.api.servers()[0].id;
    app.api.sync_server(id);
    let until = Instant::now() + Duration::from_secs(10);
    while !state.sync_seen_busy.load(Ordering::SeqCst) || !app.api.servers().iter().any(|s| s.syncing) {
        app.tick();
        assert!(Instant::now() < until, "server sync never became busy");
        std::thread::sleep(Duration::from_millis(10));
    }
    press(&mut app, ":search Signal Fire\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let screen = settle(&mut app, 100, 24);
    let list = swarm_titles(&mut app);
    assert_eq!(list.len(), 25, "swarm completed during sync:\n{screen}");
    assert!(state.sync_seen_busy.load(Ordering::SeqCst), "server sync was busy during swarm");
    state.hold_sync.store(false, Ordering::SeqCst);
    wait_sync_done(&mut app);

    chilpa_api::settle_preferences(Duration::from_secs(10));
}

/// #451: the library was read for a Song Swarm, a sync runs, and a new album arrives that the reading does not have.
/// Later the album is gone from the server: only then is its song "not in the library any more".
#[test]
fn a_new_album_that_arrives_during_sync_starts_a_song_swarm() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "late");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(large_server_albums()),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state.clone());
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);

    // A first list, so that the library is read before the album is there.
    press(&mut app, ":search Signal Fire\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    settle(&mut app, 100, 24);
    assert_eq!(swarm_titles(&mut app).len(), 25);
    press(&mut app, "\u{1b}");
    settle(&mut app, 100, 24);

    // The next sync brings the album with its first page and is held at the second.
    state.albums.lock().unwrap().insert(0, ServerAlbum {
        id: "al_late".into(),
        name: "Fresh Paint".into(),
        artist: "Newcomer Nine".into(),
        genre: "Skiffle Synth".into(),
        year: 1975,
        songs: vec![("tr_late1".into(), "Wet Varnish".into()), ("tr_late2".into(), "Second Coat".into())],
    });
    state.page_calls.store(0, Ordering::SeqCst);
    state.hold_sync.store(true, Ordering::SeqCst);
    let id = app.api.servers()[0].id;
    app.api.sync_server(id);
    let until = Instant::now() + Duration::from_secs(20);
    while !app.api.albums(500, 0).iter().any(|a| a.title == "Fresh Paint") {
        app.tick();
        assert!(Instant::now() < until, "the new album never arrived");
        std::thread::sleep(Duration::from_millis(10));
    }

    for song in ["Wet Varnish", "Second Coat"] {
        press(&mut app, &format!(":search {song}\n"));
        settle(&mut app, 100, 24);
        press(&mut app, "R");
        let screen = settle(&mut app, 100, 24);
        assert!(app.api.servers().iter().any(|s| s.syncing), "the sync still runs");
        let list = swarm_titles(&mut app);
        assert_eq!(list.len(), 25, "{song}:\n{screen}");
        assert_eq!(list[0], song, "{screen}");
        // Its own genre counts: the twelve songs of that genre are in, with that as the reason.
        assert_eq!(list.iter().filter(|t| t.starts_with("Seventies Track ")).count(), 12, "{list:?}");
        assert!(screen.contains("Same genre (Skiffle Synth)"), "{screen}");
        press(&mut app, "\u{1b}");
        settle(&mut app, 100, 24);
    }
    state.hold_sync.store(false, Ordering::SeqCst);
    wait_sync_done(&mut app);

    // Chilpa keeps the row of a song that the server has no longer; that is no new song.
    press(&mut app, ":search Wet Varnish\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    settle(&mut app, 100, 24);
    assert_eq!(swarm_titles(&mut app)[0], "Wet Varnish");
    state.albums.lock().unwrap().retain(|a| a.id != "al_late");
    sync_through(&mut app, &state, |_| {});
    press(&mut app, "X");
    let screen = settle(&mut app, 100, 24);
    assert!(screen.contains("That song is not in the library any more"), "{screen}");

    chilpa_api::settle_preferences(Duration::from_secs(10));
}

/// Opens the Song Swarm of the song with this id, as `R` on its row does, and gives the screen.
fn swarm_of(app: &mut App, id: i64, len: usize, draw: u64) -> String {
    app.tabs.go(chilpa_api::navigation::Route { screen: chilpa_api::navigation::Screen::Source, id: 0, key: format!("mix:{id}:{len}:{draw}") });
    // The window reads a page when it comes to its tab.
    app.run("nav.nextTab", &serde_json::Value::Null);
    app.run("nav.previousTab", &serde_json::Value::Null);
    settle(app, 100, 24)
}

/// The id of a song by its row, which is there whether Chilpa lists the song or not.
fn id_of(app: &mut App, title: &str) -> Option<i64> {
    let ids: Vec<i64> = (1..2000).collect();
    app.api.track_rows(&ids).into_iter().flatten().find(|row| row.title == title).map(|row| row.id)
}

/// Whether Chilpa lists the song now: what the blacklist hides is not listed.
fn listed(app: &App, id: i64) -> bool {
    app.api.reader().unwrap().snapshot(&chilpa_api::Filter::default(), chilpa_api::TrackOrder::Title).ids.contains(&id)
}

/// #451: two albums arrive while a sync is held. One is of a blocked genre, which Chilpa hides a moment after it came:
/// from then on its song starts no list and is in none, also when a list was started from it before. The song of the
/// other names no artist, and starts one.
#[test]
fn a_new_song_that_the_blacklist_hides_is_in_no_song_swarm_during_sync() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "late-hidden");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(large_server_albums()),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state.clone());
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);
    assert_eq!(app.api.blacklist_toggle_genre("Polka"), Some(true));
    let seed = id_of(&mut app, "Seventies Track 0").expect("the seed");
    swarm_of(&mut app, seed, 25, 1);
    // For five seconds after a change of the blacklist everything that comes has the library read again; later only now and
    // then, and what is read then can have a song that Chilpa has not hidden yet.
    let until = Instant::now() + Duration::from_secs(6);
    while Instant::now() < until {
        app.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
    swarm_of(&mut app, seed, 25, 2);
    assert_eq!(swarm_titles(&mut app).len(), 25);

    let album = |id: &str, name: &str, artist: &str, genre: &str, song: &str| ServerAlbum {
        id: id.into(),
        name: name.into(),
        artist: artist.into(),
        genre: genre.into(),
        year: 1975,
        songs: vec![(format!("tr_{id}"), song.into())],
    };
    state.albums.lock().unwrap().insert(0, album("al_nobody", "Blank Reel", "", "Skiffle Synth", "Blank Label"));
    state.albums.lock().unwrap().insert(0, album("al_polka", "Barn Dance", "Hay Wagon", "Polka", "Barn Stomp"));
    state.page_calls.store(0, Ordering::SeqCst);
    state.hold_sync.store(true, Ordering::SeqCst);
    let server = app.api.servers()[0].id;
    app.api.sync_server(server);
    let until = Instant::now() + Duration::from_secs(20);
    let (polka, nobody) = loop {
        app.tick();
        if let (Some(polka), Some(nobody)) = (id_of(&mut app, "Barn Stomp"), id_of(&mut app, "Blank Label")) {
            break (polka, nobody);
        }
        assert!(Instant::now() < until, "the new songs never arrived");
        std::thread::sleep(Duration::from_millis(5));
    };
    // Chilpa may still list it, and then this is a list; it does not count later. Then Chilpa is told that songs came,
    // as it is every ten seconds of a sync.
    swarm_of(&mut app, polka, 25, 3);
    app.api.mark_library_changed();
    let until = Instant::now() + Duration::from_secs(20);
    while listed(&app, polka) {
        app.tick();
        assert!(Instant::now() < until, "Chilpa never hid the song");
        std::thread::sleep(Duration::from_millis(20));
    }

    let screen = swarm_of(&mut app, polka, 25, 4);
    assert!(screen.contains("That song is not in the library any more"), "{screen}");
    let screen = swarm_of(&mut app, nobody, 100, 5);
    let list = swarm_titles(&mut app);
    assert!(list.len() > 25 && list[0] == "Blank Label", "{list:?}\n{screen}");
    assert!(!list.iter().any(|t| t == "Barn Stomp"), "{list:?}");
    assert!(app.api.servers().iter().any(|s| s.syncing), "the sync still runs");

    state.hold_sync.store(false, Ordering::SeqCst);
    wait_sync_done(&mut app);
    chilpa_api::settle_preferences(Duration::from_secs(10));
}

fn swarm_artists(app: &mut App) -> Vec<String> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some(row.artist.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// The songs of the open list in order, and the one under the cursor.
fn open_list(app: &mut App) -> (Vec<String>, String) {
    let titles = swarm_titles(app);
    let page = app.page();
    let under = match &page.rows {
        Rows::Mixed(items) => items.get(page.cursor).and_then(|i| if let Item::Pick { row, .. } = i { Some(row.title.clone()) } else { None }),
        _ => None,
    };
    (titles, under.unwrap_or_default())
}

/// How many lists were drawn so far, by the file that the next draw steps back from.
fn draws() -> usize {
    let file = chiltuipa::config::Config::path().unwrap().with_file_name("swarm-recent.json");
    let kept: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    kept["lists"].as_array().unwrap().len()
}

/// Thirty more records that fit the seed better than most of what the first list had.
fn add_records(state: &SubsonicState, round: usize) {
    let new = (0..30).map(|i| ServerAlbum {
        id: format!("al_new_{round}_{i}"),
        name: format!("Fresh LP {round} {i}"),
        artist: format!("Fresh Band {round} {i}"),
        genre: "Skiffle Beat".into(),
        year: 1974,
        songs: vec![(format!("tr_new_{round}_{i}"), format!("Fresh Track {round} {i}"))],
    });
    state.albums.lock().unwrap().extend(new);
}

/// One sync from its first request to its end; `each` looks at the window after every tick.
fn sync_through(app: &mut App, state: &SubsonicState, each: impl Fn(&mut App)) {
    let calls = state.page_calls.load(Ordering::SeqCst);
    let id = app.api.servers()[0].id;
    app.api.sync_server(id);
    let until = Instant::now() + Duration::from_secs(60);
    while state.page_calls.load(Ordering::SeqCst) == calls || app.api.servers().iter().any(|s| s.syncing) {
        app.tick();
        each(app);
        assert!(Instant::now() < until, "the sync never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    // What the last batch brought is read, and the open list is looked through.
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until || app.mix_busy() {
        app.tick();
        each(app);
        std::thread::sleep(Duration::from_millis(5));
    }
    settle(app, 100, 24);
    each(app);
}

#[test]
fn an_open_list_keeps_its_songs_through_syncs_until_another_one_is_asked_for() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "stays");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(large_server_albums()),
        wav,
        sync_delay_ms: 50,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state.clone());
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);
    press(&mut app, ":search Signal Fire\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    settle(&mut app, 100, 24);
    press(&mut app, "jjjjj");
    let before = open_list(&mut app);
    assert_eq!(before.0.len(), 25);
    assert_eq!(before.1, before.0[5], "the cursor is on the sixth song");
    let drawn = draws();

    // Syncs that bring songs, with the list open: the same songs, order and cursor after every tick.
    for round in 0..2 {
        add_records(&state, round);
        sync_through(&mut app, &state, |app| assert_eq!(open_list(app), before, "sync {round}"));
    }

    // Saved while a sync runs: the songs that were shown.
    add_records(&state, 2);
    state.sync_seen_busy.store(false, Ordering::SeqCst);
    state.hold_sync.store(true, Ordering::SeqCst);
    let id = app.api.servers()[0].id;
    app.api.sync_server(id);
    let until = Instant::now() + Duration::from_secs(10);
    while !state.sync_seen_busy.load(Ordering::SeqCst) {
        app.tick();
        assert!(Instant::now() < until, "server sync never became busy");
        std::thread::sleep(Duration::from_millis(10));
    }
    press(&mut app, "W");
    settle(&mut app, 100, 24);
    press(&mut app, "\n");
    settle(&mut app, 100, 24);
    let saved = app.api.playlists().into_iter().find(|l| l.name == "Like Signal Fire").expect("the saved list").id;
    let songs: Vec<String> = app.api.playlist_rows(saved).into_iter().map(|row| row.title).collect();
    assert_eq!(songs, before.0);
    assert_eq!(open_list(&mut app), before);
    state.hold_sync.store(false, Ordering::SeqCst);
    wait_sync_done(&mut app);
    settle(&mut app, 100, 24);

    // Left during a sync and opened again.
    press(&mut app, ":playlists\n");
    settle(&mut app, 100, 24);
    add_records(&state, 3);
    sync_through(&mut app, &state, |_| {});
    press(&mut app, "\u{1b}");
    settle(&mut app, 100, 24);
    assert_eq!(open_list(&mut app), before, "the page opened again");
    assert_eq!(draws(), drawn, "the list was drawn again");

    // A song that the server has no longer is taken out; the others and the cursor stay.
    let gone = before.0.iter().find(|t| **t != before.1 && (t.starts_with("Seventies Track") || t.starts_with("Rest Track"))).expect("a record of one song").clone();
    state.albums.lock().unwrap().retain(|a| a.songs.iter().all(|(_, title)| *title != gone));
    sync_through(&mut app, &state, |_| {});
    let rest: Vec<String> = before.0.iter().filter(|t| **t != gone).cloned().collect();
    assert_eq!(open_list(&mut app), (rest, before.1.clone()), "without {gone}");
    assert_eq!(draws(), drawn, "the list was drawn again");

    // Another list is drawn from the library as it is now.
    press(&mut app, "X");
    settle(&mut app, 100, 24);
    let next = swarm_titles(&mut app);
    assert!(next.iter().any(|t| t.starts_with("Fresh Track")), "{next:?}");
    assert_eq!(draws(), drawn + 1);

    chilpa_api::settle_preferences(Duration::from_secs(10));
}

/// Chilpa writes down what the blacklist hides on a thread of its own and tries for a minute and more while a sync keeps
/// the library busy (see `MixState::look_due`). Ten seconds were too few on a slow disk.
const WRITTEN_LATE: Duration = Duration::from_secs(45);

#[test]
fn what_the_blacklist_of_chilpa_hides_is_in_no_list_also_when_it_changes_during_sync() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "blk-sync");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    // Only the Seventies fit, so that each of them is in every list, beside the songs of Harbor Five.
    let mut albums = large_server_albums();
    albums.retain(|a| a.genre != "Electric Skiffle");
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(albums),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state.clone());
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);

    // Confirm "Seventies Band 0" appears before blocking, and prime the cached library.
    press(&mut app, ":search Signal Fire\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    settle(&mut app, 100, 24);
    assert!(swarm_artists(&mut app).iter().any(|a| a == "Seventies Band 0"));
    let all = swarm_artists(&mut app).len();
    assert!((13..25).contains(&all), "all that fit are in it: {all}");
    press(&mut app, "\u{1b}");
    settle(&mut app, 100, 24);

    // Hold a new server sync busy, block "Seventies Band 0" mid-sync, and open a new Song Swarm before sync ends.
    state.sync_seen_busy.store(false, Ordering::SeqCst);
    state.hold_sync.store(true, Ordering::SeqCst);
    let id = app.api.servers()[0].id;
    app.api.sync_server(id);
    let until = Instant::now() + Duration::from_secs(10);
    while !state.sync_seen_busy.load(Ordering::SeqCst) || !app.api.servers().iter().any(|s| s.syncing) {
        app.tick();
        assert!(Instant::now() < until, "server sync never became busy");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(app.api.blacklist_toggle_artist("Seventies Band 0", ""), Some(true));
    press(&mut app, "R");
    let until = Instant::now() + WRITTEN_LATE;
    loop {
        let screen = settle(&mut app, 100, 24);
        let artists = swarm_artists(&mut app);
        if artists.len() == all - 1 && !artists.iter().any(|a| a == "Seventies Band 0") {
            break;
        }
        assert!(Instant::now() < until, "blocked artist leaked into swarm during sync:\n{screen}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app.api.servers().iter().any(|s| s.syncing), "sync should still be active after artist block");

    // Unblocking an artist during sync also takes effect before sync ends.
    press(&mut app, "\u{1b}");
    settle(&mut app, 100, 24);
    assert_eq!(app.api.blacklist_toggle_artist("Seventies Band 0", ""), Some(false));
    press(&mut app, "R");
    let until = Instant::now() + WRITTEN_LATE;
    loop {
        let screen = settle(&mut app, 100, 24);
        let artists = swarm_artists(&mut app);
        if artists.len() == all && artists.iter().any(|a| a == "Seventies Band 0") {
            break;
        }
        assert!(Instant::now() < until, "unblocked artist never returned during sync:\n{screen}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app.api.servers().iter().any(|s| s.syncing), "sync should still be active after artist unblock");

    // Blocking a record during sync removes it before sync ends (even when the library read races the DB write).
    let lp1 = app.api.albums(500, 0).into_iter().find(|a| a.title == "Seventies LP 1").expect("Seventies LP 1").id;
    press(&mut app, "\u{1b}");
    settle(&mut app, 100, 24);
    assert_eq!(app.api.blacklist_album_call("blacklist:block", lp1), Some(true));
    press(&mut app, "R");
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = settle(&mut app, 100, 24);
        let titles = swarm_titles(&mut app);
        if titles.len() == all - 1 && !titles.iter().any(|t| t == "Seventies Track 1") {
            break;
        }
        assert!(Instant::now() < until, "blocked record stayed in swarm during sync:\n{screen}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app.api.servers().iter().any(|s| s.syncing), "sync should still be active after record block");

    // Blocking a genre during sync removes all tracks of that genre before sync ends.
    press(&mut app, "\u{1b}");
    settle(&mut app, 100, 24);
    assert_eq!(app.api.blacklist_toggle_genre("Skiffle Synth"), Some(true));
    press(&mut app, "R");
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = settle(&mut app, 100, 24);
        let titles = swarm_titles(&mut app);
        if titles.len() == all - 12 && !titles.iter().any(|t| t.starts_with("Seventies Track ")) {
            break;
        }
        assert!(Instant::now() < until, "blocked genre stayed in swarm during sync:\n{screen}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app.api.servers().iter().any(|s| s.syncing), "sync should still be active during assertion");
    state.hold_sync.store(false, Ordering::SeqCst);
    wait_sync_done(&mut app);

    chilpa_api::settle_preferences(Duration::from_secs(10));
}

/// Another program that is in the middle of writing to the library.
#[cfg(unix)]
struct Writer(std::process::Child);

#[cfg(unix)]
impl Writer {
    fn on(library: &Path) -> Writer {
        use std::process::{Command, Stdio};
        let child = Command::new("sqlite3").arg(library).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the sqlite3 program is needed for this test");
        let mut writer = Writer(child);
        writer.0.stdin.as_mut().unwrap().write_all(b".bail on\n.timeout 10000\nBEGIN IMMEDIATE;\n.shell echo done\n").unwrap();
        let locked = BufReader::new(writer.0.stdout.as_mut().unwrap()).lines().any(|line| line.unwrap() == "done");
        assert!(locked, "sqlite3 did not get the lock");
        writer
    }
}

#[cfg(unix)]
impl Drop for Writer {
    /// It ends without a commit, and the system takes its lock away.
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Chilpa writes down what the blacklist hides when the library is free, which can be many seconds after the key.
#[cfg(unix)]
#[test]
fn a_record_blocked_while_the_library_is_busy_leaves_the_list_before_the_sync_ends() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "blk-late");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let mut albums = large_server_albums();
    albums.retain(|a| a.genre != "Electric Skiffle");
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(albums),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state.clone());
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);
    press(&mut app, ":search Signal Fire\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    settle(&mut app, 100, 24);
    let all = swarm_titles(&mut app);
    assert!(all.iter().any(|t| t == "Seventies Track 1"), "{all:?}");
    press(&mut app, "\u{1b}");
    settle(&mut app, 100, 24);

    state.sync_seen_busy.store(false, Ordering::SeqCst);
    state.hold_sync.store(true, Ordering::SeqCst);
    let id = app.api.servers()[0].id;
    app.api.sync_server(id);
    let until = Instant::now() + Duration::from_secs(10);
    while !state.sync_seen_busy.load(Ordering::SeqCst) || !app.api.servers().iter().any(|s| s.syncing) {
        app.tick();
        assert!(Instant::now() < until, "server sync never became busy");
        std::thread::sleep(Duration::from_millis(10));
    }

    let writer = Writer::on(&room.dir.join("data/chilpa/library.db"));
    let lp1 = app.api.albums(500, 0).into_iter().find(|a| a.title == "Seventies LP 1").expect("Seventies LP 1").id;
    assert_eq!(app.api.blacklist_album_call("blacklist:block", lp1), Some(true));
    let blocked = Instant::now();
    press(&mut app, "R");
    // Longer than the first seconds, in which every change of the library reads it again.
    while blocked.elapsed() < Duration::from_millis(6500) {
        settle(&mut app, 100, 24);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(swarm_titles(&mut app).iter().any(|t| t == "Seventies Track 1"), "Chilpa could not write yet, so the song is still there");
    drop(writer);
    // Chilpa gives up a request that is held for 20 s, and the sync with it.
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = settle(&mut app, 100, 24);
        let titles = swarm_titles(&mut app);
        if titles.len() == all.len() - 1 && !titles.iter().any(|t| t == "Seventies Track 1") {
            break;
        }
        assert!(Instant::now() < until, "blocked record stayed in swarm:\n{screen}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app.api.servers().iter().any(|s| s.syncing), "the sync should still run");
    state.hold_sync.store(false, Ordering::SeqCst);
    wait_sync_done(&mut app);
    chilpa_api::settle_preferences(Duration::from_secs(10));
}

#[test]
fn tiny_library_with_copies_explains_shortage_in_one_sentence() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "short");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let mut albums = Vec::new();
    for i in 0..8 {
        albums.push(ServerAlbum {
            id: format!("al_c_{i}"),
            name: format!("Edition {i}"),
            artist: "Solo Band".into(),
            genre: "Folk".into(),
            year: 1972,
            songs: vec![(format!("tr_c_{i}"), format!("Same Song (Edition {i})"))],
        });
    }
    for i in 0..3 {
        albums.push(ServerAlbum {
            id: format!("al_o_{i}"),
            name: format!("Other {i}"),
            artist: format!("Other {i}"),
            genre: "Folk".into(),
            year: 1972,
            songs: vec![(format!("tr_o_{i}"), format!("Distinct Song {i}"))],
        });
    }
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(albums),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state);
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);

    press(&mut app, ":search Same Song\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let screen = settle(&mut app, 100, 24);
    let list = swarm_titles(&mut app);
    assert_eq!(list.len(), 4, "1 + 3 distinct songs, copies collapsed:\n{screen}");
    assert!(app.notice.contains("the library has only 4 distinct songs"), "{}", app.notice);

    chilpa_api::settle_preferences(Duration::from_secs(10));
}

#[test]
fn a_song_without_a_genre_gives_a_short_list_that_says_why_and_what_helps() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "no-genre");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let album = |id: &str, name: &str, artist: &str, genre: &str, title: &str| ServerAlbum {
        id: format!("al_{id}"),
        name: name.into(),
        artist: artist.into(),
        genre: genre.into(),
        year: 1992,
        songs: vec![(format!("tr_{id}"), title.into())],
    };
    // Thirty others, all of the same year: that alone brings none of them in.
    let mut albums = vec![album("t1", "The Tonic", "Doc Tre", "", "Tonic Intro"), album("t2", "Second Tonic", "Doc Tre", "", "Tonic Two")];
    albums.extend((0..30).map(|i| album(&format!("o{i}"), &format!("Nineties LP {i}"), &format!("Nineties Band {i}"), ["Rap", "Jazz", "Pop"][i % 3], &format!("Nineties Track {i}"))));
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(albums),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state);
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);

    press(&mut app, ":search Tonic Intro\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let screen = settle(&mut app, 100, 24);
    assert_eq!(swarm_titles(&mut app), ["Tonic Intro", "Tonic Two"], "{screen}");
    assert!(app.notice.contains("2 songs fit; the song has no genre tag, and a tag would bring in more"), "{}", app.notice);

    chilpa_api::settle_preferences(Duration::from_secs(10));
}

#[test]
fn a_short_list_says_when_only_the_limits_kept_fitting_songs_out() {
    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "limits");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    // Four jazz records of ten songs, each by another artist, and one song that does not fit.
    let mut albums: Vec<ServerAlbum> = ["Amber", "Cobalt", "Crimson", "Olive"]
        .iter()
        .map(|name| ServerAlbum {
            id: format!("al_{name}"),
            name: format!("{name} Sessions"),
            artist: format!("{name} Quartet"),
            genre: "Jazz".into(),
            year: 1961,
            songs: (0..10).map(|n| (format!("tr_{name}_{n}"), if (*name, n) == ("Amber", 0) { "Lantern Walk".into() } else { format!("{name} Tune {n}") })).collect(),
        })
        .collect();
    albums.push(ServerAlbum { id: "al_polka".into(), name: "Polka Night".into(), artist: "Village Band".into(), genre: "Polka".into(), year: 1961, songs: vec![("tr_polka".into(), "Village Polka".into())] });
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(albums),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state);
    let mut app = new_app_with_servers(&room.dir);
    setup_server(&mut app, &address);
    wait_sync_done(&mut app);

    press(&mut app, ":search Lantern Walk\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    let screen = settle(&mut app, 100, 24);
    // The ten of the starting song's artist and two of each other record; 24 more would fit.
    let list = swarm_titles(&mut app);
    assert_eq!(list.len(), 16, "{list:?}\n{screen}");
    assert!(!list.iter().any(|t| t == "Village Polka"), "{list:?}");
    assert!(app.notice.contains("16 songs fit; the limit for each artist and album left out more songs that fit"), "{}", app.notice);
    assert!(!app.notice.contains("no more fitting music"), "{}", app.notice);

    chilpa_api::settle_preferences(Duration::from_secs(10));
}

#[cfg(unix)]
#[test]
fn server_sync_running_in_player_does_not_drop_waiting_song_swarm() {
    use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
    use chilpa_chiltuipa_remote::{read_frame, write_frame, Change, Message, RepeatMode, ServerState, Transport, CURRENT};
    use chiltuipa::app::Playback;
    use chiltuipa::player::client::RemotePlayer;
    use std::os::unix::fs::PermissionsExt;

    struct Lock;
    impl HoldsProfileLock for Lock {}

    chilpa_api::settle_preferences(Duration::from_secs(10));
    let room = common::room("swarm-srv", "win-sync");
    let wav = std::fs::read(playable_song(&room.dir)).unwrap();
    let state = Arc::new(SubsonicState {
        albums: Mutex::new(large_server_albums()),
        wav,
        sync_delay_ms: 0,
        hold_sync: AtomicBool::new(false),
        page_calls: AtomicUsize::new(0),
        sync_seen_busy: AtomicBool::new(false),
    });
    let address = spawn_subsonic(state);
    let server_id = {
        let mut seed_app = new_app_with_servers(&room.dir);
        setup_server(&mut seed_app, &address);
        wait_sync_done(&mut seed_app);
        seed_app.api.servers()[0].id
    };
    chilpa_api::settle_preferences(Duration::from_secs(10));

    let sock_dir = room.dir.join("sock");
    std::fs::create_dir_all(&sock_dir).unwrap();
    std::fs::set_permissions(&sock_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let paths = SocketPaths::new(Some(&sock_dir), "test").unwrap();
    let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
    let connect = std::thread::spawn(move || RemotePlayer::connect(&paths, "test", Duration::from_secs(10)));
    let mut s = listener.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Hello { .. })));
    write_frame(&mut s, &Message::Welcome { protocol: CURRENT, build: "t".into(), player_run: 1, library: None }).unwrap();
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Subscribe { .. })));
    let transport = Transport { playing: false, paused: false, position_ms: 0, rate_milli: 1000 };
    write_frame(
        &mut s,
        &Message::SnapshotBegin {
            seq: 0,
            now_playing: None,
            transport,
            volume: 500,
            outputs: vec![],
            library_rev: 1,
            queue_len: 0,
            current: None,
            shuffle: false,
            stop_after: false,
            repeat: RepeatMode::Off,
            sound: Default::default(),
            server_setup: Default::default(),
            servers: vec![ServerState { id: server_id, syncing: true, reachable: true, state: "syncing".into() }],
        },
    )
    .unwrap();
    write_frame(&mut s, &Message::SnapshotEnd).unwrap();
    let player = connect.join().unwrap().expect("connected");

    // Attached window does not call start_servers(); only the player reports syncing.
    let mut win_api = chiltuipa::services::new_facade();
    win_api.use_output("file:capture", false);
    win_api.clear_queue();
    let mut app = App::with_playback(win_api, common::terminal(false, false), true, Playback::remote(player));
    settle(&mut app, 100, 24);
    assert!(!app.api.servers().iter().any(|srv| srv.syncing), "window facade should not sync on its own");

    press(&mut app, ":search Signal Fire\n");
    settle(&mut app, 100, 24);
    press(&mut app, "R");
    assert!(app.mix_busy(), "swarm started reading");

    // While the Song Swarm is still reading, the player reports sync progress library_rev bumps
    // (volume changes act as ordered markers on the same stream so we know each rev arrived).
    write_frame(&mut s, &Message::Change { seq: 1, change: Change::LibraryChanged { rev: 2 } }).unwrap();
    write_frame(&mut s, &Message::Change { seq: 2, change: Change::Volume { volume: 520 } }).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while app.volume.percent != 52 {
        app.tick();
        assert!(Instant::now() < until, "player library_rev 2 never arrived");
        std::thread::sleep(Duration::from_millis(10));
    }

    // Another library_rev bump while finishing/reading must still let the Song Swarm finish.
    write_frame(&mut s, &Message::Change { seq: 3, change: Change::LibraryChanged { rev: 3 } }).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while swarm_titles(&mut app).len() != 25 {
        app.tick();
        assert!(Instant::now() < until, "waiting Song Swarm never finished:\n{}", settle(&mut app, 100, 24));
        std::thread::sleep(Duration::from_millis(20));
    }
    let list = swarm_titles(&mut app);
    assert_eq!(list.len(), 25);
    assert_eq!(list[0], "Signal Fire");
    assert!(!app.mix_busy(), "swarm is ready");

    // Once Ready, a further library_rev bump while still syncing keeps the list without restarting.
    press(&mut app, "jjj");
    let before = open_list(&mut app);
    let drawn = draws();
    write_frame(&mut s, &Message::Change { seq: 4, change: Change::LibraryChanged { rev: 4 } }).unwrap();
    write_frame(&mut s, &Message::Change { seq: 5, change: Change::Volume { volume: 540 } }).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while app.volume.percent != 54 {
        app.tick();
        assert!(!app.mix_busy(), "Song Swarm must not be restarted while player server sync runs");
        assert!(Instant::now() < until, "player library_rev 4 never arrived");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!app.mix_busy(), "Song Swarm must not be restarted while player server sync runs");
    assert_eq!(swarm_titles(&mut app).len(), 25);
    // The batches of a sync change nothing in the list that is open (#473).
    for batch in 0..4 {
        write_frame(&mut s, &Message::Change { seq: 6 + batch * 2, change: Change::LibraryChanged { rev: 5 + batch } }).unwrap();
        write_frame(&mut s, &Message::Change { seq: 7 + batch * 2, change: Change::Volume { volume: 550 + 10 * batch as u16 } }).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while u64::from(app.volume.percent) != 55 + batch {
            app.tick();
            assert_eq!(open_list(&mut app), before, "batch {batch}");
            assert!(Instant::now() < until, "player library_rev {} never arrived", 5 + batch);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert_eq!(draws(), drawn, "the list was drawn again");

    chilpa_api::settle_preferences(Duration::from_secs(10));
}
