//! Leaving while an endless play runs: the refill is in the window's tick, so the window queues what a day of it would
//! give when it goes, and a window that comes back goes on from there. The player is a real host with a real facade
//! (temporary profile, generated songs, the file output); the window is a client of it, as in `ban_player`.
#![cfg(unix)]


mod common;

use chilpa_api::TrackRow;
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_tui_player::{Config, Host};
use chiltuipa::app::{App, Playback};
use chiltuipa::player::client::RemotePlayer;
use chiltuipa::player::FacadeEngine;
use common::{playable_wav, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn songs(root: &Path) {
    let put = |artist: &str, album: &str, title: &str, genre: &str, long: bool| {
        let place = root.join(artist).join(album);
        std::fs::create_dir_all(&place).unwrap();
        let tags = [("TIT2", title), ("TPE1", artist), ("TPE2", artist), ("TALB", album), ("TRCK", "1"), ("TCON", genre)];
        if long { common::long_wav(&place.join(format!("{title}.wav")), &tags) } else { playable_wav(&place.join(format!("{title}.wav")), &tags) }
    };
    for n in 1..=25 {
        put("Jazz Quintet", "Blue Room", &format!("Blue {n:03}"), "Jazz", false);
    }
    // One more song of the jazz, by a guest of an artist that one test bans (the deck of the others skips it when it counts rounds).
    {
        let place = root.join("Jazz Quintet feat. Ghost Singer").join("Blue Room");
        std::fs::create_dir_all(&place).unwrap();
        let tags = [("TIT2", "Blue Guest"), ("TPE1", "Jazz Quintet feat. Ghost Singer"), ("TPE2", "Jazz Quintet"), ("TALB", "Blue Room"), ("TRCK", "1"), ("TCON", "Jazz")];
        playable_wav(&place.join("Blue Guest.wav"), &tags);
    }
    // A song that no word of the tests names, and a blocked-by-nothing genre: the theme stays on the jazz.
    put("Folk Duo", "Fields", "Hay", "Folk", false);
    for n in 1..=5 {
        put("Ember Band", "Embers", &format!("Ember {n}"), "Soul", false);
    }
    for n in 1..=70 {
        put(&format!("Glow Artist {n}"), "Glows", &format!("Glow {n:03}"), "Soul", true);
    }
}

struct Runtime(PathBuf);

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Lock;
impl HoldsProfileLock for Lock {}

struct Rig {
    host: Option<Host>,
    paths: SocketPaths,
    _runtime: Runtime,
}

impl Rig {
    fn start() -> Rig {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("pl-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let paths = SocketPaths::new(Some(&dir), "test").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        let host = Host::start(listener, || {
            let mut api = chiltuipa::services::new_facade();
            api.use_output("file:capture", false);
            FacadeEngine::new(api)
        }, Config::new("test", 9)).unwrap();
        Rig { host: Some(host), paths, _runtime: Runtime(dir) }
    }

    fn client(&self) -> RemotePlayer {
        RemotePlayer::connect(&self.paths, "test", Duration::from_secs(10)).expect("connect")
    }

    fn window(&self) -> App {
        let mut api = chiltuipa::services::new_facade();
        api.use_output("file:capture", false);
        api.clear_queue();
        let mut app = App::with_playback(api, common::terminal(false, false), true, Playback::remote(self.client()));
        settle(&mut app, 110, 40);
        app
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(host) = self.host.take() {
            host.handle().shutdown(false);
            let _ = host.wait();
        }
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

fn run(app: &mut App, for_ms: u64) {
    let until = Instant::now() + Duration::from_millis(for_ms);
    while Instant::now() < until {
        app.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn until(app: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        assert!(Instant::now() < end, "never: {what}");
        app.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The paths of the player's queue.
fn queue_of(app: &mut App, watcher: &RemotePlayer) -> Vec<String> {
    let ids: Vec<i64> = watcher.model().queue.iter().map(|q| q.track as i64).collect();
    app.api.track_rows(&ids).into_iter().flatten().map(|row: TrackRow| row.path).collect()
}

fn started(rig: &Rig, words: &str, watcher: &RemotePlayer) -> App {
    let mut app = rig.window();
    press(&mut app, &format!(":play {words}\n"));
    until(&mut app, "the player plays", |app| app.now.playing && watcher.model().queue.len() >= 5);
    run(&mut app, 500);
    app
}

#[test]
fn leaving_queues_a_day_of_the_theme_and_a_window_that_comes_back_goes_on_without_doubling_it() {
    let _turn = turn_with(songs);
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = started(&rig, "jazz", &watcher);
    let before = watcher.model().queue.len();
    assert!(before < 100, "a window that stays queues only a few songs ahead: {before}");

    let began = Instant::now();
    let said = app.play_leave().expect("a line that says how long the music plays on");
    println!("leaving took {} ms", began.elapsed().as_millis());
    assert!(began.elapsed() < Duration::from_millis(500), "leaving took {:?}", began.elapsed());
    assert!(said.starts_with("chiltuipa is still running in the background, with about 24 hours of music left."), "{said}");
    until(&mut app, "the player holds a day of songs", |_| watcher.model().queue.len() >= 300);
    let queue = queue_of(&mut app, &watcher);
    assert!(queue.len() <= 500, "{}", queue.len());
    assert!(queue.iter().all(|p| p.contains("Jazz Quintet")), "off the theme");
    // No song comes twice before all 25 were played, round after round.
    for round in queue.iter().filter(|p| !p.contains("Ghost Singer")).cloned().collect::<Vec<_>>().chunks(25).filter(|c| c.len() == 25).take(10) {
        let mut once: Vec<&String> = round.iter().collect();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), 25, "a song came twice in one round");
    }
    let held = watcher.model().queue.len();
    drop(app);

    // The window comes back: it finds the theme again, queues nothing and does not start anything.
    let mut again = rig.window();
    until(&mut again, "it knows the theme", |app| app.play_running());
    run(&mut again, 1_500);
    assert_eq!(watcher.model().queue.len(), held, "the queue was doubled or restarted");
    assert!(again.now.playing);
}

#[test]
fn a_banned_artist_as_a_guest_is_not_in_the_deck_the_window_leaves_behind() {
    let _turn = turn_with(songs);
    std::fs::write(chiltuipa::config::Config::path().expect("a config folder"), "ban_strict = on\n").unwrap();
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = started(&rig, "jazz", &watcher);
    assert_eq!(app.api.blacklist_toggle_artist("Ghost Singer", ""), Some(true));
    // At once, with no tick of the window between: the sweep of a window that stays has not looked yet.
    app.leave_with_music().expect("the line that says how long the music plays on");
    until(&mut app, "the player holds a day of songs", |_| watcher.model().queue.len() >= 300);
    // The window is gone: no tick of it follows, so what the player holds now is what stays. (The queue is read
    // from the player's model, not through the window's own loop.)
    let end = Instant::now() + Duration::from_secs(30);
    while watcher.model().queue.len() < 100 {
        assert!(Instant::now() < end, "the player never held the deck");
        std::thread::sleep(Duration::from_millis(20));
    }
    // What the sweep takes out leaves the player's queue by its own orders, which take a moment.
    let end = Instant::now() + Duration::from_secs(5);
    let guests = loop {
        let ids: Vec<i64> = watcher.model().queue.iter().map(|q| q.track as i64).collect();
        let guests = app.api.track_rows(&ids).into_iter().flatten().filter(|row: &TrackRow| row.artist.contains("Ghost Singer")).count();
        if guests == 0 || Instant::now() > end {
            break guests;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(guests, 0, "a banned guest is in the deck the window leaves behind");
}

#[test]
fn a_song_swarm_gets_the_next_lists_when_the_window_leaves() {
    let _turn = turn_with(songs);
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = started(&rig, "ember", &watcher);
    let before = watcher.model().queue.len();
    let said = app.play_leave();
    // Only 75 songs fit: when nothing new is left the songs go round again, never silence.
    until(&mut app, "a day of songs is queued", |_| watcher.model().queue.len() >= 300);
    let queue = queue_of(&mut app, &watcher);
    assert!(queue.len() <= 500, "{}", queue.len());
    assert!(queue.len() > before + 100, "{before} then {}", queue.len());
    assert!(said.is_none_or(|s| s.starts_with("chiltuipa is still running in the background, with about ")));
}

#[test]
fn a_window_with_no_endless_play_leaves_nothing_queued_and_says_nothing_new() {
    let _turn = turn_with(songs);
    let rig = Rig::start();
    let watcher = rig.client();
    let mut app = rig.window();
    run(&mut app, 300);
    assert_eq!(app.play_leave(), None);
    assert_eq!(watcher.model().queue.len(), 0);
}

#[test]
fn later_window_on_endless_swarm_can_keep_as_playlist() {
    let _turn = turn_with(songs);
    let rig = Rig::start();
    let watcher = rig.client();
    let first = started(&rig, "ember", &watcher);
    // The first window has NOT called play_leave(); the swarm state was saved when it queued songs.
    assert!(chiltuipa::config::Config::path().expect("config path").with_file_name("play-leave.json").exists());
    let mut second = rig.window();
    until(&mut second, "second window sees the playing song", |app| !app.now.path.is_empty());
    second.play_tick();
    press(&mut second, ":swarm keep\n");
    assert_ne!(second.notice, "There is no Song Swarm to save", "expected :swarm keep to find the restored swarm");
    assert!(second.picker.is_some(), "expected playlist picker to open for :swarm keep");
    drop(first);
}

/// Numbers on a big real library, run by hand with the profile of a copy in the environment
/// (`CHILTUIPA_REAL_WORDS="a|b"`, see docs/test-plan.md): how long leaving takes and how many songs it queued.
/// It prints counts and times only, never a name.
#[test]
#[ignore = "needs a big library of its own"]
fn real_leaving_numbers() {
    let Ok(words) = std::env::var("CHILTUIPA_REAL_WORDS") else { return };
    for typed in words.split('|') {
        let rig = Rig::start();
        let watcher = rig.client();
        let mut app = rig.window();
        press(&mut app, &format!(":{typed}\n"));
        until(&mut app, "the player plays", |app| app.now.playing);
        run(&mut app, 3_000);
        let before = watcher.model().queue.len();
        let began = Instant::now();
        let said = app.play_leave();
        let took = began.elapsed().as_millis();
        let end = Instant::now() + Duration::from_secs(60);
        let mut last = 0;
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(500));
            let now = watcher.model().queue.len();
            if now == last && now > before {
                break;
            }
            last = now;
        }
        println!("REAL kind={} before={before} leaving_ms={took} queue_after={} said={}", typed.split_whitespace().next().unwrap_or(""), watcher.model().queue.len(), said.unwrap_or_default().split('.').next().unwrap_or(""));
    }
}
