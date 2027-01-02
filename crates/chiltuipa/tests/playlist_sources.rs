//! Changing the playlists of a music server and of a plugin: a delete asks first and names where it deletes, goes
//! there, and is called done only when the playlist is gone; a playlist a plugin lets the listener change takes songs,
//! lets one go and gets a new name. The server is a small OpenSubsonic one of this test on 127.0.0.1, the plugin a small script; the
//! window, Chilpa's sync and its writers are the real ones.
#![cfg(unix)]

mod common;

use chiltuipa::app::{App, Item};
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    /// The playlist is not there any more.
    deleted: bool,
    /// The server answers that this user may not delete it.
    refuses: bool,
    /// The server keeps its answer to `updatePlaylist` back.
    holds: bool,
    /// How many times it was asked to change the playlist.
    updates: usize,
    /// The name it was given last.
    name: Option<String>,
    /// The ids it was asked to delete.
    asked: Vec<String>,
    ends: bool,
}

/// The server; it ends with its owner.
struct Server {
    base: String,
    state: Arc<Mutex<State>>,
    door: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state: Arc<Mutex<State>> = Arc::default();
        let shared = Arc::clone(&state);
        let door = std::thread::spawn(move || {
            while !shared.lock().unwrap().ends {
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

    fn asked(&self) -> Vec<String> {
        self.state.lock().unwrap().asked.clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.state.lock().unwrap().ends = true;
        if let Some(door) = self.door.take() {
            let _ = door.join();
        }
    }
}

fn answer(mut stream: TcpStream, state: &Mutex<State>) {
    // A socket takes the listener's mode over on some systems.
    let _ = stream.set_nonblocking(false);
    let mut lines = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    let _ = lines.read_line(&mut first);
    let mut line = String::new();
    while lines.read_line(&mut line).unwrap_or(0) > 2 {
        line.clear();
    }
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let call = path.split("/rest/").nth(1).unwrap_or("").split(['.', '?']).next().unwrap_or("");
    let id = path.split(['?', '&']).find_map(|part| part.strip_prefix("id=")).unwrap_or("").to_string();
    if call == "updatePlaylist" {
        let mut now = state.lock().unwrap();
        now.updates += 1;
        now.name = path.split(['?', '&']).find_map(|part| part.strip_prefix("name=")).map(str::to_string).or(now.name.take());
        while now.holds && !now.ends {
            drop(now);
            std::thread::sleep(Duration::from_millis(5));
            now = state.lock().unwrap();
        }
    }
    let body = said(call, id, &mut state.lock().unwrap()).to_string();
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

fn said(call: &str, id: String, state: &mut State) -> Value {
    let song = json!({"id": "tr1", "title": "First Song", "album": "First Record", "artist": "First Band", "albumId": "al1", "duration": 180, "track": 1, "suffix": "wav"});
    let record = json!({"id": "al1", "name": "First Record", "artist": "First Band", "songCount": 1, "duration": 180});
    let name = state.name.as_deref().unwrap_or("Server Mix");
    let mut answer = json!({"status": "ok", "version": "1.16.1", "type": "navidrome", "serverVersion": "0.66.0"});
    let more = match call {
        "getOpenSubsonicExtensions" => json!({"openSubsonicExtensions": []}),
        "getMusicFolders" => json!({"musicFolders": {"musicFolder": [{"id": 1, "name": "Music"}]}}),
        "getScanStatus" => json!({"scanStatus": {"scanning": false, "count": 1}}),
        "getAlbumList2" => json!({"albumList2": {"album": [record]}}),
        "getAlbum" => {
            let mut album = record;
            album["song"] = json!([song]);
            json!({"album": album})
        }
        "getPlaylists" if state.deleted => json!({"playlists": {"playlist": []}}),
        "getPlaylists" => json!({"playlists": {"playlist": [{"id": "pl1", "name": name, "owner": "user", "songCount": 1}]}}),
        "getPlaylist" => json!({"playlist": {"id": "pl1", "name": name, "owner": "user", "entry": [song]}}),
        "deletePlaylist" => {
            state.asked.push(id);
            if state.refuses {
                json!({"status": "failed", "error": {"code": 50, "message": "not yours"}})
            } else {
                state.deleted = true;
                json!({})
            }
        }
        _ => json!({}),
    };
    for (key, value) in more.as_object().unwrap() {
        answer[key] = value.clone();
    }
    json!({"subsonic-response": answer})
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

/// Runs the window until `done`, without a key.
fn until(app: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let end = Instant::now() + Duration::from_secs(40);
    while !done(app) {
        app.tick();
        assert!(Instant::now() < end, "never: {what}; notice {:?}, error {:?}", app.notice, app.now.error);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn number(app: &mut App, name: &str) -> Option<i64> {
    app.api.cached_playlists().into_iter().find(|list| list.name == name).map(|list| list.id)
}

/// The window on the list of playlists, with the cursor on `name`.
fn on_list(app: &mut App, name: &str) {
    press(app, ":playlists\n");
    settle(app, 100, 30);
    let count = app.page().rows.len();
    let at = (0..count).find(|at| matches!(app.item(*at), Some(Item::Playlist { name: here, .. }) if here == name)).unwrap_or_else(|| panic!("{name} is not on the list"));
    app.page().cursor = at;
}

/// The window with the server "Shelf" and its playlist "Server Mix".
fn with_server(server: &Server) -> (App, i64) {
    let mut app = app(false, false);
    app.api.start_servers();
    app.api.setup_server("subsonic");
    app.api.setup_address(&server.base);
    until(&mut app, "the address", |app| app.api.server_setup().step == "signin");
    app.api.setup_sign_in("user", "pass", false);
    until(&mut app, "the sign-in", |app| app.api.server_setup().step == "libraries");
    let all: Vec<String> = app.api.server_setup().choices.iter().map(|choice| choice.0.clone()).collect();
    app.api.setup_label("Shelf");
    assert!(app.api.setup_finish(&all), "{}", app.api.server_setup().error);
    until(&mut app, "the sync", |app| app.api.servers().first().is_some_and(|server| !server.syncing && server.tracks == 1) && number(app, "Server Mix").is_some());
    let id = number(&mut app, "Server Mix").unwrap();
    (app, id)
}

#[test]
fn a_playlist_of_a_server_is_deleted_there_after_a_question_that_names_the_server() {
    let _turn = turn();
    let server = Server::start();
    let (mut app, id) = with_server(&server);
    on_list(&mut app, "Server Mix");
    press(&mut app, "l");
    settle(&mut app, 100, 30);
    assert!(app.api.playlist(id).is_some_and(|list| list.writable));

    press(&mut app, "D");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Delete Server Mix on Shelf? y deletes it there, n keeps it"), "{screen}");
    press(&mut app, "n");
    assert_eq!(app.notice, "Kept Server Mix");
    assert!(server.asked().is_empty(), "no was a yes");

    press(&mut app, "D");
    settle(&mut app, 100, 30);
    press(&mut app, "y");
    assert_eq!(app.notice, "Asked Shelf to delete Server Mix; it leaves the list once it is gone there");
    until(&mut app, "the word that it is gone", |app| app.notice == "Deleted the playlist Server Mix");
    assert_eq!(server.asked(), ["pl1"]);
    assert!(app.api.playlist(id).is_none());
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("No playlists yet") && !screen.contains("That playlist is gone") && !screen.contains("First Song"), "the page of the playlist is left\n{screen}");
}

#[test]
fn a_server_that_refuses_keeps_the_playlist_and_nothing_says_deleted() {
    let _turn = turn();
    let server = Server::start();
    let (mut app, id) = with_server(&server);
    server.state.lock().unwrap().refuses = true;
    on_list(&mut app, "Server Mix");
    press(&mut app, "D");
    settle(&mut app, 100, 30);
    press(&mut app, "y");
    until(&mut app, "the refusal", |app| app.now.error.contains("Shelf did not take the change to the playlist"));
    for _ in 0..150 {
        app.tick();
        assert!(!app.notice.contains("Deleted"), "{}", app.notice);
        std::thread::sleep(Duration::from_millis(10));
    }
    // The screen reader mode says the notice before the error: it must not stand at "Asked ...".
    assert!(app.notice.contains("Shelf did not take the change to the playlist"), "{}", app.notice);
    assert_eq!(server.asked(), ["pl1"]);
    assert!(app.api.playlist(id).is_some());
}

#[test]
fn a_second_change_is_not_called_sent_while_the_first_is_on_its_way() {
    let _turn = turn();
    let server = Server::start();
    let (mut app, id) = with_server(&server);
    server.state.lock().unwrap().holds = true;
    on_list(&mut app, "Server Mix");
    press(&mut app, ":playlist rename Renamed\n");
    assert_eq!(app.notice, "Sent rename to Renamed to the server");
    until(&mut app, "the first change at the server", |_| server.state.lock().unwrap().updates == 1);

    const WHY: &str = "That playlist's server cannot take changes now";
    app.notice.clear();
    press(&mut app, ":playlist rename Third\n");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains(WHY) && !screen.contains("Sent rename") && !app.notice.contains("Sent rename"), "{}\n{screen}", app.notice);
    press(&mut app, "\u{1b}");

    on_list(&mut app, "Server Mix");
    press(&mut app, "D");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Delete Server Mix on Shelf?"), "{screen}");
    press(&mut app, "y");
    assert_eq!(app.notice, WHY);

    // The first one arrives, and only that one was sent.
    server.state.lock().unwrap().holds = false;
    until(&mut app, "the new name", |app| number(app, "Renamed") == Some(id));
    assert!(server.asked().is_empty(), "the refused delete went out");
    assert_eq!(server.state.lock().unwrap().updates, 1, "the refused rename went out");
}

#[cfg(target_os = "linux")]
mod plugin {
    use super::*;
    use chiltuipa::app::Rows;
    use std::os::unix::fs::PermissionsExt;

    const ID: &str = "com.test.playlists";

    /// A plugin with a playlist of the listener's ("Mine", one song) and one they follow ("Followed", one other song).
    fn install() {
        let folder = chilpa_api::Chilpa::plugins_dir().join(ID);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{ID}","name":"Fixture","version":"0.1.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{{"type":"register_source"}},{{"type":"register_panel"}}]}}"#)).unwrap();
        let script = r##"#!/usr/bin/bash
one='{"kind":"track","ref":"track:one","member":"m1","title":"Own Song","artist":"Fixture Band","album":"Fixture Record","duration_ms":30000}'
two='{"kind":"track","ref":"track:two","member":"m2","title":"Other Song","artist":"Fixture Band","album":"Fixture Record","duration_ms":30000}'
songs="$one"; count=1; gone=''; name='Mine'
while IFS= read -r line; do
 id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
 method=$(printf '%s' "$line" | sed -E 's/.*"method":"([^"]*)".*/\1/')
 mine='{"kind":"playlist","ref":"playlist:mine","title":"'$name'","description":"kept","public":true,"editable":true,"tracks":'$count'}'
 followed='{"kind":"playlist","ref":"playlist:followed","title":"Followed","editable":false,"tracks":1}'
 result='{}'
 case "$method" in
 initialize) result='{"protocol":1,"capabilities":{"search":true,"pages":true,"audio":true,"library":["playlists"],"playlist_edit":true},"name":"Fixture"}' ;;
 library.list) if [ -n "$gone" ]; then result='{"items":['$followed'],"total":1}'; else result='{"items":['$mine','$followed'],"total":2}'; fi ;;
 playlist.get) case "$line" in
  *playlist:mine*) result='{"playlist":'$mine',"tracks":['$songs']}' ;;
  *) result='{"playlist":'$followed',"tracks":['$two']}' ;;
  esac ;;
 page.action) case "$line" in
  *track:two*) songs="$one,$two"; count=2 ;;
  *playlist.update*) case "$line" in *'"description":"kept"'*) case "$line" in *'"public":true'*) name='Ours' ;; esac ;; esac ;;
  *playlist.remove*) case "$line" in *'"members":["m2"]'*) songs="$one"; count=1 ;; esac ;;
  *playlist.delete*) gone=1 ;;
  esac
  result='{"changed_refs":["playlist:mine"]}' ;;
 esac
 printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
