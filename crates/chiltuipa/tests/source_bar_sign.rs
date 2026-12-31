//! The sign of the player bar is the one of the song's own server (#304). The key in a song's address is a
//! hash of sixteen hex digits, not the server's number.

mod common;

use chiltuipa::source_sign::Srv;
use common::{app, text};
use ratatui::backend::TestBackend;
use std::time::Instant;

const N: &str = "\u{FF2E}";
const S: &str = "\u{FF33}";
const SONG: &str = "remote:subsonic/3f9c2a7be41d8056/77";

fn srv(enabled: bool, id: i64, name: &str, product: &str) -> Srv {
    Srv { enabled, id, provider: "subsonic".into(), name: name.into(), icon: "server".into(), product: product.into(), address: String::new() }
}

fn bar(servers: Vec<Srv>) -> String {
    bar_of(SONG, servers)
}

/// The line of the bar with the song.
fn line(screen: &str) -> &str {
    screen.lines().find(|l| l.contains("A Song")).expect("the bar shows the song")
}

fn bar_of(path: &str, servers: Vec<Srv>) -> String {
    let mut app = app(true, false);
    app.now.path = path.into();
    app.now.title = "A Song".into();
    app.signs.servers = Some((Instant::now(), servers));
    // Drawn without a tick: the player has nothing, the bar shows what the test says plays.
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let first = text(screen.backend());
    // Drawn again: what was shown is still right.
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    assert_eq!(first, text(screen.backend()));
    first
}

#[test]
fn the_one_enabled_server_of_the_provider_gives_the_sign_not_the_provider() {
    // Two entries of one provider, one switched off; the bar is only given "Subsonic".
    let screen = bar(vec![srv(false, 3, "Old", "Navidrome 0.66.0"), srv(true, 5, "Holiday", "Navidrome 0.66.0")]);
    assert!(screen.contains(N), "{screen}");
    assert!(!screen.contains(S), "{screen}");
}

#[test]
fn a_server_of_unknown_product_keeps_the_sign_of_its_name() {
    let screen = bar(vec![srv(false, 3, "Old", "Navidrome 0.66.0"), srv(true, 5, "Shelf", "")]);
    assert!(screen.contains("\u{FF33}") && !screen.contains(N), "{screen}");
}

#[test]
fn with_two_enabled_servers_or_none_read_there_is_the_neutral_sign_and_never_an_s() {
    for servers in [vec![srv(true, 3, "Home", ""), srv(true, 5, "Holiday", "")], Vec::new(), vec![srv(false, 3, "Old", "")]] {
        let screen = bar(servers);
        assert!(!screen.contains(S) && !screen.contains(N), "{screen}");
        assert!(!line(&screen).contains('?'), "not known is no sign, not a question mark: {screen}");
    }
}

/// A song of a plugin (a streaming service) has an address of the same form as a server's: it was shown with "?".
#[test]
fn a_song_of_a_plugin_is_not_taken_for_a_server_and_not_for_the_library() {
    for servers in [Vec::new(), vec![srv(true, 5, "Holiday", "Navidrome 0.66.0")]] {
        let screen = bar_of("remote:plugin/app.example.gone/77", servers);
        let line = line(&screen);
        assert!(!line.contains('?') && !line.contains(N) && !line.contains(S) && !line.contains('\u{1F3E0}'), "{screen}");
    }
}

/// With the plugin there, the song has its sign, also before it runs.
#[test]
fn a_song_of_an_installed_plugin_has_that_plugins_sign() {
    let _turn = common::turn();
    let folder = chilpa_api::Chilpa::plugins_dir().join("app.example.quartz");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("manifest.json"), r#"{"id":"app.example.quartz","name":"Quartz","version":"1.0.0","api_version":1,"kind":"source","runtime":"process","capabilities":[{"type":"register_source"}]}"#).unwrap();
    let mut app = app(true, false);
    app.api.load_plugins();
    app.now.path = "remote:plugin/app.example.quartz/77".into();
    app.now.title = "A Song".into();
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let screen = text(screen.backend());
    assert!(line(&screen).contains('\u{FF31}'), "its own letter: {screen}");
}

#[test]
fn the_sign_is_made_anew_when_the_servers_come() {
    let mut app = app(true, false);
    app.now.path = SONG.into();
    app.now.title = "A Song".into();
    app.signs.servers = Some((Instant::now(), Vec::new()));
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    assert!(!text(screen.backend()).contains(N));
    app.signs.servers = Some((Instant::now(), vec![srv(true, 5, "Holiday", "Navidrome 0.66.0")]));
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    assert!(text(screen.backend()).contains(N));
}

