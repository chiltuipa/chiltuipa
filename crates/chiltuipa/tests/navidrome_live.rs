//! chiltuipa against a real Navidrome, started for the test from the public image with
//! generated songs and a throwaway account. Ignored unless `CHILTUIPA_NAVIDROME=1`
//! (the workflow `navidrome-live.yml` sets it; `podman` and `curl` are needed). Sound goes to
//! Chilpa's file output. The server's music is the generated library of `common`, read-only.

mod common;
#[path = "common/live_server.rs"]
mod live;

use chiltuipa::reach::down_notice;
use common::{library, settle, torn_compilation, wait};
use crossterm::event::KeyCode;
use live::{add_server_on_page, capture_bytes, clear_capture, curl, ensure_image, free_port, key, new_app, prepare_profile, random_password, run, songs, sync_cut_short_keeps_albums, to_album, type_text, until, wait_for_capture, Container, Relay};

/// docker.io/deluan/navidrome 0.66.0 (22 Dec 2026). Moved on purpose, with a green run of this
/// test, never by a floating tag.
const IMAGE: &str = "docker.io/deluan/navidrome@sha256:3df0fca81d2b81d3ccff31ab654dff091f87925aaf88ff1724fc4a6baed2e04f";

/// A call of the server's Subsonic API, as JSON.
fn rest(base: &str, pass: &str, call: &str) -> serde_json::Value {
    let sep = if call.contains('?') { "&" } else { "?" };
    let url = format!("{base}/rest/{call}{sep}u=admin&p={pass}&v=1.16.1&c=chiltuipa-test&f=json");
    serde_json::from_str::<serde_json::Value>(&curl(&["-g", &url])).unwrap_or_default()["subsonic-response"].clone()
}

