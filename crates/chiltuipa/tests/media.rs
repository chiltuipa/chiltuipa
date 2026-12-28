//! What the desktop's media controls are told and asked, with no bus.

use chilpa_chiltuipa_media::{Command, Status, Track};
use chiltuipa::app::Playing;
use chiltuipa::media::{action, identity, status, track, Desk, Media, BUS_NAME, DESKTOP_ENTRY, IDENTITY};
use serde_json::{json, Value};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn act(command: &Command) -> (&'static str, Value) {
    action(command).expect("an action")
}

#[test]
fn the_desktop_sees_this_program_and_not_chilpa() {
    let who = identity();
    assert_eq!((who.name.as_str(), who.identity.as_str(), who.desktop_entry.as_str()), ("chiltuipa", "Chiltuipa", "io.github.chiltuipa.Chiltuipa"));
    for text in [BUS_NAME, IDENTITY, DESKTOP_ENTRY] {
        assert!(!text.to_lowercase().replace("chiltuipa", "").contains("chilpa"), "{text}");
    }
}

#[test]
fn commands_run_the_actions_of_the_keys() {
    assert_eq!(act(&Command::PlayPause), ("playback.toggle", json!({})));
    assert_eq!(act(&Command::Next).0, "playback.next");
    assert_eq!(act(&Command::Previous).0, "playback.prev");
    assert_eq!(act(&Command::Stop).0, "playback.pause");
    assert_eq!(act(&Command::SeekBy(-5_000_000)), ("playback.seek", json!({"relative": true, "value": -5.0})));
    assert_eq!(act(&Command::SetPosition(90_000_000)), ("playback.seek", json!({"value": 90.0})));
    assert_eq!(act(&Command::SetVolume(0.5)), ("playback.volume", json!({"value": 50.0})));
    assert_eq!(act(&Command::SetVolume(3.0)).1, json!({"value": 100.0}));
}

#[test]
fn a_volume_that_is_not_a_number_is_ignored() {
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(action(&Command::SetVolume(v)), None);
    }
}

/// What an absolute path starts with.
const DRIVE: &str = if cfg!(windows) { "C:" } else { "" };

fn address(path: &str) -> String {
    format!("file://{}{DRIVE}{path}", if cfg!(windows) { "/" } else { "" })
}

fn playing() -> Playing {
    Playing { path: "/m/a.flac".into(), title: "T".into(), artist: "A".into(), album: "B".into(), artwork: format!("{DRIVE}/c/x.jpg"), playing: true, total: 120.0, ..Playing::default() }
}

#[test]
fn what_plays_is_told_as_it_is_drawn() {
    let now = playing();
    let told = track(&now);
    assert_eq!((told.title.as_str(), told.artist.as_str(), told.album.as_str()), ("T", "A", "B"));
    assert_eq!(told.length, Some(Duration::from_secs(120)));
    assert_eq!(told.art_url.as_deref(), Some(address("/c/x.jpg").as_str()));
    assert_eq!(status(&now), Status::Playing);
    assert_eq!(status(&Playing { paused: true, ..now.clone() }), Status::Paused);
    assert_eq!(status(&Playing::default()), Status::Stopped);
    assert_eq!(track(&Playing::default()).art_url, None);
}

#[test]
fn a_cover_is_only_a_local_path_and_is_percent_encoded() {
    let with = |artwork: &str| track(&Playing { artwork: artwork.into(), ..playing() }).art_url;
    assert_eq!(with(&format!("{DRIVE}/music/Some Album/cover?x#1.jpg")).as_deref(), Some(address("/music/Some%20Album/cover%3Fx%231.jpg").as_str()));
    assert_eq!(with("https://example.org/cover.jpg?token=secret"), None);
    assert_eq!(with("http://example.org/c.png"), None);
    assert_eq!(with("cover.jpg"), None);
    assert_eq!(with("relative/dir/cover.jpg"), None);
    assert_eq!(with(&format!("/{}", "a".repeat(3000))), None);
}

