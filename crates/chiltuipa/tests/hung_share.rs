//! Tests for startup and shutdown when a music folder or network share does not answer (#326).

use chiltuipa::library_user::User;
use chiltuipa::overlay::{already_running, already_running_for};
use chiltuipa::startup_wait::{draw_waiting, folder_label, wait_for_startup, waiting_lines, waiting_message, waiting_target, QuitInput, Reasons, WaitAction, Waiting};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

struct ReleaseOnDrop(Option<mpsc::Sender<()>>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chiltuipa-hung-share-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("chilpa")).unwrap();
    dir
}

fn press(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new_with_kind(code, modifiers, KeyEventKind::Press))
}

#[test]
fn waiting_target_reads_listenlist_and_queue_without_touching_track_path() {
    let dir = temp_dir("target");
    let listenlist = serde_json::json!({
        "active": 2,
        "buffers": [
            { "id": 1, "cursor": 0, "paths": ["/mnt/other/a.flac"] },
            { "id": 2, "cursor": 1, "paths": ["/mnt/nas/rock/01.flac", "/mnt/nas/jazz/02.flac"] }
        ]
    });
    std::fs::write(dir.join("chilpa/listenlist.json"), listenlist.to_string()).unwrap();
    assert_eq!(waiting_target(Some(&dir)).as_deref(), Some("/mnt/nas/jazz"));

    // A buffer that ran out is not restored and does not block startup.
    let ran_out = serde_json::json!({
        "active": 2,
        "buffers": [
            { "id": 2, "cursor": 0, "ran_out": true, "paths": ["/mnt/nas/jazz/02.flac"] }
        ]
    });
    std::fs::write(dir.join("chilpa/listenlist.json"), ran_out.to_string()).unwrap();
    assert_eq!(waiting_target(Some(&dir)), None);

    // Falls back to legacy queue.json when listenlist has no active track.
    let queue = serde_json::json!({
        "entries": [{ "path": "/mnt/share/Album/Track 1.flac" }]
    });
    std::fs::write(dir.join("chilpa/queue.json"), queue.to_string()).unwrap();
    assert_eq!(waiting_target(Some(&dir)).as_deref(), Some("/mnt/share/Album"));

    // What is not a file has no folder: a web address, a song of a plugin or a server, a disc (#469).
    for other in ["https://example.com/stream.mp3", "remote:plugin/app.example.first/track/12", "remote:3/ab/cd.flac", "cdda:/dev/sr0"] {
        assert_eq!(folder_label(other), None, "{other}");
    }
    assert_eq!(folder_label(""), None);
    // Control characters are stripped before display.
    assert!(!folder_label("/mnt/bad\x1b[31m/track.flac").unwrap().contains('\x1b'));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fast_startup_returns_without_showing_waiting_screen() {
    let leave = AtomicBool::new(false);
    let mut shown = false;
    let mut drawn = false;
    let result = wait_for_startup(
        || 42u32,
        || Waiting::Folder("/mnt/share/Music".into()),
        Duration::from_millis(500),
        &leave,
        |_| shown = true,
        |_, _| drawn = true,
        |_| None,
    );
    assert_eq!(result, Some(42));
    assert!(!shown && !drawn, "waiting screen must not flash on a fast start");
}

#[test]
fn slow_startup_shows_screen_within_two_seconds_and_quits_on_ctrl_q() {
    let leave = AtomicBool::new(false);
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let _release = ReleaseOnDrop(Some(gate_tx));
    let started = Instant::now();
    let mut shown_at = None;
    let mut shown_msg = String::new();
    let mut screen = Vec::new();
    let mut sent = false;

    let result = wait_for_startup(
        move || {
            let _ = gate_rx.recv();
            1u8
        },
        || Waiting::Folder("/mnt/hung-share/Music".into()),
        Duration::from_millis(80),
        &leave,
        |msg| {
            shown_at = Some(started.elapsed());
            shown_msg = msg.to_string();
        },
        |target, cmd| {
            let _ = draw_waiting(&mut screen, target, cmd);
        },
        |_| {
            if !sent {
                sent = true;
                Some(press(KeyCode::Char('q'), KeyModifiers::CONTROL))
            } else {
                None
            }
        },
    );
    let total = started.elapsed();
    drop(_release);

    assert_eq!(result, None, "Ctrl+Q must end startup wait immediately");
    assert!(shown_at.unwrap() < Duration::from_secs(2), "first screen took {:?}", shown_at);
    assert!(total < Duration::from_secs(5), "quit took {total:?}");
    assert!(shown_msg.contains("/mnt/hung-share/Music"), "{shown_msg}");
    let text = String::from_utf8_lossy(&screen);
    assert!(text.contains("Waiting for /mnt/hung-share/Music to answer"), "{text}");
    assert!(text.contains("Ctrl+Q") && text.contains(":q"), "{text}");
}

#[test]
fn slow_startup_quits_on_colon_q_command_even_while_read_hangs() {
    let leave = AtomicBool::new(false);
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let _release = ReleaseOnDrop(Some(gate_tx));
    let mut events = vec![
        press(KeyCode::Char(':'), KeyModifiers::NONE),
        press(KeyCode::Char('q'), KeyModifiers::NONE),
        press(KeyCode::Enter, KeyModifiers::NONE),
    ]
    .into_iter();
    let mut frames = Vec::new();

    let started = Instant::now();
    let result = wait_for_startup(
        move || {
            let _ = gate_rx.recv();
            1u8
        },
        || Waiting::Folder("/mnt/nas/Classical".into()),
        Duration::from_millis(50),
        &leave,
        |_| {},
        |target, cmd| frames.push(waiting_lines(target, cmd).join("\n")),
        |_| events.next(),
    );
    let elapsed = started.elapsed();
    drop(_release);

    assert_eq!(result, None, ":q must quit while the read is still blocked");
    assert!(elapsed < Duration::from_secs(5), ":q took {elapsed:?}");
    assert!(frames.iter().any(|f| f.contains(":q")), "typed command should be echoed: {frames:?}");
}

#[test]
fn slow_startup_quits_when_leave_signal_flag_is_set() {
    let leave = AtomicBool::new(false);
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let _release = ReleaseOnDrop(Some(gate_tx));
    let started = Instant::now();
    let result = wait_for_startup(
        move || {
            let _ = gate_rx.recv();
            1u8
        },
        || Waiting::Starting,
        Duration::from_millis(50),
        &leave,
        |_| {
            leave.store(true, std::sync::atomic::Ordering::Relaxed);
        },
        |_, _| {},
        |_| None,
    );
    drop(_release);
    assert_eq!(result, None);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn quit_input_ignores_unrelated_keys_and_escape_cancels_command() {
    let mut input = QuitInput::default();
    assert_eq!(input.handle_key(KeyEvent::new_with_kind(KeyCode::Char('x'), KeyModifiers::NONE, KeyEventKind::Press)), WaitAction::Continue);
    assert_eq!(input.handle_key(KeyEvent::new_with_kind(KeyCode::Char(':'), KeyModifiers::NONE, KeyEventKind::Press)), WaitAction::Continue);
    assert_eq!(input.line(), ":");
    assert_eq!(input.handle_key(KeyEvent::new_with_kind(KeyCode::Char('q'), KeyModifiers::NONE, KeyEventKind::Press)), WaitAction::Continue);
    assert_eq!(input.line(), ":q");
    assert_eq!(input.handle_key(KeyEvent::new_with_kind(KeyCode::Char('\x1b'), KeyModifiers::NONE, KeyEventKind::Press)), WaitAction::Continue);
    assert_eq!(input.line(), ":q");
    assert_eq!(input.handle_key(KeyEvent::new_with_kind(KeyCode::Esc, KeyModifiers::NONE, KeyEventKind::Press)), WaitAction::Continue);
    assert_eq!(input.line(), "");
    assert_eq!(input.handle_key(KeyEvent::new_with_kind(KeyCode::Char('c'), KeyModifiers::CONTROL, KeyEventKind::Press)), WaitAction::Quit);
}

#[test]
fn the_screen_names_what_is_waited_for_or_says_that_it_is_starting() {
    let screen = |waiting: &Waiting| waiting_lines(waiting, "").join("\n");
    assert_eq!(waiting_message(&Waiting::Folder("/mnt/nas/Jazz".into())), "Waiting for /mnt/nas/Jazz to answer...");
    assert!(screen(&Waiting::Folder("/mnt/nas/Jazz".into())).contains("The music folder is not answering yet."));
    for other in [Waiting::Starting, Waiting::Library(User::Chilpa), Waiting::Library(User::Other)] {
        assert!(!screen(&other).contains("music folder"), "{}", screen(&other));
        assert!(screen(&other).contains("Ctrl+Q"), "{}", screen(&other));
    }
    assert!(screen(&Waiting::Starting).contains("still starting"));
    assert!(screen(&Waiting::Library(User::Chilpa)).contains("Chilpa is running and may be busy with the library."));
    assert!(screen(&Waiting::Library(User::Other)).contains("The library is in use by another program."));
}

/// A session whose first song is `path`, and what a start with it is said to wait for once the system has had
/// time to answer about that song.
fn reason_for(name: &str, path: &str) -> Waiting {
    let dir = temp_dir(name);
    let queue = serde_json::json!({ "entries": [{ "path": path }] });
    std::fs::write(dir.join("chilpa/queue.json"), queue.to_string()).unwrap();
    let mut reasons = Reasons::new(Some(&dir), None, Arc::new(AtomicBool::new(false)));
    let until = Instant::now() + Duration::from_secs(10);
    while reasons.now() != Waiting::Starting && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = std::fs::remove_dir_all(&dir);
    reasons.now()
}

#[test]
fn a_folder_that_answers_and_a_streamed_song_are_not_blamed() {
    // The song is gone and its folder says so at once: that is an answer.
    assert_eq!(reason_for("answers", "/nonexistent/chiltuipa/song.flac"), Waiting::Starting);
    assert_eq!(reason_for("streamed", "remote:plugin/app.example.first/track/12"), Waiting::Starting);
}

#[test]
fn a_refused_library_is_named_and_forgotten_when_it_opened() {
    let refused = Arc::new(AtomicBool::new(true));
    let mut reasons = Reasons::new(None, None, refused.clone());
    assert!(matches!(reasons.now(), Waiting::Library(_)));
    refused.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(reasons.now(), Waiting::Library(_)), "a moment without the lock is not the end of it");
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(reasons.now(), Waiting::Starting);
}

#[test]
fn the_screen_is_drawn_again_when_the_reason_changes() {
    let leave = AtomicBool::new(false);
    let mut frames = Vec::new();
    let mut asked = 0;
    let result = wait_for_startup(
        || std::thread::sleep(Duration::from_millis(900)),
        || {
            asked += 1;
            if asked == 1 { Waiting::Library(User::Other) } else { Waiting::Starting }
        },
        Duration::from_millis(20),
        &leave,
        |_| {},
        |waiting, _| frames.push(waiting.clone()),
        |wait| {
            std::thread::sleep(wait);
            None
        },
    );
    assert_eq!(result, Some(()));
    assert_eq!(frames, [Waiting::Library(User::Other), Waiting::Starting], "once for each reason");
}

#[test]
fn already_running_message_names_process_and_way_out() {
    assert_eq!(already_running_for(None), already_running());
    let with_pid = already_running_for(Some(9876));
    assert!(with_pid.contains("already running") && with_pid.contains("9876"), "{with_pid}");
    assert!(with_pid.contains(if cfg!(windows) { "taskkill /PID 9876" } else { "kill 9876" }), "{with_pid}");
}

#[test]
fn a_start_that_panics_is_not_a_clean_end() {
    let leave = AtomicBool::new(false);
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wait_for_startup(|| -> u8 { panic!("the start broke") }, || Waiting::Starting, Duration::from_secs(20), &leave, |_| {}, |_, _| {}, |_| None)
    }));
    assert!(ended.is_err());
}