fn setup_navidrome(base: &str, pass: &str) {
    until("the server answers", 90, || !curl(&[&format!("{base}/ping")]).is_empty());
    let body = format!(r#"{{"username":"admin","password":"{pass}"}}"#);
    curl(&["-X", "POST", "-H", "Content-Type: application/json", "-d", &body, &format!("{base}/auth/createAdmin")]);
    until("the account works", 30, || rest(base, pass, "ping")["status"] == "ok");
    rest(base, pass, "startScan?fullScan=true");
    until("the scan ends", 120, || {
        let s = rest(base, pass, "getScanStatus")["scanStatus"].clone();
        s["scanning"] == false && s["count"].as_u64().unwrap_or(0) >= 10
    });
    // A playlist of the server, made of two songs of one album.
    let albums = rest(base, pass, "getAlbumList2?type=alphabeticalByName&size=50");
    let morning = albums["albumList2"]["album"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "Morning Field")
        .expect("the album")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let ids: Vec<String> = rest(base, pass, &format!("getAlbum?id={morning}"))["album"]["song"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_string())
        .collect();
    rest(base, pass, &format!("createPlaylist?name=Road%20Mix&songId={}&songId={}", ids[1], ids[0]));
}

#[test]
#[ignore = "needs podman, curl and the public Navidrome image; CHILTUIPA_NAVIDROME=1"]
fn chiltuipa_reads_and_plays_a_real_navidrome_and_lives_through_its_restart() {
    if std::env::var_os("CHILTUIPA_NAVIDROME").is_none() {
        return;
    }
    let (_root, tmp, music) = prepare_profile("navidrome");
    library(&music);
    torn_compilation(&music);

    ensure_image(IMAGE);
    let backend_port = free_port();
    let id = run(
        "podman",
        &[
            "run", "-d",
            "-p", &format!("127.0.0.1:{backend_port}:4533"),
            "-v", &format!("{}:/music:ro,Z", music.display()),
            "-e", "ND_MUSICFOLDER=/music",
            "-e", "ND_LOGLEVEL=warn",
            "-e", "ND_SCANNER_SCHEDULE=0",
            "-e", "ND_ENABLEINSIGHTSCOLLECTOR=false",
            IMAGE,
        ],
    )
    .trim()
    .to_string();
    let _container = Container(id.clone());
    let backend = format!("http://127.0.0.1:{backend_port}");
    let pass = random_password();
    setup_navidrome(&backend, &pass);

    let relay = Relay::start(backend_port);
    let base = relay.base_url();
    let mut app = new_app();

    // 1. Add it as a person does on :servers; albums and songs appear.
    let name = add_server_on_page(&mut app, '1', &base, "admin", &pass, 4);
    let list = settle(&mut app, 110, 30);
    for album in ["Morning Field", "Stones", "Now Music"] {
        assert!(list.contains(album), "{album} in the list\n{list}");
    }
    to_album(&mut app, "Morning Field");
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Dew", "Gate", "Lark"]);
    key(&mut app, KeyCode::Esc);
    let list = settle(&mut app, 110, 30);
    assert_eq!(list.matches("Now Music").count(), 1, "one entry for the compilation\n{list}");
    to_album(&mut app, "Now Music");
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Song 1", "Song 2", "Song 3", "Song 4"]);

    // 2. Enter plays a song, checked at Chilpa's file output, no sound device.
    clear_capture(&tmp);
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Enter);
    wait_for_capture(&mut app, &tmp, "Song 1");
    key(&mut app, KeyCode::Char('q'));
    let queue = settle(&mut app, 110, 30);
    let at: Vec<usize> = (2..=4).filter_map(|n| queue.find(&format!("Song {n}"))).collect();
    assert!(at.len() == 3 && at.windows(2).all(|w| w[0] < w[1]), "the rest is up next, in order\n{queue}");
    app.api.stop();

    // 3. Server stopped: one clear sentence, nothing plays, program goes on. Server back: Enter plays again.
    key(&mut app, KeyCode::Esc);
    let before = settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Song 1", "Song 2", "Song 3", "Song 4"], "back on the compilation before stopping\n{before}");
    run("podman", &["stop", "-t", "2", &id]);
    relay.close_listener();
    clear_capture(&tmp);
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Enter);
    let expected_notice = down_notice(&name);
    wait(&mut app, "the notice that the server is down", |a| a.notice == expected_notice);
    let down_screen = settle(&mut app, 130, 30);
    assert!(down_screen.contains(&expected_notice), "down notice shown on screen\n{down_screen}");
    assert!(!app.now.playing, "nothing was played");
    assert!(capture_bytes(&tmp).is_empty(), "no audio reached the file output while server was down");
    // Program goes on: cursor moves cleanly without panicking.
    key(&mut app, KeyCode::Down);
    let _ = settle(&mut app, 110, 30);
    run("podman", &["start", &id]);
    until("the server answers again", 90, || !curl(&[&format!("{backend}/ping")]).is_empty());
    relay.reopen_listener();
    let after = settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Song 1", "Song 2", "Song 3", "Song 4"], "still on the compilation after restart\n{after}");
    clear_capture(&tmp);
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Enter);
    wait_for_capture(&mut app, &tmp, "Song 1");
    app.api.stop();

    // 4. The server's playlist on :playlists, and search finds a song of the server.
    app.api.refresh_server_playlists();
    until("the playlist is read", 60, || {
        app.api.poll();
        app.api.playlists().iter().any(|p| p.name == "Road Mix")
    });
    type_text(&mut app, ":playlists Road Mix\n");
    let lists = settle(&mut app, 110, 30);
    assert!(lists.contains("Road Mix"), "the server playlist is listed\n{lists}");
    key(&mut app, KeyCode::Enter);
    let opened = settle(&mut app, 110, 30);
    assert!(opened.contains("Gate") && opened.contains("Dew"), "the server playlist's songs are shown\n{opened}");
    type_text(&mut app, "/Lantern\n");
    let found = settle(&mut app, 110, 40);
    assert!(found.contains("Lantern"), "{found}");

    // 5. A sync cut short (server stopped in the middle) leaves the albums that were there.
    app.run("nav.go", &serde_json::json!("albums"));
    let _ = settle(&mut app, 110, 30);
    sync_cut_short_keeps_albums(&mut app, &relay, &id, &name, &["Morning Field", "Stones", "Now Music"]);
}