#[test]
fn text_has_no_control_characters_and_is_capped() {
    let told = track(&Playing { title: format!("a\u{0}b\nc\u{7f}{}", "x".repeat(400)), artist: "\u{1b}[31mred".into(), ..playing() });
    assert!(told.title.starts_with("abc") && told.title.chars().count() == 256, "{}", told.title.len());
    assert!(!told.title.chars().any(char::is_control));
    assert_eq!(told.artist, "[31mred");
}

/// Records what the desktop is told, in order.
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<String>>>);

impl Recorder {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
    fn put(&self, line: String) {
        self.0.lock().unwrap().push(line);
    }
}

impl Desk for Recorder {
    fn set_track(&self, track: &Track) {
        self.put(format!("track {}", track.title));
    }
    fn set_status(&self, status: Status, position: Option<Duration>) {
        self.put(format!("status {status:?} {:?}", position.map(|p| p.as_secs())));
    }
    fn set_volume(&self, volume: f64) {
        self.put(format!("volume {volume}"));
    }
    fn seeked(&self, position: Duration) {
        self.put(format!("seeked {}", position.as_secs()));
    }
}

#[test]
fn the_wiring_asks_the_app_and_tells_the_desktop() {
    let (ask, asked) = channel();
    let recorder = Recorder::default();
    let mut media = Media::with(recorder.clone(), asked);
    let start = Instant::now();
    let mut ran = Vec::new();
    let sync = |media: &mut Media<Recorder>, now: &Playing, at: Duration, ran: &mut Vec<String>| {
        media.sync_with(now, 0.5, start + at, &mut |name, _| ran.push(name.to_string()));
    };

    // The first tick tells everything, with the position.
    sync(&mut media, &playing(), Duration::ZERO, &mut ran);
    assert_eq!(recorder.take(), ["track T", "status Playing Some(0)", "volume 0.5"]);

    // Playback moving on as it should tells nothing.
    sync(&mut media, &Playing { seconds: 10.0, ..playing() }, Duration::from_secs(10), &mut ran);
    assert!(recorder.take().is_empty());

    // A jump of the position is a seek.
    sync(&mut media, &Playing { seconds: 60.0, ..playing() }, Duration::from_secs(11), &mut ran);
    assert_eq!(recorder.take(), ["seeked 60"]);

    // A new track tells the track and the status with its position.
    let next = Playing { title: "U".into(), seconds: 1.0, ..playing() };
    sync(&mut media, &next, Duration::from_secs(12), &mut ran);
    assert_eq!(recorder.take(), ["track U", "status Playing Some(1)"]);

    // A pause, and a volume.
    media.sync_with(&Playing { paused: true, seconds: 1.0, ..next.clone() }, 0.2, start + Duration::from_secs(13), &mut |_, _| {});
    assert_eq!(recorder.take(), ["status Paused Some(1)", "volume 0.2"]);

    // What the desktop asks runs the key actions; a volume that is no number runs nothing.
    ask.send(Command::Next).unwrap();
    ask.send(Command::SetVolume(f64::NAN)).unwrap();
    ask.send(Command::PlayPause).unwrap();
    sync(&mut media, &next, Duration::from_secs(14), &mut ran);
    assert_eq!(ran, ["playback.next", "playback.toggle"]);
}

#[test]
fn main_starts_the_services_but_not_chilpas_media_controls() {
    let main = include_str!("../src/main.rs");
    for call in ["api.start_plugins()", "api.start_scrobbling()", "api.start_servers()"] {
        assert!(main.contains(call), "{call}");
    }
    // `start_services` also starts Chilpa's own media controls; only the run that upgrades the library may call it.
    assert_eq!(main.matches("start_services()").count(), 1);
    assert!(main.contains("fn upgrade_and_leave"));
    let (before, after) = main.split_once("fn upgrade_and_leave").unwrap();
    assert!(!before.contains("start_services()") && after.contains("start_services()"));
}
