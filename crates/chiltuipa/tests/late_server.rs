//! A music server that answers late, gives covers late or never, or goes away (#286): the window stays usable, says what
//! is missing in words, asks for nothing without end, and shows what comes without a key. The server is a small
//! OpenSubsonic one of this test on 127.0.0.1; the window and Chilpa's sync are the real ones.
#![cfg(unix)]

mod common;

use chiltuipa::app::{App, Item, Rows};
use chiltuipa::reader::{Reader, Wanted};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The records of the server, by the name of their cover. The covers are asked for one after the other in this order,
/// so the late one is last and holds up no other.
const RECORDS: [&str; 5] = ["Fine", "Gone", "Broken", "Failing", "Late"];

/// Chilpa asks for a cover a server cannot give now at most this often in all (its `COVER_TRIES`).
const TRIES: usize = 5;

#[derive(Default)]
struct State {
    /// What is not answered yet.
    held: BTreeSet<String>,
    /// How often each thing was asked for.
    asked: BTreeMap<String, usize>,
    ends: bool,
}

/// The server; it ends with its owner.
struct Server {
    base: String,
    state: Arc<(Mutex<State>, Condvar)>,
    door: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state: Arc<(Mutex<State>, Condvar)> = Arc::default();
        let shared = Arc::clone(&state);
        let door = std::thread::spawn(move || {
            while !shared.0.lock().unwrap().ends {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let shared = Arc::clone(&shared);
                        std::thread::spawn(move || answer(stream, &shared));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Server { base, state, door: Some(door) }
    }

    fn hold(&self, what: &str) {
        self.state.0.lock().unwrap().held.insert(what.into());
    }

    fn release(&self, what: &str) {
        self.state.0.lock().unwrap().held.remove(what);
        self.state.1.notify_all();
    }

    fn asked(&self, what: &str) -> usize {
        self.state.0.lock().unwrap().asked.get(what).copied().unwrap_or(0)
    }

    /// Nothing listens at its address when this returns.
    fn stop(&mut self) {
        self.state.0.lock().unwrap().ends = true;
        self.state.1.notify_all();
        if let Some(door) = self.door.take() {
            door.join().unwrap();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn answer(mut stream: TcpStream, state: &(Mutex<State>, Condvar)) {
    // A socket takes the listener's mode over on some systems.
    let _ = stream.set_nonblocking(false);
    let mut lines = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    let _ = lines.read_line(&mut first);
    let mut line = String::new();
    while lines.read_line(&mut line).unwrap_or(0) > 2 {
        line.clear();
    }
    let path = first.split_whitespace().nth(1).unwrap_or_default();
    let call = path.split("/rest/").nth(1).unwrap_or_default().split(['.', '?']).next().unwrap_or_default();
    let id = path.split(['?', '&']).find_map(|part| part.strip_prefix("id=")).unwrap_or_default();
    let what = if call == "getCoverArt" { id } else { call };
    let mut now = state.0.lock().unwrap();
    *now.asked.entry(what.into()).or_default() += 1;
    while now.held.contains(what) && !now.ends {
        now = state.1.wait(now).unwrap();
    }
    drop(now);
    let (status, kind, body) = if call == "getCoverArt" { cover(id) } else { ("200 OK", "application/json", said(call, id)) };
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(&body);
}

fn cover(id: &str) -> (&'static str, &'static str, Vec<u8>) {
    match id {
        "Fine" | "Late" => {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(64, 64, image::Rgb([200, 90, 40])).write_to(&mut png, image::ImageFormat::Png).unwrap();
            ("200 OK", "image/png", png.into_inner())
        }
        "Broken" => ("200 OK", "image/png", b"this is not a picture".to_vec()),
        "Failing" => ("500 Internal Server Error", "text/plain", b"not now".to_vec()),
        _ => ("404 Not Found", "text/plain", b"no cover".to_vec()),
    }
}

fn record(name: &str) -> Value {
    json!({"id": name, "name": format!("{name} Cover"), "artist": format!("{name} Band"), "coverArt": name, "songCount": 1, "duration": 180})
}

fn said(call: &str, id: &str) -> Vec<u8> {
    let mut answer = json!({"status": "ok", "version": "1.16.1", "type": "navidrome", "serverVersion": "0.66.0"});
    let more = match call {
        "getOpenSubsonicExtensions" => json!({"openSubsonicExtensions": []}),
        "getMusicFolders" => json!({"musicFolders": {"musicFolder": [{"id": 1, "name": "Music"}]}}),
        "getScanStatus" => json!({"scanStatus": {"scanning": false, "count": RECORDS.len()}}),
        "getAlbumList2" => json!({"albumList2": {"album": RECORDS.map(record)}}),
        "getAlbum" => {
            let mut album = record(id);
            album["song"] = json!([{"id": format!("song-{id}"), "title": format!("{id} Song"), "album": format!("{id} Cover"), "artist": format!("{id} Band"), "albumId": id, "duration": 180, "track": 1, "suffix": "wav"}]);
            json!({"album": album})
        }
        "getPlaylists" => json!({"playlists": {"playlist": []}}),
        _ => json!({}),
    };
    for (key, value) in more.as_object().unwrap() {
        answer[key] = value.clone();
    }
    json!({"subsonic-response": answer}).to_string().into_bytes()
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// Runs the window until `done`, without a key.
fn until(app: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done(app) {
        app.tick();
        assert!(Instant::now() < end, "never: {what}; notice {:?}", app.notice);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The window on the list of albums.
fn albums() -> App {
    let mut app = app(true, true);
    // A cover that arrives is looked for at every draw, not after a while.
    app.standin_kept = Duration::ZERO;
    settle(&mut app, 120, 40);
    assert!(matches!(app.page().rows, Rows::Albums(_)), "the albums come first in these tests");
    app
}

/// Adds the server as "Shelf"; its first sync starts and is not waited for.
fn add(app: &mut App, server: &Server) {
    app.api.start_servers();
    app.api.setup_server("subsonic");
    app.api.setup_address(&server.base);
    until(app, "the address", |app| app.api.server_setup().step == "signin");
    app.api.setup_sign_in("user", "pass", false);
    until(app, "the sign-in", |app| app.api.server_setup().step == "libraries");
    let all: Vec<String> = app.api.server_setup().choices.iter().map(|choice| choice.0.clone()).collect();
    app.api.setup_label("Shelf");
    assert!(app.api.setup_finish(&all), "{}", app.api.server_setup().error);
}

/// The catalogue is in the library and no sync runs.
fn synced(app: &mut App) -> bool {
    app.api.servers().first().is_some_and(|server| !server.syncing && server.tracks == RECORDS.len())
}

/// Puts the cursor on the record `title`.
fn on_record(app: &mut App, title: &str) {
    settle(app, 120, 40);
    let count = app.page().rows.len();
    let at = (0..count).find(|at| matches!(app.item(*at), Some(Item::Album(album)) if album.title == title)).unwrap_or_else(|| panic!("no {title:?} in {count} rows"));
    app.page().cursor = at;
}

fn drawn(app: &App, path: &str) -> bool {
    !path.is_empty() && app.drawn.iter().any(|(shown, at)| shown == path && !at.is_empty())
}

#[test]
fn while_the_server_does_not_answer_the_window_is_usable_and_then_shows_its_records() {
    let _turn = turn();
    let server = Server::start();
    let mut app = albums();
    server.hold("getAlbumList2");
    add(&mut app, &server);
    until(&mut app, "the question for the records", |_| server.asked("getAlbumList2") > 0);

    let began = Instant::now();
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains("Morning Field") && !screen.contains("Late Cover"), "{screen}");
    on_record(&mut app, "Morning Field");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains("Lark"), "a record of the disk opens meanwhile\n{screen}");
    press(&mut app, KeyCode::Esc);
    app.open_servers();
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains("Shelf") && screen.contains("syncing"), "the page says that it is on its way\n{screen}");
    press(&mut app, KeyCode::Esc);
    // The answer is held for as long as this test likes: whoever waits for it waits until Chilpa gives up (20 s).
    assert!(began.elapsed() < Duration::from_secs(15), "the window waited for the server: {:?}", began.elapsed());
    assert_eq!(server.asked("getAlbumList2"), 1, "asked again while the first question is open");

    server.release("getAlbumList2");
    until(&mut app, "the records, without a key", |app| settle(app, 120, 40).contains("Late Cover"));
    until(&mut app, "the end of the sync", synced);
    until(&mut app, "the last cover", |_| server.asked("Late") > 0);
}

#[test]
fn covers_that_come_late_or_never_leave_a_word_and_are_not_asked_for_without_end() {
    let _turn = turn();
    let server = Server::start();
    let mut app = albums();
    server.hold("Late");
    add(&mut app, &server);
    until(&mut app, "the sync", synced);
    until(&mut app, "the question for the late cover", |_| server.asked("Late") > 0);

    // On its way: the place says that there is none, and the page is at rest.
    on_record(&mut app, "Late Cover");
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains("no cover"), "an empty place without a word\n{screen}");
    server.release("Late");
    until(&mut app, "the late cover, without a key", |app| {
        settle(app, 120, 40);
        let path = app.beside().0;
        drawn(app, &path)
    });

    on_record(&mut app, "Fine Cover");
    let screen = settle(&mut app, 120, 40);
    let path = app.beside().0;
    assert!(Path::new(&path).is_file() && drawn(&app, &path), "{path:?}\n{screen}");
    for name in ["Gone", "Broken", "Failing"] {
        on_record(&mut app, &format!("{name} Cover"));
        let screen = settle(&mut app, 120, 40);
        assert!(screen.contains("no cover"), "{name}: an empty place without a word\n{screen}");
    }

    // More syncs than Chilpa tries: what the server does not have is asked for once, what fails a few times.
    let id = app.api.servers()[0].id;
    for _ in 0..TRIES + 3 {
        let before = server.asked("getPlaylists");
        app.api.sync_server(id);
        until(&mut app, "a further sync", |app| server.asked("getPlaylists") > before && synced(app));
    }
    until(&mut app, "the failing cover, asked for again", |_| server.asked("Failing") > 1);
    for _ in 0..50 {
        app.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(server.asked("Failing") <= TRIES, "asked for {} times", server.asked("Failing"));
    for name in ["Fine", "Gone", "Broken", "Late"] {
        assert_eq!(server.asked(name), 1, "the cover {name}");
    }
}

/// The lines a sentence for the screen reader stands in, as they are drawn now.
fn sentence(app: &mut App) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(120, 40)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let place = app.reader.place;
    common::text(screen.backend()).lines().skip(place.y.into()).take(place.height.into()).map(str::trim).collect::<Vec<_>>().join(" ").trim().to_string()
}

#[test]
fn a_screen_reader_hears_the_record_and_nothing_more_when_its_cover_comes() {
    let _turn = turn();
    let server = Server::start();
    let mut app = albums();
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    server.hold("Late");
    add(&mut app, &server);
    until(&mut app, "the sync", synced);
    until(&mut app, "the question for the late cover", |_| server.asked("Late") > 0);
    // To the record by letters: after an arrow key a screen reader speaks the line itself and the sentence stays empty.
    on_record(&mut app, "Late Cover");
    let at = app.page().cursor;
    let (away, back) = if at > 0 { ('k', 'j') } else { ('j', 'k') };
    for key in [away, back] {
        press(&mut app, KeyCode::Char(key));
        settle(&mut app, 120, 40);
    }
    assert_eq!(app.page().cursor, at);
    let words = sentence(&mut app);
    assert!(words.contains("Late Cover") && words.contains("Late Band"), "{words:?}");

    server.release("Late");
    until(&mut app, "the late cover", |app| !app.beside().0.is_empty());
    settle(&mut app, 120, 40);
    assert_eq!(sentence(&mut app), words, "the sentence moved without a key");
}

#[test]
fn a_server_that_went_away_is_named_and_the_music_of_the_disk_plays() {
    let _turn = turn();
    let mut server = Server::start();
    let mut app = albums();
    add(&mut app, &server);
    until(&mut app, "the sync", synced);
    until(&mut app, "the last cover", |_| server.asked("Late") > 0);
    server.stop();

    on_record(&mut app, "Fine Cover");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains("Fine Song"), "what was read stays\n{screen}");
    press(&mut app, KeyCode::Enter);
    let said = chiltuipa::reach::down_notice("Shelf");
    until(&mut app, "the word about the server", |app| app.notice == said);
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains("Shelf does not accept a connection") && !screen.contains("127.0.0.1"), "{screen}");
    assert!(!app.now.playing, "{:?}", app.now);

    press(&mut app, KeyCode::Esc);
    on_record(&mut app, "Morning Field");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 120, 40);
    press(&mut app, KeyCode::Enter);
    until(&mut app, "a song of the disk", |app| app.now.playing && app.now.title == "Dew");
}
