//! What a player does at the edges: a window that joins late, a shuffled queue, a loop that panics,
//! `Shutdown` as the first message, and the commands and limits added to protocol 1.0.

mod common;

use std::time::{Duration, Instant};

use chilpa_remote::state::Mode;
use chilpa_remote::unix::{connect, Policy, TransportError};
use chilpa_remote::*;
use chilpa_tui_player::EndReason;
use common::*;

fn ok(r: CmdResult) -> bool {
    r == CmdResult::Ok
}

fn bad() -> CmdResult {
    CmdResult::Err {
        code: Code::BadRequest,
        args: Vec::new(),
    }
}

/// Reads until the next `SnapshotBegin` and returns its transport.
fn begin_of(stream: &mut std::os::unix::net::UnixStream) -> Transport {
    loop {
        if let Message::SnapshotBegin { transport, .. } =
            recv(stream, Duration::from_secs(10)).expect("a snapshot")
        {
            return transport;
        }
    }
}

#[test]
fn a_window_that_joins_later_is_told_where_the_track_is_now() {
    let engine = FakeEngine::new(3, Mode::Playing);
    engine.with(|f| {
        f.dur = 600_000;
        f.run_clock = true;
    });
    let rig = Rig::start(engine, |c| c.poll_playing = Duration::from_millis(50));
    let _first = rig.window();
    std::thread::sleep(Duration::from_millis(1500));
    let mut raw = rig.raw();
    write_frame(&mut raw, &hello(CURRENT)).unwrap();
    assert!(matches!(
        recv(&mut raw, Duration::from_secs(5)),
        Some(Message::Welcome { .. })
    ));
    write_frame(
        &mut raw,
        &Message::Subscribe {
            topics: vec![Topic::Playback],
        },
    )
    .unwrap();
    let t = begin_of(&mut raw);
    // About 1500 ms plus the start; wide enough for a loaded machine, far from the 0 or the
    // "last change" that an unextrapolated anchor gives.
    assert!(t.playing && (1400..=6000).contains(&t.position_ms), "{t:?}");
}

#[test]
fn a_shuffled_queue_reaches_a_window_as_one_snapshot_and_not_as_moves() {
    let engine = FakeEngine::new(3000, Mode::Paused);
    let rig = Rig::start(engine, |c| c.poll_idle = Duration::from_millis(40));
    let mut w = rig.window();
    let tracks_before: Vec<u64> = w
        .mirror
        .model()
        .unwrap()
        .queue
        .iter()
        .map(|q| q.track)
        .collect();
    rig.engine.with(|f| {
        let n = f.queue.len();
        let old = f.queue.clone();
        for i in 0..n {
            f.queue[i] = old[(i * 7 + 11) % n];
        }
        f.cur = Some(0);
    });
    let (mut moves, mut begins) = (0, 0);
    let end = Instant::now() + Duration::from_secs(10);
    let host = rig.handle();
    let want: Vec<u64> = rig.engine.with(|f| f.queue.iter().map(|q| q.0).collect());
    loop {
        let m = w.mirror.model().unwrap();
        if m.queue.iter().map(|q| q.track).eq(want.iter().copied()) && m.seq == host.model().seq {
            break;
        }
        assert!(Instant::now() < end, "the window never caught up");
        if let Some(msg) = recv(&mut w.stream, Duration::from_millis(100)) {
            match &msg {
                Message::Change {
                    change: Change::QueueMove { .. },
                    ..
                } => moves += 1,
                Message::SnapshotBegin { .. } => begins += 1,
                _ => {}
            }
            w.apply(&msg);
        }
    }
    assert_ne!(tracks_before, want);
    assert_eq!((moves, begins), (0, 1));
}

/// Waits for `Shutdown` on a window, ignoring what comes before.
fn told(w: &mut Win) -> Option<bool> {
    loop {
        match recv(&mut w.stream, Duration::from_secs(5)) {
            Some(Message::Shutdown { save }) => return Some(save),
            Some(m) => w.apply(&m),
            None => return None,
        }
    }
}

fn panics_in(place: &'static str, save_panics: bool) {
    let rig = Rig::start(FakeEngine::new(3, Mode::Playing), |c| {
        c.poll_playing = Duration::from_millis(20)
    });
    let mut w = rig.window();
    let engine = rig.engine.clone();
    engine.with(|f| {
        f.save_panics = save_panics;
        f.panic_in = Some(place);
    });
    if place == "player" {
        write_frame(
            &mut w.stream,
            &Message::Command {
                req: 99,
                cmd: Cmd::Toggle,
            },
        )
        .unwrap();
    }
    let started = Instant::now();
    assert!(told(&mut w).is_some(), "the window was not told ({place})");
    let mut rig = rig;
    let sock = rig.paths.socket().to_path_buf();
    let end = rig.host.take().unwrap().wait();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(end.reason, EndReason::LoopFailed, "{place}");
    assert_eq!(end.save_failed, save_panics, "{place}");
    // The engine was asked to save (also when that panics too), and no new window can come.
    assert_eq!(engine.with(|f| f.saved), u32::from(!save_panics), "{place}");
    assert!(!sock.exists());
    assert!(matches!(
        connect(&rig.paths, Policy::current()),
        Err(TransportError::NoPlayer)
    ));
}

#[test]
fn a_panic_in_observe_ends_the_host_in_order() {
    panics_in("observe", false);
}

#[test]
fn a_panic_in_a_command_ends_the_host_in_order() {
    panics_in("player", false);
}

#[test]
fn a_panic_in_tick_ends_the_host_in_order() {
    panics_in("tick", false);
}

