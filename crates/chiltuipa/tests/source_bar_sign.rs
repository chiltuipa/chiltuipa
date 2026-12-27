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