#[test]
#[cfg_attr(windows, ignore = "needs the sqlite3 program")]
fn two_enabled_servers_of_one_kind_are_told_apart_by_the_songs_record() {
    fn library(at: &std::path::Path) -> Option<std::path::PathBuf> {
        std::fs::read_dir(at).ok()?.flatten().map(|e| e.path()).find_map(|path| {
            if path.is_dir() { library(&path) } else { path.file_name().is_some_and(|n| n == "library.db").then_some(path) }
        })
    }
    let turn = common::turn();
    let db = library(&turn.join("data")).expect("library.db");
    let sql = "INSERT INTO sources (provider, instance, label, kind) VALUES ('subsonic', 'aaaa1111aaaa1111', 'Alpha', 'server'); \
               INSERT INTO servers (source_id, address, added_at) VALUES (last_insert_rowid(), 'http://127.0.0.1:9', 0); \
               INSERT INTO sources (provider, instance, label, kind) VALUES ('subsonic', 'bbbb2222bbbb2222', 'Holiday', 'server'); \
               INSERT INTO servers (source_id, address, added_at) VALUES (last_insert_rowid(), 'http://127.0.0.1:8', 0); \
               UPDATE tracks SET source_id = (SELECT source_id FROM servers WHERE address = 'http://127.0.0.1:8'), external_id = external_id || '#srv' \
               WHERE album_id = (SELECT album_id FROM tracks WHERE title = 'Dew'); \
               UPDATE tracks SET external_id = 'tr77' WHERE title = 'Dew';";
    let out = std::process::Command::new("sqlite3").args(["-cmd", ".timeout 10000"]).arg(&db).arg(sql).output().expect("sqlite3");
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
    // Verify the player bar itself draws Holiday's own sign (H), not Alpha's (A), not Subsonic (S), and not neutral.
    #[cfg(unix)]
    {
        use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
        use chilpa_chiltuipa_remote::{read_frame, write_frame, Message, QueueItem, RepeatMode, Transport, CURRENT};
        use chiltuipa::app::{App, Playback};
        use chiltuipa::player::client::RemotePlayer;
        use std::os::unix::fs::PermissionsExt;
        use std::time::Duration;
        struct Lock;
        impl HoldsProfileLock for Lock {}
        let run = turn.join("run");
        std::fs::create_dir_all(&run).unwrap();
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
        let paths = SocketPaths::new(Some(&run), "bar304").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        let handle = std::thread::spawn(move || RemotePlayer::connect(&paths, "bar304", Duration::from_secs(10)));
        let mut stream = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        assert!(matches!(read_frame(&mut stream).unwrap(), Some(Message::Hello { .. })));
        write_frame(&mut stream, &Message::Welcome { protocol: CURRENT, build: "t".into(), player_run: 1, library: None }).unwrap();
        assert!(matches!(read_frame(&mut stream).unwrap(), Some(Message::Subscribe { .. })));
        let item = QueueItem { id: 1, track: "1".into(), title: "Dew".into(), artist: "Someone".into(), album: "Morning Field".into(), duration_ms: Some(10_000) };
        let transport = Transport { playing: true, paused: false, position_ms: 0, rate_milli: 1000 };
        write_frame(&mut stream, &Message::SnapshotBegin { seq: 0, now_playing: Some(item.clone()), transport, volume: 50, outputs: vec![], library_rev: 1, queue_len: 1, current: Some(1), shuffle: false, repeat: RepeatMode::Off, stop_after: false, sound: Default::default(), server_setup: Default::default(), servers: Default::default() }).unwrap();
        write_frame(&mut stream, &Message::QueueChunk { items: vec![item] }).unwrap();
        write_frame(&mut stream, &Message::SnapshotEnd).unwrap();
        let remote = handle.join().unwrap().unwrap();
        let mut api = chiltuipa::services::new_facade();
        api.use_output("file:capture", false);
        api.clear_queue();
        let mut app = App::with_playback(api, common::terminal(true, false), true, Playback::remote(remote));
        assert_eq!(app.api.servers().len(), 2, "both servers are in the library");
        app.now.path = "remote:subsonic/bbbb2222bbbb2222/tr77".into();
        app.now.title = "A Song".into();
        let mut screen = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        let drawn = text(screen.backend());
        let bar = line(&drawn);
        assert!(bar.contains('\u{FF28}'), "Holiday's own sign should be drawn (not neutral): {bar}");
        assert!(!bar.contains('\u{FF21}') && !bar.contains(S) && !bar.contains('?'), "never Alpha A, Subsonic S or ?: {bar}");
    }
}