"##;
        std::fs::write(folder.join("plugin"), script).unwrap();
        std::fs::set_permissions(folder.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn songs(app: &mut App) -> Vec<String> {
        match &app.page().rows {
            Rows::Mixed(items) => items.iter().filter_map(|item| match item { Item::Track { row, .. } => Some(row.title.clone()), _ => None }).collect(),
            _ => Vec::new(),
        }
    }

    /// Opens the playlist `name` and waits for its songs.
    fn open(app: &mut App, name: &str, wanted: &[&str]) {
        on_list(app, name);
        press(app, "l");
        until(app, name, |app| {
            settle(app, 100, 30);
            songs(app) == wanted
        });
    }

    #[test]
    fn a_playlist_of_a_plugin_is_changed_and_deleted_there() {
        let _turn = turn();
        install();
        let mut app = app(false, false);
        app.api.load_plugins();
        app.api.approve_plugin(ID);
        if let Some(plugin) = app.api.plugins().iter().find(|p| p.id == ID && p.state == "unavailable") {
            assert!(std::env::var_os("CI").is_none(), "the plugin sandbox is not available in CI: {}", plugin.problem);
            eprintln!("skipped: the plugin sandbox is not available here: {}", plugin.problem);
            return;
        }
        until(&mut app, "the plugin's playlists", |app| number(app, "Mine").is_some() && number(app, "Followed").is_some());
        let mine = number(&mut app, "Mine").unwrap();
        assert!(mine < 0);

        // A playlist the listener only follows is not theirs to delete.
        open(&mut app, "Followed", &["Other Song"]);
        press(&mut app, "D");
        assert!(app.confirm.is_none());
        assert_eq!(app.notice, "Followed is a playlist of Fixture; it is not deleted from here");

        // Its song goes into the one that is theirs.
        let count = app.page().rows.len();
        let at = (0..count).find(|at| matches!(app.item(*at), Some(Item::Track { .. }))).unwrap();
        app.page().cursor = at;
        press(&mut app, "P");
        press(&mut app, "Mine\n");
        assert_eq!(app.notice, "Sent 1 track to Mine on Fixture; it shows once the server has taken it");
        until(&mut app, "the end of the change", |app| app.api.playlist_write_state(ID).contains("\"pending\":false"));
        open(&mut app, "Mine", &["Own Song", "Other Song"]);

        // A new name; the plugin takes it only with the description and the visibility the playlist had.
        press(&mut app, ":playlist rename Ours\n");
        assert_eq!(app.notice, "Sent rename to Ours to the server");
        until(&mut app, "the new name", |app| number(app, "Ours") == Some(mine));

        // The second song goes out, by the plugin's own name for its place.
        open(&mut app, "Ours", &["Own Song", "Other Song"]);
        let count = app.page().rows.len();
        let at = (0..count).find(|at| matches!(app.item(*at), Some(Item::Track { row, .. }) if row.title == "Other Song")).unwrap();
        app.page().cursor = at;
        press(&mut app, "d");
        assert_eq!(app.notice, "Sent removal to the server");
        until(&mut app, "the song is out", |app| {
            settle(app, 100, 30);
            songs(app) == ["Own Song"]
        });

        press(&mut app, "D");
        let screen = settle(&mut app, 100, 30);
        assert!(screen.contains("Delete Ours on Fixture? y deletes it there, n keeps it"), "{screen}");
        press(&mut app, "y");
        assert_eq!(app.notice, "Asked Fixture to delete Ours; it leaves the list once it is gone there");
        until(&mut app, "the word that it is gone", |app| app.notice == "Deleted the playlist Ours");
        assert!(app.api.playlist(mine).is_none());
        assert!(number(&mut app, "Followed").is_some());
    }
}
