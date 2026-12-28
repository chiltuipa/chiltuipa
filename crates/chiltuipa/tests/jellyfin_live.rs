//! chiltuipa against a real Jellyfin, started for the test from the public image with
//! generated songs and a throwaway account made through Jellyfin's first-run API.
//! Ignored unless `CHILTUIPA_JELLYFIN=1` (the workflow `navidrome-live.yml` sets it;
//! `podman` and `curl` are needed). Sound goes to Chilpa's file output.

mod common;
mod flac;
#[path = "common/live_server.rs"]
mod live;

use chiltuipa::reach::down_notice;
use common::{settle, wait};
use crossterm::event::KeyCode;
use live::{add_server_on_page, capture_bytes, clear_capture, curl, curl_status, ensure_image, free_port, key, new_app, play_when_back, prepare_profile, random_password, run, songs, sync_cut_short_keeps_albums, to_album, type_text, until, wait_for_capture, Container, Relay};
use std::path::Path;
use std::time::{Duration, Instant};

/// docker.io/jellyfin/jellyfin 12.4. Moved on purpose, with a green run of this test,
/// never by a floating tag.
const IMAGE: &str = "docker.io/jellyfin/jellyfin@sha256:fea863d0cd9ec445985d9c75fc6ed64e38a1d2766cf0c250a33d553f4fc1b771";

/// Writes a 3-second stereo 440 Hz tone as a tagged FLAC file using `flac::encode` plus a
/// VORBIS_COMMENT block (Jellyfin's scanner reads Vorbis comments reliably; WAV ID3 chunks do not
/// always populate album items in Jellyfin).
fn tagged_flac(path: &Path, tags: &[(&str, &str)]) {
    let rate = 44_100u32;
    let frames = (rate * 3) as usize;
    let samples: Vec<i32> = (0..frames)
        .map(|i| ((f64::from(i as u32) * 440.0 / f64::from(rate) * std::f64::consts::TAU).sin() * 3000.0) as i32)
        .collect();
    let mut encoded = flac::encode(&[samples.clone(), samples], rate, 16);
    // Clear the "last metadata block" flag on STREAMINFO (byte 4: 0x80 -> 0x00).
    encoded[4] = 0x00;
    let vendor = b"chiltuipa-test";
    let mut vc = Vec::new();
    vc.extend((vendor.len() as u32).to_le_bytes());
    vc.extend(vendor);
    vc.extend((tags.len() as u32).to_le_bytes());
    for (k, v) in tags {
        let entry = format!("{k}={v}");
        vc.extend((entry.len() as u32).to_le_bytes());
        vc.extend(entry.as_bytes());
    }
    let len = vc.len() as u32;
    let mut out = Vec::with_capacity(encoded.len() + 4 + vc.len());
    out.extend(&encoded[..42]);
    out.push(0x84); // last metadata block, type 4 = VORBIS_COMMENT
    out.extend(&len.to_be_bytes()[1..]);
    out.extend(&vc);
    out.extend(&encoded[42..]);
    std::fs::write(path, out).unwrap();
}

fn flac_library(root: &Path) {
    for (artist, album, year, tracks) in [
        ("Anna Bell", "Morning Field", "2020", ["Dew", "Gate", "Lark"]),
        ("夜の庭園", "Stones", "2023", ["Moss", "Lantern", "Rain"]),
    ] {
        let folder = root.join(artist).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        for (n, title) in tracks.iter().enumerate() {
            let number = (n + 1).to_string();
            tagged_flac(
                &folder.join(format!("{number} {title}.flac")),
                &[
                    ("TITLE", title),
                    ("ARTIST", artist),
                    ("ALBUMARTIST", artist),
                    ("ALBUM", album),
                    ("DATE", year),
                    ("TRACKNUMBER", &number),
                ],
            );
        }
    }
}

const AUTH_HEADER: &str = r#"Authorization: MediaBrowser Client="chiltuipa-test", Device="ci", DeviceId="chiltuipa-test", Version="1.0.0""#;