#[test]
fn a_panic_that_panics_again_in_save_still_ends_the_host() {
    panics_in("observe", true);
}

#[test]
fn the_engine_is_asked_to_save_after_a_panic() {
    let rig = Rig::start(FakeEngine::new(2, Mode::Playing), |c| {
        c.poll_playing = Duration::from_millis(20)
    });
    let mut w = rig.window();
    // The engine that fails in observe still saves: `saved` is counted by `save`, which does not fail here.
    rig.engine.with(|f| f.panic_in = Some("tick"));
    assert!(told(&mut w).is_some());
    let mut rig = rig;
    let end = rig.host.take().unwrap().wait();
    assert_eq!(end.reason, EndReason::LoopFailed);
    assert!(!end.save_failed);
    assert_eq!(rig.engine.with(|f| f.saved), 1);
}

#[test]
fn shutdown_as_the_first_message_ends_the_player_and_it_saves_whatever_save_says() {
    let mut rig = Rig::start(FakeEngine::new(2, Mode::Paused), |_| {});
    let mut raw = rig.raw();
    write_frame(&mut raw, &Message::Shutdown { save: false }).unwrap();
    let end = rig.host.take().unwrap().wait();
    assert_eq!(end.reason, EndReason::Requested);
    assert_eq!(rig.engine.with(|f| f.saved), 1);
    assert!(matches!(
        connect(&rig.paths, Policy::current()),
        Err(TransportError::NoPlayer)
    ));
}

#[test]
fn places_nobody_can_mean_are_bad_requests_and_the_new_commands_reach_the_engine() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Playing), |_| {});
    let mut w = rig.window();
    let item = w.current();
    assert_eq!(
        w.call(Cmd::Seek {
            item,
            to_ms: (1 << 53) + 1
        }),
        bad()
    );
    assert_eq!(
        w.call(Cmd::SeekBy {
            item,
            by_ms: i64::MAX
        }),
        bad()
    );
    assert_eq!(
        w.call(Cmd::SeekBy {
            item,
            by_ms: i64::MIN
        }),
        bad()
    );
    assert!(ok(w.call(Cmd::Seek { item, to_ms: 500 })));
    assert!(ok(w.call(Cmd::Mute { on: true })));
    assert!(ok(w.call(Cmd::Sleep { minutes: 30 })));
    assert_eq!(
        w.call(Cmd::Sleep {
            minutes: MAX_SLEEP_MINUTES + 1
        }),
        bad()
    );
    assert!(ok(w.call(Cmd::Set {
        key: "playback.gapless".into(),
        value: "true".into()
    })));
    assert_eq!(
        w.call(Cmd::Set {
            key: "nope.nope".into(),
            value: "x".into()
        }),
        CmdResult::Err {
            code: Code::NotFound,
            args: Vec::new()
        }
    );
    assert_eq!(
        w.call(Cmd::Set {
            key: String::new(),
            value: "x".into()
        }),
        bad()
    );
    assert!(ok(w.call(Cmd::SetOutput { id: "hw:1".into() })));
    assert!(ok(w.call(Cmd::SaveQueue {
        name: "Evening".into()
    })));
    assert_eq!(
        w.call(Cmd::SaveQueue {
            name: String::new()
        }),
        bad()
    );
    rig.engine.with(|f| {
        assert!(f.muted);
        assert_eq!(f.sleeps, vec![30]);
        assert_eq!(
            f.sets,
            vec![("playback.gapless".to_string(), "true".to_string())]
        );
        assert_eq!(f.outputs, vec!["hw:1".to_string()]);
        assert_eq!(f.saved_as, vec!["Evening".to_string()]);
    });
}

#[test]
fn a_remove_of_thousands_of_ids_is_answered_at_once() {
    let rig = Rig::start(FakeEngine::new(5000, Mode::Paused), |_| {});
    let mut w = rig.window();
    let ids: Vec<u64> = w
        .mirror
        .model()
        .unwrap()
        .queue
        .iter()
        .skip(1)
        .map(|q| q.id.0)
        .collect();
    let started = Instant::now();
    assert!(ok(w.call(Cmd::Remove { ids })));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(rig.engine.with(|f| f.queue.len()), 1);
}

#[test]
fn a_window_that_asks_for_a_fresh_snapshot_after_a_burst_of_keys_keeps_its_connection() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |c| {
        c.commands_per_second = 20
    });
    let mut w = rig.window();
    // A storm of keys uses up the burst (some answers are RateLimited); the window then asks again, as after a gap.
    for _ in 0..60 {
        w.call(Cmd::Play);
    }
    write_frame(
        &mut w.stream,
        &Message::Subscribe {
            topics: vec![Topic::Playback],
        },
    )
    .unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    let mut seen = Vec::new();
    let mut fresh = false;
    while !fresh && Instant::now() < end {
        let m = recv(&mut w.stream, Duration::from_millis(200));
        fresh = matches!(m, Some(Message::SnapshotBegin { .. }));
        seen.push(format!("{m:?}").chars().take(60).collect::<String>());
    }
    assert!(
        fresh,
        "no fresh snapshot: the window was cut off or not answered: {seen:?}"
    );
    // Asking over and over does not cut it off either (the writer queue is bounded); the host still answers.
    for _ in 0..40 {
        write_frame(
            &mut w.stream,
            &Message::Subscribe {
                topics: vec![Topic::Playback],
            },
        )
        .unwrap();
    }
    let mut w2 = rig.window();
    assert!(ok(w2.call(Cmd::Pause)));
}
