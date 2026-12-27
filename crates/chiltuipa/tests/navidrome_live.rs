//! chiltuipa against a real Navidrome, started for the test from the public image with
//! generated songs, and an account made on the spot. Ignored unless `CHILTUIPA_NAVIDROME=1`
//! (the workflow `navidrome-live.yml` sets it; `podman` and `curl` are needed). Sound goes to
//! Chilpa's file output. The server's music is the generated library of `common`, read-only.

mod common;

use chiltuipa::app::{App, Item};
use chiltuipa::reach::down_notice;
use chilpa_api::Chilpa;
use common::{torn_compilation, library, settle, terminal, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::process::Command;
use std::time::{Duration, Instant};

/// docker.io/deluan/navidrome, looked up 24 Dec 2026 (image of 22 Dec). Moved on purpose, with a
/// green run of this test, never by a floating tag.
const IMAGE: &str = "docker.io/deluan/navidrome@sha256:3df0fca81d2b81d3ccff31ab654dff091f87925aaf88ff1724fc4a6baed2e04f";

/// Removes the container however the test ends.
struct Container(String);

impl Drop for Container {
    fn drop(&mut self) {
        let _ = podman_command("podman").args(["rm", "-f", &self.0]).output();
    }
}

/// The session bus of the caller, which the test replaces for chiltuipa; podman needs the real one.
static BUS: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();

fn podman_command(program: &str) -> Command {
    let mut command = Command::new(program);
    match BUS.get().cloned().flatten() {
        Some(bus) => command.env("DBUS_SESSION_BUS_ADDRESS", bus),
        None => command.env_remove("DBUS_SESSION_BUS_ADDRESS"),
    };
    command
}

fn run(program: &str, args: &[&str]) -> String {
    let out = podman_command(program).args(args).output().unwrap_or_else(|e| panic!("{program} is needed: {e}"));
    assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn curl(args: &[&str]) -> String {
    Command::new("curl").args(["-sS", "-m", "10"]).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn until(what: &str, seconds: u64, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_line(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
}

fn to_album(app: &mut App, title: &str) {
    key(app, KeyCode::Home);
    for _ in 0..40 {
        let at = app.page().cursor;
        if matches!(app.item(at), Some(Item::Album(a)) if a.title == title) {
            return;
        }
        key(app, KeyCode::Down);
    }
    panic!("no album {title}");
}

fn songs(app: &mut App) -> Vec<String> {
    (0..app.page().rows.len()).filter_map(|i| app.item(i)).filter_map(|i| if let Item::Track { row, .. } = i { Some(row.title) } else { None }).collect()
}

/// A call of the server's Subsonic API, as JSON.
fn rest(base: &str, pass: &str, call: &str) -> serde_json::Value {
    let url = format!("{base}/rest/{call}{}u=admin&p={pass}&v=1.16.1&c=chiltuipa-test&f=json", if call.contains('?') { "&" } else { "?" });
    serde_json::from_str::<serde_json::Value>(&curl(&["-g", &url])).unwrap_or_default()["subsonic-response"].clone()
}

#[test]
#[ignore = "needs podman, curl and the public Navidrome image; CHILTUIPA_NAVIDROME=1"]
fn chiltuipa_reads_and_plays_a_real_navidrome_and_lives_through_its_restart() {
    if std::env::var_os("CHILTUIPA_NAVIDROME").is_none() {
        return;
    }
    // Music, a profile of its own, no session bus.
    let _ = BUS.set(std::env::var_os("DBUS_SESSION_BUS_ADDRESS"));
    let root = std::env::temp_dir().join(format!("chiltuipa-navidrome-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state")] {
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("HOME", &root);
    let config_dir = root.join("config/chiltuipa");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("config"), "start = albums\n").unwrap();
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    let music = root.join("music");
    library(&music);
    torn_compilation(&music);

    // Pull once, retry once if a shared runner hits a transient registry limit.
    if !podman_command("podman").args(["pull", IMAGE]).status().is_ok_and(|s| s.success()) {
        std::thread::sleep(Duration::from_secs(5));
        run("podman", &["pull", IMAGE]);
    }
    // The server, on a port chosen here so that it is the same after a restart.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let id = run("podman", &["run", "-d", "-p", &format!("127.0.0.1:{port}:4533"), "-v", &format!("{}:/music:ro,Z", music.display()),
        "-e", "ND_MUSICFOLDER=/music", "-e", "ND_LOGLEVEL=warn", "-e", "ND_SCANNER_SCHEDULE=0",
        "-e", "ND_ENABLEINSIGHTSCOLLECTOR=false", IMAGE]).trim().to_string();
    let _container = Container(id.clone());
    let base = format!("http://127.0.0.1:{port}");
    until("the server answers", 90, || !curl(&[&format!("{base}/ping")]).is_empty());

    // The first run: the account is made through the API, as the web page does.
    let pass = format!("pw{}x{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos());
    curl(&["-X", "POST", "-H", "Content-Type: application/json", "-d", &format!(r#"{{"username":"admin","password":"{pass}"}}"#), &format!("{base}/auth/createAdmin")]);
    until("the account works", 30, || rest(&base, &pass, "ping")["status"] == "ok");
    rest(&base, &pass, "startScan?fullScan=true");
    until("the scan ends", 120, || {
        let s = rest(&base, &pass, "getScanStatus")["scanStatus"].clone();
        s["scanning"] == false && s["count"].as_u64().unwrap_or(0) >= 10
    });

    // A playlist of the server, made of two songs of one album.
    let albums = rest(&base, &pass, "getAlbumList2?type=alphabeticalByName&size=50");
    let morning = albums["albumList2"]["album"].as_array().unwrap().iter().find(|a| a["name"] == "Morning Field").expect("the album")["id"].as_str().unwrap().to_string();
    let ids: Vec<String> = rest(&base, &pass, &format!("getAlbum?id={morning}"))["album"]["song"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
    rest(&base, &pass, &format!("createPlaylist?name=Road%20Mix&songId={}&songId={}", ids[1], ids[0]));

    // chiltuipa adds the server the way a person does: address, sign-in, libraries.
    let mut api = Chilpa::new();
    api.start_servers();
    api.use_output("file:capture", false);
    api.setup_server("subsonic");
    api.setup_address(&base);
    until("the address is taken", 30, || { api.poll(); api.server_setup().step == "signin" });
    api.setup_sign_in("admin", &pass, false);
    until("the sign-in is taken", 30, || { api.poll(); matches!(api.server_setup().step.as_str(), "libraries" | "done") });
    let libraries: Vec<String> = api.server_setup().choices.iter().map(|c| c.0.clone()).collect();
    if api.server_setup().step == "libraries" {
        assert!(api.setup_finish(&libraries), "{}", api.server_setup().error);
    }
    until("the server is synced", 120, || { api.poll(); api.servers().first().is_some_and(|s| !s.syncing && s.albums >= 4) });
    api.refresh_server_playlists();
    until("the playlist is read", 60, || { api.poll(); api.playlists().iter().any(|p| p.name == "Road Mix") });
    let playlist = api.playlists().into_iter().find(|p| p.name == "Road Mix").unwrap();
    let rows: Vec<String> = api.playlist_rows(playlist.id).into_iter().map(|r| r.title).collect();
    assert_eq!(rows, ["Gate", "Dew"], "the playlist of the server, in its order");
    let name = api.servers()[0].name.clone();

    let mut app = App::new(api, terminal(true, false), true);
    let list = settle(&mut app, 110, 30);
    // Albums and songs.
    for album in ["Morning Field", "Stones", "Now Music"] {
        assert!(list.contains(album), "{album} in the list\n{list}");
    }
    to_album(&mut app, "Morning Field");
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Dew", "Gate", "Lark"]);
    key(&mut app, KeyCode::Esc);
    settle(&mut app, 110, 30);
    // The compilation: one entry, four songs in order, play follows the order.
    let list = settle(&mut app, 110, 30);
    assert_eq!(list.matches("Now Music").count(), 1, "one entry\n{list}");
    to_album(&mut app, "Now Music");
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Song 1", "Song 2", "Song 3", "Song 4"]);
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the first song plays", |a| a.now.title == "Song 1" && a.now.playing);
    key(&mut app, KeyCode::Char('q'));
    let queue = settle(&mut app, 110, 30);
    let at: Vec<usize> = (2..=4).filter_map(|n| queue.find(&format!("Song {n}"))).collect();
    assert!(at.len() == 3 && at.windows(2).all(|w| w[0] < w[1]), "the rest is up next, in order\n{queue}");
    app.api.stop();
    // The server goes and comes back: a song is not started into the void, then plays.
    key(&mut app, KeyCode::Esc);
    let back = settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Song 1", "Song 2", "Song 3", "Song 4"], "back on the compilation before stopping\n{back}");
    run("podman", &["stop", "-t", "2", &id]);
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the notice that the server is down", |a| a.notice == down_notice(&name));
    assert!(!app.now.playing, "nothing was played");
    run("podman", &["start", &id]);
    until("the server answers again", 90, || !curl(&[&format!("{base}/ping")]).is_empty());
    let after = settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Song 1", "Song 2", "Song 3", "Song 4"], "still on the compilation after restart\n{after}");
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Enter);
    wait(&mut app, "the first song plays again", |a| a.now.title == "Song 1" && a.now.playing);
    app.api.stop();
    // The server's playlist on the playlists page.
    type_line(&mut app, ":playlists Road Mix\n");
    let lists = settle(&mut app, 110, 30);
    assert!(lists.contains("Road Mix"), "the server playlist is listed\n{lists}");
    key(&mut app, KeyCode::Enter);
    let opened = settle(&mut app, 110, 30);
    assert!(opened.contains("Gate") && opened.contains("Dew"), "the server playlist's songs are shown\n{opened}");
    // A search.
    type_line(&mut app, "/Lantern\n");
    let found = settle(&mut app, 110, 40);
    assert!(found.contains("Lantern"), "{found}");
}