fn post_json(url: &str, body: &str, extra_header: Option<&str>) {
    let mut args = vec!["-X", "POST", "-H", "Content-Type: application/json"];
    if let Some(h) = extra_header {
        args.push("-H");
        args.push(h);
    }
    args.push("-d");
    args.push(body);
    args.push(url);
    let code = curl_status(&args);
    assert!(code.starts_with('2'), "POST {url} returned HTTP {code}");
}

fn setup_jellyfin(base: &str, pass: &str, container: &str) {
    until("Jellyfin is healthy", 120, || curl(&[&format!("{base}/health")]).trim() == "Healthy");
    // Complete the first-run wizard via Jellyfin's Startup API (no browser needed).
    post_json(
        &format!("{base}/Startup/Configuration"),
        r#"{"UICulture":"en-US","MetadataCountryCode":"US","PreferredMetadataLanguage":"en"}"#,
        None,
    );
    // Jellyfin instantiates the initial placeholder user only on GET /Startup/User before POST.
    let first_user = curl_status(&[&format!("{base}/Startup/User")]);
    assert!(first_user.starts_with('2'), "GET /Startup/User returned HTTP {first_user}");
    post_json(
        &format!("{base}/Startup/User"),
        &format!(r#"{{"Name":"admin","Password":"{pass}"}}"#),
        None,
    );
    post_json(
        &format!("{base}/Startup/RemoteAccess"),
        r#"{"EnableRemoteAccess":true,"EnableAutomaticPortMapping":false}"#,
        None,
    );
    let complete = curl_status(&["-X", "POST", &format!("{base}/Startup/Complete")]);
    assert!(complete.starts_with('2'), "POST /Startup/Complete returned HTTP {complete}");

    // Authenticate as the throwaway admin user and add the generated music library offline.
    let auth_body = format!(r#"{{"Username":"admin","Pw":"{pass}"}}"#);
    let auth_raw = curl(&["-X", "POST", "-H", "Content-Type: application/json", "-H", AUTH_HEADER, "-d", &auth_body, &format!("{base}/Users/AuthenticateByName")]);
    let auth: serde_json::Value = serde_json::from_str(&auth_raw).unwrap_or_else(|e| panic!("AuthenticateByName JSON: {e}: {auth_raw}"));
    let token = auth["AccessToken"].as_str().expect("Jellyfin AccessToken");
    let token_header = format!(
        r#"Authorization: MediaBrowser Client="chiltuipa-test", Device="ci", DeviceId="chiltuipa-test", Version="1.0.0", Token="{token}""#
    );

    let library_body = r#"{"LibraryOptions":{"EnableArchiveMediaFiles":false,"EnablePhotos":false,"EnableRealtimeMonitor":false,"EnableInternetProviders":false,"MetadataFetchers":[],"ImageFetchers":[],"SaveLocalMetadata":false,"PathInfos":[{"Path":"/music"}]}}"#;
    post_json(
        &format!("{base}/Library/VirtualFolders?name=Music&collectionType=music&refreshLibrary=true"),
        library_body,
        Some(&token_header),
    );

    // A scan asked for while the first run still settles can end without having read the folder: ask again every 15 s.
    let mut asked = Instant::now();
    let end = Instant::now() + Duration::from_secs(180);
    // None once everything is there, otherwise what is seen now.
    let mut waiting_for = || -> Option<String> {
        let tasks_raw = curl(&["-H", &token_header, &format!("{base}/ScheduledTasks?isHidden=false")]);
        let tasks: serde_json::Value = serde_json::from_str(&tasks_raw).unwrap_or_default();
        let scanning = tasks
            .as_array()
            .and_then(|list| list.iter().find(|t| t["Key"] == "RefreshLibrary"))
            .is_some_and(|t| t["State"] == "Running");
        if scanning {
            return Some("the scan runs".into());
        }
        let audio_raw = curl(&["-H", &token_header, &format!("{base}/Items?IncludeItemTypes=Audio&Recursive=true&Limit=1")]);
        let audio: serde_json::Value = serde_json::from_str(&audio_raw).unwrap_or_default();
        let albums_raw = curl(&["-H", &token_header, &format!("{base}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&Limit=1")]);
        let albums: serde_json::Value = serde_json::from_str(&albums_raw).unwrap_or_default();
        let (songs, records) = (audio["TotalRecordCount"].as_u64().unwrap_or(0), albums["TotalRecordCount"].as_u64().unwrap_or(0));
        if songs >= 6 && records >= 2 {
            return None;
        }
        if asked.elapsed() >= Duration::from_secs(15) {
            asked = Instant::now();
            let _ = curl_status(&["-X", "POST", "-H", &token_header, &format!("{base}/Library/Refresh")]);
        }
        Some(format!("{songs} songs, {records} albums"))
    };
    while let Some(seen) = waiting_for() {
        if Instant::now() >= end {
            let log = run("podman", &["logs", "--tail", "60", container]);
            let music = run("podman", &["exec", container, "ls", "-lanR", "/music"]);
            panic!("never: Jellyfin reads the generated music; {seen}\n{music}\n{log}");
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
#[ignore = "needs podman, curl and the public Jellyfin image; CHILTUIPA_JELLYFIN=1"]
fn chiltuipa_reads_and_plays_a_real_jellyfin_and_lives_through_its_restart() {
    if std::env::var_os("CHILTUIPA_JELLYFIN").is_none() {
        return;
    }
    let (_root, tmp, music) = prepare_profile("jellyfin");
    flac_library(&music);

    ensure_image(IMAGE);
    let backend_port = free_port();
    let id = run(
        "podman",
        &[
            "run", "-d",
            "-p", &format!("127.0.0.1:{backend_port}:8096"),
            "-v", &format!("{}:/music:ro,Z", music.display()),
            IMAGE,
        ],
    )
    .trim()
    .to_string();
    let _container = Container(id.clone());
    let backend = format!("http://127.0.0.1:{backend_port}");
    let pass = random_password();
    setup_jellyfin(&backend, &pass, &id);

    let relay = Relay::start(backend_port);
    let base = relay.base_url();
    let mut app = new_app();

    // 1. Add it as a person does on :servers; albums and songs appear.
    let name = add_server_on_page(&mut app, '2', &base, "admin", &pass, 2);
    let list = settle(&mut app, 110, 30);
    for album in ["Morning Field", "Stones"] {
        assert!(list.contains(album), "{album} in the list\n{list}");
    }
    to_album(&mut app, "Morning Field");
    key(&mut app, KeyCode::Enter);
    settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Dew", "Gate", "Lark"]);

    // 2. Enter plays a song, checked at Chilpa's file output, no sound device.
    clear_capture(&tmp);
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Enter);
    wait_for_capture(&mut app, &tmp, "Dew");
    app.api.stop();

    // 3. Server stopped: one clear sentence, nothing plays, program goes on. Server back: Enter plays again.
    let before = settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Dew", "Gate", "Lark"], "still on Morning Field before stopping\n{before}");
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
    until("Jellyfin is healthy again", 120, || curl(&[&format!("{backend}/health")]).trim() == "Healthy");
    relay.reopen_listener();
    let after = settle(&mut app, 110, 30);
    assert_eq!(songs(&mut app), ["Dew", "Gate", "Lark"], "still on Morning Field after restart\n{after}");
    play_when_back(&mut app, &tmp, "Dew");
    app.api.stop();

    // 4. Search finds a song of the server.
    type_text(&mut app, "/Lantern\n");
    let found = settle(&mut app, 110, 40);
    assert!(found.contains("Lantern"), "{found}");

    // 5. A sync cut short (server stopped in the middle) leaves the albums that were there.
    app.run("nav.go", &serde_json::json!("albums"));
    let _ = settle(&mut app, 110, 30);
    sync_cut_short_keeps_albums(&mut app, &relay, &id, &name, &["Morning Field", "Stones"]);
}
