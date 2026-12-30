//! The sleep timer and the A-B loop in the program: the timer stops what plays at its time, whatever was
//! started after it was set, and says so; a loop is said and let go. Sound goes to a file as fast as a
//! song plays (`CHILPA_CAPTURE_REALTIME`).

mod common;

use chiltuipa::app::App;
use chiltuipa::reader::{Reader, Wanted};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn line(app: &mut App, text: &str) {
    for c in format!(":{text}").chars() {
        key(app, KeyCode::Char(c));
    }
    key(app, KeyCode::Enter);
}

/// Plays the first song of the album in row `at` of the list.
fn play_album(app: &mut App, at: usize) {
    app.api.set_repeat(chilpa_api::Repeat::All);
    line(app, "go library");
    settle(app, 100, 30);
    key(app, KeyCode::Home);
    for _ in 0..at {
        key(app, KeyCode::Down);
    }
    key(app, KeyCode::Enter);
    settle(app, 100, 30);
    key(app, KeyCode::Enter);
    // `playing` is true from the key on. Until the song sounds it has no title, so the screen reader keeps what changed
    // for later, and "Loading…" stands before the timers, which a narrow line then cuts off.
    wait(app, "a song sounds", |app| app.now.playing && !app.now.loading && !app.now.title.is_empty());
}

fn playing() -> App {
    // Slow sound, so that a song of a second still plays a second later.
    std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
    let mut app = app(true, false);
    settle(&mut app, 100, 30);
    play_album(&mut app, 0);
    app
}

#[test]
fn the_timer_stops_what_was_started_after_it_was_set_and_says_so() {
    let _turn = turn();
    let mut app = playing();
    line(&mut app, "sleep 30");
    assert_eq!(app.notice, "sleep 30 min left");
    // Stopped, or the queue came to its end, and another record: the facade forgets its timer, the listener does not.
    app.api.stop();
    app.tick();
    play_album(&mut app, 1);
    app.tick();
    assert_eq!(app.timers_text(), ["sleep 30 min left"]);
    let left = app.api.sleep_timer_remaining().expect("the facade has the timer again");
    assert!(left > Duration::from_secs(29 * 60), "{left:?}");
    // The same with a timer about to end.
    app.api.set_sleep_timer(Some(Duration::from_secs(8)));
    app.tick();
    let due = Instant::now() + Duration::from_secs(8);
    app.api.stop();
    play_album(&mut app, 0);
    assert!(Instant::now() < due, "started before the timer ends");
    assert!(app.now.playing);
    wait(&mut app, "the timer ends", |app| app.notice.starts_with("Sleep timer ended"));
    assert!(Instant::now() >= due - Duration::from_millis(50), "not early");
    assert_eq!(app.notice, "Sleep timer ended, playback stopped");
    for _ in 0..30 {
        app.tick();
        assert!(!app.now.playing, "it stays silent");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app.timers_text().is_empty() && !app.quit, "the program stays open");
}

#[test]
fn the_end_of_the_timer_stops_the_music_at_once_but_does_not_talk_into_a_command_being_typed() {
    let _turn = turn();
    let mut app = playing();
    app.api.set_sleep_timer(Some(Duration::from_millis(300)));
    app.tick();
    for c in ":see".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    let notice = app.notice.clone();
    wait(&mut app, "the music stops", |app| !app.now.playing);
    app.tick();
    assert_eq!(app.notice, notice, "said later");
    key(&mut app, KeyCode::Esc);
    app.tick();
    assert_eq!(app.notice, "Sleep timer ended, playback stopped");
}

#[test]
fn a_timer_is_taken_back_and_shown_on_a_narrow_line() {
    let _turn = turn();
    let mut app = playing();
    line(&mut app, "sleep 90");
    let narrow = settle(&mut app, 40, 20);
    assert!(narrow.contains("sleep 1 h 30 min left"), "{narrow}");
    line(&mut app, "sleep off");
    assert_eq!(app.notice, "Sleep timer off");
    app.tick();
    assert!(app.api.sleep_timer_remaining().is_none() && app.timers_text().is_empty());
    assert!(app.now.playing, "taking it back stops nothing");
    app.api.stop();
}

#[test]
fn a_loop_is_said_let_go_and_refused_without_a_song() {
    let _turn = turn();
    let mut app = playing();
    wait(&mut app, "the length is known", |app| app.now.total > 0.0);
    line(&mut app, "loop a");
    assert!(app.notice.starts_with("loop from 0:0"), "{}", app.notice);
    line(&mut app, "loop off");
    assert_eq!(app.notice, "Loop off");
    app.api.stop();
    app.tick();
    line(&mut app, "loop a");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("The loop cannot be marked here"), "{screen}");
    key(&mut app, KeyCode::Esc);
    // The same as a key bound to the action.
    app.run("playback.loop", &serde_json::Value::Null);
    assert_eq!(app.notice, "A loop needs a playing track whose length is known");
}

#[test]
fn stop_after_toggles_shows_in_status_and_refuses_when_stopped() {
    let _turn = turn();
    let mut app = app(true, false);
    settle(&mut app, 100, 30);
    line(&mut app, "stopafter on");
    assert!(!app.stop_after_on());
    assert_eq!(app.notice, "Nothing is playing");

    play_album(&mut app, 0);
    line(&mut app, "stopafter on");
    assert!(app.stop_after_on());
    assert_eq!(app.notice, "Stop after track on");
    assert!(app.timers_text().iter().any(|t| t == "Stop after track"));
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Stop after track"), "{screen}");

    // Toggle off via bare :stopafter.
    line(&mut app, "stopafter");
    assert!(!app.stop_after_on());
    assert_eq!(app.notice, "Stop after track off");
    assert!(!app.timers_text().iter().any(|t| t == "Stop after track"));

    // :sleep end enables the same stop-after-track flag.
    line(&mut app, "sleep end");
    assert!(app.stop_after_on());
    assert_eq!(app.notice, "Stop after track on");

    // Action binding toggles off cleanly.
    app.run("playback.stopAfter", &serde_json::Value::Null);
    assert!(!app.stop_after_on());
    assert_eq!(app.notice, "Stop after track off");

    app.api.stop();
}

/// One look at the window, and what the screen reader has in its place then.
fn spoken(app: &mut App) -> String {
    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let place = app.reader.place;
    common::text(screen.backend()).lines().skip(usize::from(place.y)).take(usize::from(place.height)).map(str::trim).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_screen_reader_hears_the_toggle_once() {
    let _turn = turn();
    let mut app = playing();
    app.reader = Reader::new(Wanted::On);
    settle(&mut app, 100, 30);
    line(&mut app, "stopafter on");
    let said = spoken(&mut app);
    assert_eq!(said.matches("Stop after track on").count(), 1, "{said}");
    // Changed without a notice of this window: the state itself is said.
    app.api.set_stop_after(None);
    let said = spoken(&mut app);
    assert_eq!(said.matches("Stop after track off").count(), 1, "{said}");
    app.api.stop();
}

#[test]
fn stop_after_stops_at_track_end_keeps_queue_and_resets() {
    let _turn = turn();
    let mut app = playing();
    let queue_before = app.api.queue_paths().to_vec();
    assert!(queue_before.len() >= 2, "need at least two tracks in queue: {queue_before:?}");
    let first_index = app.api.now_playing().index;

    // Arm with repeat all active to verify stop-after wins over repeat.
    app.api.set_repeat(chilpa_api::Repeat::All);
    line(&mut app, "stopafter on");
    assert!(app.stop_after_on());

    // Wait for the current track to finish.
    wait(&mut app, "stop after track ended playback", |app| !app.now.playing);
    app.tick();

    assert_eq!(app.api.queue_paths(), queue_before, "queue must stay intact");
    assert!(!app.stop_after_on(), "flag must reset automatically");
    assert_eq!(app.notice, "Stopped after track");
    assert!(!app.timers_text().iter().any(|t| t == "Stop after track"));
    assert_eq!(app.api.now_playing().index, first_index, "did not advance past the stopped track");
}

#[test]
fn stop_after_with_repeat_one_stops_and_resets() {
    let _turn = turn();
    let mut app = playing();
    let queue_before = app.api.queue_paths().to_vec();
    app.api.set_repeat(chilpa_api::Repeat::One);
    line(&mut app, "stopafter on");
    assert!(app.stop_after_on());

    wait(&mut app, "stop after track ended playback with repeat one", |app| !app.now.playing);
    app.tick();

    assert_eq!(app.api.queue_paths(), queue_before, "queue must stay intact");
    assert!(!app.stop_after_on(), "flag must reset automatically");
    assert_eq!(app.notice, "Stopped after track");
}
