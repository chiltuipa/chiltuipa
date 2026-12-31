//! The host over real sockets in a temporary folder, with a fake engine.

#![cfg(unix)]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use chilpa_chiltuipa_remote::state::Mode;
use chilpa_chiltuipa_remote::local::{connect, connect_retry, Policy, TransportError};
use chilpa_chiltuipa_remote::*;
use chilpa_chiltuipa_tui_player::EndReason;
use common::*;

fn ok(r: CmdResult) -> bool {
    r == CmdResult::Ok
}

#[test]
fn two_windows_in_a_key_storm_end_equal_to_the_host() {
    let engine = FakeEngine::new(30, Mode::Playing);
    engine.with(|f| f.advance_every = Some(3));
    let rig = Rig::start(engine, |c| c.poll_playing = Duration::from_millis(20));
    let answered = AtomicUsize::new(0);
    let handle = rig.handle();
    let mut wins = vec![rig.window(), rig.window()];
    std::thread::scope(|s| {
        for (n, w) in wins.iter_mut().enumerate() {
            let answered = &answered;
            s.spawn(move || {
                for i in 0..150u64 {
                    let m = w.mirror.model().unwrap();
                    let some_id = m.queue.get(i as usize * 7 % m.queue.len().max(1)).map(|q| q.id.0);
                    let cmd = match (i + n as u64) % 6 {
                        0 => m.current.map(|c| Cmd::Next { from: c.0 }),
                        1 => Some(Cmd::Toggle),
                        2 => Some(Cmd::SetVolume { volume: (i as u16 * 13) % 1001 }),
                        3 => Some(Cmd::Enqueue { tracks: vec![(500 + i).to_string()], at: At::Later }),
                        4 => some_id.map(|id| Cmd::Move { id, after: None }),
                        _ => some_id.filter(|_| i % 4 == 0).map(|id| Cmd::Remove { ids: vec![id] }),
                    };
                    if let Some(cmd) = cmd {
                        w.call(cmd);
                        answered.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    assert!(answered.load(Ordering::Relaxed) > 200);
    // Nothing moves any more: stopped, and the answer comes after the change.
    wins[0].call(Cmd::Stop);
    for w in &mut wins {
        w.settle(&handle);
        // `apply` unwrapped every update: no gap and no repeat on the way.
        assert_eq!(w.mirror.model(), Some(&handle.model()));
    }
    let host = handle.model();
    let engine_tracks: Vec<u64> = rig.engine.with(|f| f.queue.iter().map(|q| q.0).collect());
    assert_eq!(host.queue.iter().map(|q| q.track).collect::<Vec<_>>(), engine_tracks);
}

#[test]
fn next_twice_with_one_id_advances_once() {
    let rig = Rig::start(FakeEngine::new(5, Mode::Playing), |_| {});
    let mut a = rig.window();
    let mut b = rig.window();
    let id = a.current();
    assert_eq!(b.current(), id);
    assert!(ok(a.call(Cmd::Next { from: id })));
    assert_eq!(b.call(Cmd::Next { from: id }), CmdResult::Stale);
    assert_eq!(rig.engine.with(|f| f.nexts), 1);
    // After the answer the window's copy already has the change.
    assert_ne!(b.current(), id);
}

#[test]
fn next_and_previous_reach_a_station_that_failed_on_an_empty_queue() {
    let with_station = |tracks| {
        let engine = FakeEngine::new(tracks, Mode::Stopped);
        engine.with(|f| f.station = "https://radio.example/live".into());
        Rig::start(engine, |_| {})
    };
    let rig = with_station(0);
    let mut w = rig.window();
    assert!(ok(w.call(Cmd::Next { from: 0 })));
    assert_eq!(rig.engine.with(|f| f.nexts), 1);
    assert!(ok(w.call(Cmd::Previous { from: 0 })));

    // Without a station, or with an entry to step from, 0 names nothing.
    for rig in [Rig::start(FakeEngine::new(0, Mode::Stopped), |_| {}), with_station(3)] {
        let mut w = rig.window();
        assert_eq!(w.call(Cmd::Next { from: 0 }), CmdResult::Stale);
        assert_eq!(w.call(Cmd::Previous { from: 0 }), CmdResult::Stale);
        assert_eq!(rig.engine.with(|f| f.nexts), 0);
    }
}

#[test]
fn stale_unsupported_and_bad_requests_change_nothing() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let mut w = rig.window();
    let id = w.current();
    assert_eq!(w.call(Cmd::Remove { ids: vec![9999] }), CmdResult::Stale);
    assert_eq!(w.call(Cmd::PlayFrom { id: 9999 }), CmdResult::Stale);
    assert_eq!(w.call(Cmd::Move { id, after: Some(id) }), CmdResult::Err { code: Code::BadRequest, args: vec![] });
    assert_eq!(w.call(Cmd::Enqueue { tracks: vec!["x1".into()], at: At::Later }), CmdResult::Err { code: Code::BadRequest, args: vec![] });
    for cmd in [
        Cmd::Query { what: What::Albums, order: Order::Name, offset: 0, limit: 10 },
        Cmd::Cover { of: CoverOf::Item { id } },
        Cmd::AddLocal { path: "x".into() },
        Cmd::Unknown,
    ] {
        assert_eq!(w.call(cmd), CmdResult::Err { code: Code::Unsupported, args: vec![] });
    }
    assert_eq!(rig.engine.with(|f| f.queue.len()), 3);
}

#[test]
fn a_window_killed_in_the_middle_of_a_snapshot_costs_nobody_anything() {
    let rig = Rig::start(FakeEngine::new(5000, Mode::Paused), |_| {});
    let mut raw = rig.raw();
    write_frame(&mut raw, &hello(CURRENT)).unwrap();
    assert!(matches!(recv(&mut raw, Duration::from_secs(5)), Some(Message::Welcome { .. })));
    write_frame(&mut raw, &Message::Subscribe { topics: vec![Topic::Queue] }).unwrap();
    assert!(matches!(recv(&mut raw, Duration::from_secs(5)), Some(Message::SnapshotBegin { .. })));
    assert!(matches!(recv(&mut raw, Duration::from_secs(5)), Some(Message::QueueChunk { .. })));
    drop(raw);
    let mut other = rig.window();
    assert_eq!(other.mirror.model().unwrap().queue.len(), 5000);
    assert!(ok(other.call(Cmd::Play)));
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS refuses a read time on a socket whose other end has closed (a test's way, not the program's); the player is Linux only")]
fn a_newer_major_is_refused_and_a_newer_minor_works() {
    let rig = Rig::start(FakeEngine::new(1, Mode::Paused), |_| {});
    let mut s = rig.raw();
    write_frame(&mut s, &hello(Version { major: CURRENT.major + 1, minor: 0 })).unwrap();
    match recv(&mut s, Duration::from_secs(5)) {
        Some(Message::Refused { reason: RefuseReason::Protocol, player_protocol, .. }) => assert_eq!(player_protocol, CURRENT),
        other => panic!("{other:?}"),
    }
    assert_eq!(recv(&mut s, Duration::from_secs(5)), None, "the connection is closed");
    let mut s = rig.raw();
    write_frame(&mut s, &hello(Version { major: CURRENT.major, minor: CURRENT.minor + 7 })).unwrap();
    match recv(&mut s, Duration::from_secs(5)) {
        Some(Message::Welcome { protocol, player_run, .. }) => {
            assert_eq!(protocol, CURRENT);
            assert_eq!(player_run, 5);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS socket buffers: 5 seconds against 1 (the player is Linux only)")]
fn a_window_that_does_not_read_does_not_delay_another() {
    // The commands below come faster than a window may send them.
    let rig = Rig::start(FakeEngine::new(4000, Mode::Paused), |c| c.commands_per_second = 1000);
    // Joined, snapshot asked for, never read: its writer is stuck on a full socket.
    let mut idle = rig.raw();
    write_frame(&mut idle, &hello(CURRENT)).unwrap();
    write_frame(&mut idle, &Message::Subscribe { topics: vec![Topic::Queue] }).unwrap();
    let mut busy = rig.window();
    let t = Instant::now();
    for i in 0..300u16 {
        assert!(ok(busy.call(Cmd::SetVolume { volume: (i % 100) * 10 })));
    }
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    drop(idle);
}

#[test]
fn rubbish_closes_that_window_only() {
    use std::io::Write;
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let mut good = rig.window();
    // Not a frame at all.
    let mut bad = rig.raw();
    bad.write_all(&[0xff; 32]).unwrap();
    assert_eq!(recv(&mut bad, Duration::from_secs(5)), None);
    // A frame, but not a Hello first.
    let mut bad = rig.raw();
    write_frame(&mut bad, &Message::Subscribe { topics: vec![] }).unwrap();
    assert_eq!(recv(&mut bad, Duration::from_secs(5)), None);
    // Welcomed, then a message that only a player sends.
    let mut bad = rig.window();
    write_frame(&mut bad.stream, &Message::SnapshotEnd).unwrap();
    assert_eq!(recv(&mut bad.stream, Duration::from_secs(5)), None);
    assert!(ok(good.call(Cmd::Play)));
}

#[test]
fn a_window_over_200_commands_a_second_is_rate_limited() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let t = Instant::now();
    let mut s = rig.raw();
    write_frame(&mut s, &hello(CURRENT)).unwrap();
    assert!(matches!(recv(&mut s, Duration::from_secs(5)), Some(Message::Welcome { .. })));
    let (mut done, mut limited) = (0, 0);
    // In pieces, with the answers read in between: a window that leaves more than a full queue of
    // answers unread is closed (chilpa-chiltuipa-remote, writer).
    for piece in 0..4 {
        for req in 0..100 {
            write_frame(&mut s, &Message::Command { req: piece * 100 + req, cmd: Cmd::Play }).unwrap();
        }
        for _ in 0..100 {
            match recv(&mut s, Duration::from_secs(5)).expect("an answer") {
                Message::Done { result: CmdResult::Ok, .. } => done += 1,
                Message::Done { result: CmdResult::Err { code: Code::RateLimited, .. }, .. } => limited += 1,
                other => panic!("{other:?}"),
            }
        }
    }
    // The burst, plus what the rate gave back while this ran (a busy machine takes longer).
    let most = 200 + t.elapsed().as_millis() as usize / 5 + 1;
    assert!((200..=most).contains(&done), "{done} done, {limited} limited, at most {most}");
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS refuses a read time on a socket whose other end has closed (a test's way, not the program's); the player is Linux only")]
fn the_seventeenth_window_is_refused_until_one_leaves() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let mut wins: Vec<Win> = (0..16).map(|_| rig.window()).collect();
    let mut s = rig.raw();
    assert!(matches!(recv(&mut s, Duration::from_secs(5)), Some(Message::Refused { reason: RefuseReason::Busy, .. })));
    assert_eq!(recv(&mut s, Duration::from_secs(5)), None);
    wins.pop();
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let mut s = rig.raw();
        write_frame(&mut s, &hello(CURRENT)).unwrap();
        match recv(&mut s, Duration::from_secs(5)) {
            Some(Message::Welcome { .. }) => break,
            _ => assert!(Instant::now() < end, "a place never came free"),
        }
    }
}

#[test]
fn a_quiet_player_ends_itself_and_a_used_one_does_not() {
    // Paused with nobody there: it ends.
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |c| c.quiet = Duration::from_millis(300));
    let t = Instant::now();
    let end = rig.host.unwrap().wait();
    assert_eq!(end.reason, EndReason::Quiet);
    assert!(t.elapsed() < Duration::from_secs(5));

    // A window keeps it; when the window leaves, it ends.
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |c| c.quiet = Duration::from_millis(300));
    let w = rig.window();
    std::thread::sleep(Duration::from_millis(900));
    assert!(!rig.host.as_ref().unwrap().has_ended());
    drop(w);
    assert_eq!(rig.host.unwrap().wait().reason, EndReason::Quiet);

    // Playing keeps it too, with nobody there.
    let rig = Rig::start(FakeEngine::new(3, Mode::Playing), |c| c.quiet = Duration::from_millis(200));
    std::thread::sleep(Duration::from_millis(800));
    assert!(!rig.host.as_ref().unwrap().has_ended());
    rig.handle().shutdown(true);
    assert_eq!(rig.host.unwrap().wait().reason, EndReason::Requested);
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS refuses a read time on a socket whose other end has closed (a test's way, not the program's); the player is Linux only")]
fn shutdown_saves_tells_the_windows_and_removes_the_socket() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Playing), |_| {});
    let mut a = rig.window();
    let mut b = rig.window();
    write_frame(&mut a.stream, &Message::Shutdown { save: true }).unwrap();
    let told = |w: &mut Win| loop {
        match recv(&mut w.stream, Duration::from_secs(5)) {
            Some(Message::Shutdown { save }) => break save,
            Some(m) => w.apply(&m),
            None => panic!("the window was not told"),
        }
    };
    assert!(told(&mut a));
    assert!(told(&mut b));
    let end = rig.host.unwrap().wait();
    assert_eq!(end, chilpa_chiltuipa_tui_player::HostEnd { reason: EndReason::Requested, save_failed: false });
}

#[test]
fn the_socket_is_gone_after_the_end() {
    let rig = Rig::start(FakeEngine::new(1, Mode::Paused), |_| {});
    let sock = rig.paths.socket().to_path_buf();
    assert!(sock.exists());
    rig.handle().shutdown(false);
    let mut rig = rig;
    assert_eq!(rig.host.take().unwrap().wait().reason, EndReason::Requested);
    assert!(!sock.exists());
    assert_eq!(rig.engine.with(|f| f.saved), 0);
    assert!(matches!(connect(&rig.paths, Policy::current()), Err(TransportError::NoPlayer)));
}

#[test]
fn shutdown_with_save_saves_once() {
    let mut rig = Rig::start(FakeEngine::new(1, Mode::Paused), |_| {});
    rig.handle().shutdown(true);
    rig.host.take().unwrap().wait();
    assert_eq!(rig.engine.with(|f| f.saved), 1);
}

#[test]
fn a_command_sent_just_before_a_stop_from_outside_is_still_done() {
    // The stop does not come over the window's socket, so it can overtake a command that is written but not yet read.
    let mut lost = Vec::new();
    for round in 0..20u16 {
        let mut rig = Rig::start(FakeEngine::new(1, Mode::Paused), |_| {});
        let mut w = rig.window();
        let handle = rig.handle();
        let volume = 1 + round;
        write_frame(&mut w.stream, &Message::Command { req: 99, cmd: Cmd::SetVolume { volume: volume * 10 } }).unwrap();
        handle.shutdown(true);
        assert_eq!(rig.host.take().unwrap().wait().reason, EndReason::Requested);
        // Done, and saved after it was done.
        if rig.engine.with(|f| f.vol_saved.map(u16::from)) != Some(volume) {
            lost.push(round);
        }
    }
    assert!(lost.is_empty(), "{} of 20 volumes were lost: rounds {lost:?}", lost.len());
}

#[test]
fn an_engine_that_fails_in_a_command_sent_just_before_a_stop_is_not_a_clean_end() {
    let mut rig = Rig::start(FakeEngine::new(1, Mode::Paused), |_| {});
    let mut w = rig.window();
    rig.engine.with(|f| f.panic_in = Some("player"));
    let handle = rig.handle();
    write_frame(&mut w.stream, &Message::Command { req: 99, cmd: Cmd::SetVolume { volume: 70 } }).unwrap();
    handle.shutdown(true);
    let end = rig.host.take().unwrap().wait();
    assert_eq!(end.reason, EndReason::LoopFailed);
    assert!(!end.save_failed);
    assert!(rig.engine.with(|f| f.saved) >= 1, "the queue was not saved");
}

#[test]
fn the_engine_is_asked_slowly_when_nothing_happens() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let _w = rig.window();
    std::thread::sleep(Duration::from_millis(2300));
    let idle = rig.engine.with(|f| f.observes);
    assert!((1..=5).contains(&idle), "{idle} asks in 2.3 s");
    let mut w = rig.window();
    assert!(ok(w.call(Cmd::Play)));
    let before = rig.engine.with(|f| f.observes);
    std::thread::sleep(Duration::from_millis(1100));
    let playing = rig.engine.with(|f| f.observes) - before;
    assert!((2..=6).contains(&playing), "{playing} asks in 1.1 s while playing");
}

#[test]
fn shutdown_saves_and_ends_although_the_socket_file_is_gone() {
    // A logout clears the runtime directory; so does `rm`.
    let mut rig = Rig::start(FakeEngine::new(2, Mode::Playing), |_| {});
    std::fs::remove_file(rig.paths.socket()).unwrap();
    let t = Instant::now();
    rig.handle().shutdown(true);
    let (tx, rx) = std::sync::mpsc::channel();
    let host = rig.host.take().unwrap();
    std::thread::spawn(move || {
        let _ = tx.send(host.wait());
    });
    let end = rx.recv_timeout(Duration::from_secs(5)).expect("the host did not end");
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    assert_eq!(end.reason, EndReason::Requested);
    assert_eq!(rig.engine.with(|f| f.saved), 1);
}

#[test]
fn accept_errors_never_stop_the_music_or_the_host() {
    use chilpa_chiltuipa_remote::local::TransportError::{Io, NoPlayer};
    use std::io::ErrorKind::{OutOfMemory, Other, PermissionDenied};
    let (ours, theirs) = chilpa_chiltuipa_remote::local::pair().unwrap();
    // Descriptors used up, no memory, something odd; then a window gets in.
    let source = ScriptSource::new(vec![Err(Io(Other)), Err(Io(OutOfMemory)), Err(NoPlayer), Err(Io(PermissionDenied)), Ok(ours)]);
    let asked = std::sync::Arc::clone(&source.asked);
    let engine = FakeEngine::new(3, Mode::Playing);
    let host = chilpa_chiltuipa_tui_player::Host::start_with(source, { let e = engine.clone(); move || e }, chilpa_chiltuipa_tui_player::Config::new("test", 5)).unwrap();
    let mut w = Win::join(theirs);
    assert!(asked.load(Ordering::Relaxed) >= 5);
    // The pauses grew: four errors take at least 100 + 200 + 400 + 800 ms, and not a busy loop.
    assert!(!host.has_ended());
    assert_eq!(engine.with(|f| f.mode), Mode::Playing);
    assert!(ok(w.call(Cmd::Pause)));
    host.handle().shutdown(true);
    assert_eq!(host.wait().reason, EndReason::Requested);
    assert_eq!(engine.with(|f| f.saved), 1);
}

#[test]
fn after_a_play_the_engine_is_watched_closely_although_it_still_says_stopped() {
    let engine = FakeEngine::new(3, Mode::Paused);
    engine.with(|f| f.play_lag = 4);
    let rig = Rig::start(engine, |c| c.poll_playing = Duration::from_millis(30));
    let mut w = rig.window();
    assert!(ok(w.call(Cmd::Play)));
    // The engine says stopped for four looks. Asked once a second (the idle rate) that is four
    // seconds; watched at the playing rate the now line is there in a fraction of that.
    let t = Instant::now();
    while w.mirror.model().unwrap().transport.mode != Mode::Playing {
        assert!(t.elapsed() < Duration::from_millis(2800), "the now line came late");
        if let Some(m) = recv(&mut w.stream, Duration::from_millis(50)) {
            w.apply(&m);
        }
    }
}

#[test]
fn shuffle_and_repeat_reach_every_window_and_a_late_one() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |c| c.poll_idle = Duration::from_millis(50));
    let mut a = rig.window();
    let mut b = rig.window();
    assert!(ok(a.call(Cmd::Shuffle { on: true })));
    assert!(ok(a.call(Cmd::Repeat { mode: RepeatMode::All })));
    let handle = rig.handle();
    for w in [&mut a, &mut b] {
        w.settle(&handle);
        let m = w.mirror.model().unwrap();
        assert_eq!((m.shuffle, m.repeat), (true, chilpa_chiltuipa_remote::state::Repeat::All));
    }
    let late = rig.window();
    assert_eq!(late.mirror.model().map(|m| (m.shuffle, m.repeat)), Some((true, chilpa_chiltuipa_remote::state::Repeat::All)));
}

fn bad() -> CmdResult {
    CmdResult::Err { code: Code::BadRequest, args: vec![] }
}

#[test]
fn play_tracks_replaces_the_queue_and_starts_where_it_was_told_in_one_step() {
    let rig = Rig::start(FakeEngine::new(2, Mode::Paused), |_| {});
    let mut w = rig.window();
    let tracks: Vec<String> = ["7", "8", "9"].map(String::from).to_vec();
    assert!(ok(w.call(Cmd::PlayTracks { tracks: tracks.clone(), start: 2 })));
    assert_eq!(rig.engine.with(|f| (f.queue.iter().map(|q| q.0).collect::<Vec<_>>(), f.cur, f.mode)), (vec![7, 8, 9], Some(2), Mode::Playing));
    // The answer comes after the changes: the window's copy is already the new queue.
    let m = w.mirror.model().unwrap();
    assert_eq!(m.queue.iter().map(|q| q.track).collect::<Vec<_>>(), vec![7, 8, 9]);
    assert_eq!(m.current, Some(m.queue[2].id));
    // Nothing to play, a start past the end, and too many are bad requests that change nothing.
    assert_eq!(w.call(Cmd::PlayTracks { tracks: vec![], start: 0 }), bad());
    assert_eq!(w.call(Cmd::PlayTracks { tracks: tracks.clone(), start: 3 }), bad());
    assert_eq!(w.call(Cmd::PlayTracks { tracks: tracks.clone(), start: u64::MAX }), bad());
    assert_eq!(w.call(Cmd::PlayTracks { tracks: vec!["x".into()], start: 0 }), bad());
    assert_eq!(rig.engine.with(|f| f.queue.len()), 3);
}

#[test]
fn a_path_reference_becomes_an_entry_with_text_and_a_library_entry_has_none() {
    let rig = Rig::start(FakeEngine::new(1, Mode::Paused), |_| {});
    let mut w = rig.window();
    assert!(ok(w.call(Cmd::Enqueue { tracks: vec!["path:/m/a.flac".into(), "path:/m/b.flac".into(), "path:/m/a.flac".into()], at: At::Later })));
    let m = w.mirror.model().unwrap();
    let from = 1u64 << 63;
    assert_eq!(m.queue.iter().map(|q| q.track).collect::<Vec<_>>(), vec![1 + 99, from, from + 1, from]);
    assert_eq!(m.queue[0].text, None);
    assert_eq!(m.queue[1].text.as_ref().map(|t| t.title.as_str()), Some("file /m/a.flac"));
    assert_eq!(m.queue[2].text.as_ref().map(|t| t.title.as_str()), Some("file /m/b.flac"));
    // The same path twice is the same number and both entries carry the text.
    assert_eq!(m.queue[3].text, m.queue[1].text);
    // A fresh window gets the text in its snapshot.
    let late = rig.window();
    assert_eq!(late.mirror.model().unwrap().queue[2].text, m.queue[2].text);
    // PlayTracks takes the same references.
    assert!(ok(w.call(Cmd::PlayTracks { tracks: vec!["path:/m/b.flac".into(), "5".into()], start: 0 })));
    assert_eq!(w.mirror.model().unwrap().queue[0].text.as_ref().map(|t| t.title.as_str()), Some("file /m/b.flac"));
}

#[test]
fn a_path_reference_that_cannot_be_used_is_refused_and_changes_nothing() {
    let rig = Rig::start(FakeEngine::new(2, Mode::Paused), |_| {});
    let mut w = rig.window();
    let enqueue = |t: String| Cmd::Enqueue { tracks: vec![t], at: At::Later };
    assert_eq!(w.call(enqueue("path:".into())), bad());
    assert_eq!(w.call(enqueue("path:/a\0b".into())), bad());
    assert_eq!(w.call(Cmd::PlayTracks { tracks: vec!["1".into(), "path:".into()], start: 0 }), bad());
    assert_eq!(w.call(enqueue("path:/nope/x".into())), CmdResult::Err { code: Code::NotFound, args: vec![] });
    // The longest the frame allows (4096 bytes with the prefix) is taken; a longer one never gets here.
    assert!(ok(w.call(enqueue(format!("path:/{}", "a".repeat(4090))))));
    assert_eq!(rig.engine.with(|f| (f.queue.len(), f.paths.len())), (3, 1));
}

#[test]
fn the_engine_is_made_on_the_loop_thread_and_need_not_be_send() {
    // An engine that holds an Rc: it cannot cross threads, so only the factory does.
    struct NotSend(#[allow(dead_code)] std::rc::Rc<()>, FakeEngine);
    impl chilpa_chiltuipa_tui_player::Engine for NotSend {
        fn observe(&mut self) -> chilpa_chiltuipa_remote::observe::Observed { self.1.observe() }
        fn player(&mut self, c: chilpa_chiltuipa_tui_player::PlayerCmd) -> std::result::Result<(), chilpa_chiltuipa_tui_player::EngineError> { self.1.player(c) }
        fn queue(&mut self, c: chilpa_chiltuipa_tui_player::QueueCmd) -> std::result::Result<(), chilpa_chiltuipa_tui_player::EngineError> { self.1.queue(c) }
        fn save(&mut self) -> std::result::Result<(), chilpa_chiltuipa_tui_player::EngineError> { self.1.save() }
        fn library_rev(&mut self) -> u64 { self.1.library_rev() }
        fn found(&mut self, a: &str, r: Vec<chilpa_chiltuipa_remote::FoundCard>) -> std::result::Result<(), chilpa_chiltuipa_tui_player::EngineError> { self.1.found(a, r) }
        fn intern(&mut self, p: &str) -> Option<u64> { self.1.intern(p) }
        fn text(&mut self, t: u64) -> Option<chilpa_chiltuipa_remote::observe::ObservedText> { self.1.text(t) }
        fn tick(&mut self) { self.1.tick() }
        fn busy(&mut self) -> bool { self.1.busy() }
    }
    let fake = FakeEngine::new(3, Mode::Paused);
    let inner = fake.clone();
    let (host, paths, _runtime) = Rig::start_factory(move || NotSend(std::rc::Rc::new(()), inner));
    let mut w = Win::join(connect_retry(&paths, Policy::current(), Duration::from_secs(5), || {}).unwrap());
    assert_eq!(w.mirror.model().unwrap().queue.len(), 3);
    assert!(ok(w.call(Cmd::Play)));
    host.handle().shutdown(true);
    assert_eq!(host.wait().reason, EndReason::Requested);
    assert_eq!(fake.with(|f| f.saved), 1);
}

#[test]
fn a_factory_that_fails_or_panics_ends_the_host_with_a_reason_and_takes_the_socket_away() {
    use chilpa_chiltuipa_tui_player::EngineError;
    let (host, paths, _runtime) = Rig::start_factory(|| -> std::result::Result<FakeEngine, EngineError> { Err(EngineError::Failed) });
    let end = host.wait();
    assert_eq!((end.reason, end.save_failed), (EndReason::EngineFailed, false));
    assert!(connect(&paths, Policy::current()).is_err(), "the socket is gone");
    let (host, paths, _runtime) = Rig::start_factory(|| -> FakeEngine { panic!("no engine today") });
    assert_eq!(host.wait().reason, EndReason::EngineFailed);
    assert!(connect(&paths, Policy::current()).is_err(), "the socket is gone");
}

#[test]
fn the_engine_is_ticked_every_time_round_the_loop() {
    let rig = Rig::start(FakeEngine::new(1, Mode::Playing), |c| c.poll_playing = Duration::from_millis(20));
    let end = Instant::now() + Duration::from_secs(5);
    while rig.engine.with(|f| f.ticks) < 5 {
        assert!(Instant::now() < end, "the engine was not ticked");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_connection_that_never_finishes_its_hello_is_closed() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |c| c.hello_within = Duration::from_secs(2));
    let t = Instant::now();
    // One says nothing; the other sends a byte every second, so no single read ever times out.
    let mut silent = rig.raw();
    let mut slow = rig.raw();
    let mut trickle = slow.try_clone().unwrap();
    let sender = std::thread::spawn(move || {
        let mut frame = Vec::new();
        write_frame(&mut frame, &hello(CURRENT)).unwrap();
        for b in frame.iter().take(9) {
            if std::io::Write::write_all(&mut trickle, &[*b]).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    assert_eq!(recv(&mut silent, Duration::from_secs(20)), None);
    assert_eq!(recv(&mut slow, Duration::from_secs(20)), None);
    // The limit is one for everything together, not one per read: the trickle does not hold the place.
    let took = t.elapsed();
    assert!(took >= Duration::from_secs(2) && took < Duration::from_secs(15), "{took:?}");
    sender.join().unwrap();
}

#[test]
fn connections_that_say_nothing_cannot_hold_every_place_and_a_window_still_gets_in() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    // Four that say nothing hold the places for such; a fifth, at once, is told the player is busy.
    let silent: Vec<chilpa_chiltuipa_remote::local::Stream> = (0..4).map(|_| rig.raw()).collect();
    let mut fifth = rig.raw();
    assert!(matches!(recv(&mut fifth, Duration::from_secs(5)), Some(Message::Refused { reason: RefuseReason::Busy, .. })));
    // After a second the one that has been silent longest is sent away for a window that says Hello.
    std::thread::sleep(Duration::from_millis(1200));
    let mut w = rig.raw();
    write_frame(&mut w, &hello(CURRENT)).unwrap();
    assert!(matches!(recv(&mut w, Duration::from_secs(5)), Some(Message::Welcome { .. })), "a window gets in");
    drop(silent);
}

/// The envelope rule: what changes the meaning of a command is a NEW command, never a field added to an old one.
/// A newer window's command is one this player does not know: nothing happens, and the answer says why.
#[test]
fn a_command_from_the_future_does_nothing_and_is_answered_unsupported() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let mut w = rig.window();
    let id = w.current();
    let before = rig.engine.with(|f| (f.queue.clone(), f.cur, f.nexts, f.saved));
    // A removal that "only takes this copy": under the rule that is its own command, not a field of `remove`.
    let json = format!(r#"{{"type":"command","req":41,"cmd":{{"cmd":"remove_this_copy_only","ids":[{id}]}}}}"#);
    let msg = decode_message(json.as_bytes()).unwrap();
    assert!(matches!(msg, Message::Command { cmd: Cmd::Unknown, .. }), "{msg:?}");
    write_frame(&mut w.stream, &msg).unwrap();
    let answer = loop {
        match recv(&mut w.stream, Duration::from_secs(5)) {
            Some(Message::Done { req: 41, result }) => break result,
            Some(_) => {}
            None => panic!("no answer"),
        }
    };
    assert_eq!(answer, CmdResult::Err { code: Code::Unsupported, args: vec![] });
    assert_eq!(rig.engine.with(|f| (f.queue.clone(), f.cur, f.nexts, f.saved)), before, "nothing happened");
}

/// Sends one ping and waits up to `within` for its pong, reading past everything else.
fn pong(w: &mut Win, n: u64, within: Duration) -> bool {
    write_frame(&mut w.stream, &Message::Ping { n }).unwrap();
    let end = Instant::now() + within;
    while Instant::now() < end {
        match recv(&mut w.stream, Duration::from_millis(50)) {
            Some(Message::Pong { n: got }) if got == n => return true,
            Some(other) => w.apply(&other),
            None => {}
        }
    }
    false
}

#[test]
fn a_ping_is_answered_by_the_command_loop_with_the_same_number() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let mut w = rig.window();
    for n in [1, 2, u64::MAX] {
        assert!(pong(&mut w, n, Duration::from_secs(2)), "pong {n}");
    }
}

#[test]
fn an_engine_that_blocks_in_a_command_leaves_the_pong_away_while_the_socket_threads_live() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let mut other = rig.window();
    let mut asker = rig.window();
    rig.engine.with(|f| f.block_player = Some(Duration::from_secs(5)));
    // The command goes in and the loop is now inside the engine.
    write_frame(&mut asker.stream, &Message::Command { req: 1, cmd: Cmd::Play }).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    // The reader and writer threads work: a new window is accepted and read, its Hello is queued behind the stuck command.
    let mut late = rig.raw();
    write_frame(&mut late, &hello(CURRENT)).unwrap();
    assert!(recv(&mut late, Duration::from_millis(1500)).is_none(), "no Welcome from a stuck loop");
    // No pong while it is stuck, but the reader took the ping (it is not an error and the window is not cut off).
    assert!(!pong(&mut other, 5, Duration::from_millis(1500)), "no pong from a loop stuck in the engine");
    // Once the engine returns, the ping that waited is answered, in its order.
    rig.engine.with(|f| f.block_player = None);
    let end = Instant::now() + Duration::from_secs(6);
    let mut answered = false;
    while Instant::now() < end && !answered {
        answered = matches!(recv(&mut other.stream, Duration::from_millis(100)), Some(Message::Pong { n: 5 }));
    }
    assert!(answered, "a late pong comes when the loop is free again");
}

#[test]
fn a_slow_engine_that_answers_within_three_seconds_still_gives_its_pong() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let mut w = rig.window();
    rig.engine.with(|f| f.block_player = Some(Duration::from_millis(1500)));
    let mut asker = rig.window();
    write_frame(&mut asker.stream, &Message::Command { req: 1, cmd: Cmd::Play }).unwrap();
    assert!(pong(&mut w, 9, Duration::from_secs(4)), "the pong comes when the engine is back");
}

#[test]
fn pings_are_not_activity_and_do_not_change_the_quiet_period() {
    // No window: the quiet period ends the player as before.
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |c| c.quiet = Duration::from_millis(300));
    assert_eq!(rig.host.unwrap().wait().reason, EndReason::Quiet);
    // A connected window that does nothing but ping keeps it, as any connected window does today ...
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |c| c.quiet = Duration::from_millis(300));
    let mut w = rig.window();
    for n in 0..8 {
        assert!(pong(&mut w, n, Duration::from_secs(2)));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!rig.host.as_ref().unwrap().has_ended());
    // ... and when it leaves, the pings are no reason to go on: the period runs out as before.
    drop(w);
    assert_eq!(rig.host.unwrap().wait().reason, EndReason::Quiet);
}

#[test]
fn a_window_that_hangs_or_reads_nothing_does_not_stop_the_player_or_the_others() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |_| {});
    let mut deaf = rig.window();
    let mut other = rig.window();
    // The deaf one pings a lot and never reads.
    for n in 0..2000 {
        if write_frame(&mut deaf.stream, &Message::Ping { n }).is_err() {
            break;
        }
    }
    assert!(ok(other.call(Cmd::Play)), "the others are answered");
    assert!(pong(&mut other, 1, Duration::from_secs(3)));
    assert!(!rig.host.as_ref().unwrap().has_ended(), "the player plays on");
}

#[test]
fn a_player_whose_socket_path_is_gone_saves_and_ends_by_itself() {
    // A logout without lingering clears the runtime directory under a player that plays: nobody can reach it
    // any more, so it saves and ends (before, it went on for ever, out of reach).
    let rig = Rig::start(FakeEngine::new(3, Mode::Playing), |_| {});
    std::fs::remove_file(rig.paths.socket()).unwrap();
    let t = Instant::now();
    let engine = rig.engine.clone();
    let host = rig.host.unwrap();
    while !host.has_ended() && t.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let ended = host.has_ended();
    if !ended {
        host.handle().shutdown(true);
    }
    let end = host.wait();
    assert!(ended, "the player did not end within 15 s");
    assert_eq!(end.reason, EndReason::SocketGone);
    assert_eq!(engine.with(|f| f.saved), 1);
}

#[test]
fn a_greeted_connection_that_sends_half_a_frame_and_stops_is_let_go_and_an_idle_one_is_not() {
    let rig = Rig::start(FakeEngine::new(3, Mode::Paused), |c| c.hello_within = Duration::from_secs(2));
    let mut idle = rig.window();
    let mut half = rig.window();
    // Half a frame: the length and a part of the body, then nothing.
    let mut frame = Vec::new();
    write_frame(&mut frame, &Message::Command { req: 1, cmd: Cmd::Pause }).unwrap();
    std::io::Write::write_all(&mut half.stream, &frame[..frame.len() - 1]).unwrap();
    let t = Instant::now();
    // The half one is closed within the limit, the idle one is still there after it and answers.
    let mut closed = false;
    while t.elapsed() < Duration::from_secs(12) && !closed {
        half.stream.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let mut byte = [0u8; 1];
        closed = match std::io::Read::read(&mut half.stream, &mut byte) {
            Ok(0) => true,
            Ok(_) => false,
            Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
        };
    }
    assert!(closed && t.elapsed() >= Duration::from_millis(1500), "the half frame held its place");
    assert!(matches!(idle.call(Cmd::Pause), CmdResult::Ok), "an idle greeted window is not cut off");
}

#[test]
fn a_player_whose_login_is_over_saves_and_ends_and_one_without_the_flag_does_not() {
    // The watcher of logind sets the flag when the user has no session left; the host ends like at a stop.
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let f = flag.clone();
    let rig = Rig::start(FakeEngine::new(3, Mode::Playing), move |c| c.login_ended = Some(f));
    std::thread::sleep(Duration::from_millis(2500));
    assert!(!rig.host.as_ref().unwrap().has_ended(), "it ended before the login was over");
    flag.store(true, std::sync::atomic::Ordering::Relaxed);
    let t = Instant::now();
    let engine = rig.engine.clone();
    let host = rig.host.unwrap();
    while !host.has_ended() && t.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let ended = host.has_ended();
    if !ended {
        host.handle().shutdown(true);
    }
    let end = host.wait();
    assert!(ended, "the player did not end within 15 s");
    assert_eq!(end.reason, EndReason::LoginEnded);
    assert_eq!(engine.with(|f| f.saved), 1);
}

#[test]
fn found_takes_up_to_a_hundred_rows_and_refuses_the_rest_with_nothing_changed() {
    let rig = Rig::start(FakeEngine::new(2, Mode::Paused), |_| {});
    let mut w = rig.window();
    let row = |id: &str| FoundCard { source: "plugin".into(), id: id.into(), title: "t".into(), ..Default::default() };
    let rows = |n: usize| (0..n).map(|i| row(&i.to_string())).collect::<Vec<_>>();
    // A fake engine does no services: a good command reaches it and is answered "unsupported", not "bad".
    assert_ne!(w.call(Cmd::Found { act: "play".into(), rows: rows(100) }), bad());
    assert_eq!(w.call(Cmd::Found { act: "play".into(), rows: rows(101) }), bad());
    assert_eq!(w.call(Cmd::Found { act: "play".into(), rows: vec![] }), bad());
    for act in ["favorite", "blacklist:block", "pick", ""] {
        assert_eq!(w.call(Cmd::Found { act: act.into(), rows: rows(1) }), bad(), "{act}");
    }
    let mut odd = row("a");
    odd.entity = "radio".into();
    assert_eq!(w.call(Cmd::Found { act: "play".into(), rows: vec![odd] }), bad());
    let mut escape = row("a\u{1b}[31m");
    assert_eq!(w.call(Cmd::Found { act: "queue".into(), rows: vec![escape.clone()] }), bad());
    escape.id = "a".into();
    escape.source = String::new();
    assert_eq!(w.call(Cmd::Found { act: "queue".into(), rows: vec![escape] }), bad());
    assert_eq!(rig.engine.with(|f| f.queue.len()), 2);
}

#[test]
fn window_attaches_when_server_setup_has_max_escaped_choices() {
    use chilpa_chiltuipa_remote::state::{ServerSetup, MAX_SETUP_CHOICES, MAX_TEXT};

    let escaped = "\x00\"\\\n".repeat(MAX_TEXT / 4);
    let engine = FakeEngine::new(1, Mode::Stopped);
    engine.with(|f| {
        f.server_setup = ServerSetup {
            step: "libraries".into(),
            error: escaped.clone(),
            busy: false,
            product: escaped.clone(),
            code: escaped.clone(),
            link: escaped.clone(),
            api_key: true,
            choices: (0..MAX_SETUP_CHOICES).map(|i| (format!("lib-{i:04}"), escaped.clone(), escaped.clone())).collect(),
        };
    });
    let rig = Rig::start(engine, |_| {});
    let mut w = rig.window();
    let setup = &w.mirror.model().unwrap().server_setup;
    assert_eq!(setup.step, "libraries");
    assert!(!setup.choices.is_empty());
    assert!(setup.choices.iter().all(|(id, _, _)| id.starts_with("lib-")));
    assert!(ok(w.call(Cmd::Play)));
}

#[test]
fn window_disconnecting_during_server_setup_cancels_setup() {
    let rig = Rig::start(FakeEngine::new(1, Mode::Stopped), |_| {});
    let handle = rig.handle();
    let mut owner = rig.window();
    let mut bystander = rig.window();

    assert!(ok(owner.call(Cmd::ServerSetup { action: ServerSetupCmd::Begin { provider: "subsonic".into() } })));
    assert_eq!(handle.model().server_setup.step, "address");

    // Another window cannot hijack or cancel the owner's active setup.
    assert_eq!(
        bystander.call(Cmd::ServerSetup { action: ServerSetupCmd::Address { address: "https://other.example".into() } }),
        CmdResult::Err { code: Code::Busy, args: vec![] }
    );
    assert_eq!(
        bystander.call(Cmd::ServerSetup { action: ServerSetupCmd::Cancel }),
        CmdResult::Err { code: Code::Busy, args: vec![] }
    );
    assert_eq!(rig.engine.with(|f| f.setup_cancels), 0);
    assert_eq!(handle.model().server_setup.step, "address");

    // Another window going away must not cancel the owner's setup.
    drop(bystander);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.engine.with(|f| f.setup_cancels), 0);
    assert_eq!(handle.model().server_setup.step, "address");

    // When the owning window disconnects without Cancel, the player cancels the setup.
    drop(owner);
    let end = Instant::now() + Duration::from_secs(5);
    while rig.engine.with(|f| f.setup_cancels) == 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(rig.engine.with(|f| f.setup_cancels), 1);
    assert_eq!(handle.model().server_setup.step, "idle");
}

#[test]
fn after_server_setup_reaches_done_another_window_can_begin() {
    let rig = Rig::start(FakeEngine::new(1, Mode::Stopped), |_| {});
    let handle = rig.handle();
    let mut owner = rig.window();
    let mut other = rig.window();

    assert!(ok(owner.call(Cmd::ServerSetup { action: ServerSetupCmd::Begin { provider: "subsonic".into() } })));
    assert_eq!(handle.model().server_setup.step, "address");
    assert!(ok(owner.call(Cmd::ServerSetup { action: ServerSetupCmd::Finish { libraries: vec!["1".into()] } })));
    assert_eq!(handle.model().server_setup.step, "done");

    // Owner stays connected; another window can begin a new setup without Busy.
    assert!(ok(other.call(Cmd::ServerSetup { action: ServerSetupCmd::Begin { provider: "subsonic".into() } })));
    assert_eq!(handle.model().server_setup.step, "address");

    // Dropping the previous owner after done must not cancel the new setup.
    drop(owner);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.engine.with(|f| f.setup_cancels), 0);
    assert_eq!(handle.model().server_setup.step, "address");
}

#[test]
fn cast_watch_tracks_multiple_windows_and_stops_when_last_closes_or_drops() {
    let rig = Rig::start(FakeEngine::new(1, Mode::Paused), |_| {});
    let mut a = rig.window();
    let mut b = rig.window();
    assert!(ok(a.call(Cmd::CastWatch { open: true })));
    assert!(ok(b.call(Cmd::CastWatch { open: true })));
    assert_eq!(rig.engine.with(|f| f.cast_watches.clone()), vec![true]);

    assert!(ok(a.call(Cmd::CastWatch { open: false })));
    assert_eq!(rig.engine.with(|f| f.cast_watches.clone()), vec![true]);

    assert!(ok(b.call(Cmd::CastConnect { protocol: "dlna".into(), id: "uuid:1".into() })));
    assert_eq!(rig.engine.with(|f| f.cast_connects.clone()), vec![("dlna".into(), "uuid:1".into())]);

    drop(b);
    let until = Instant::now() + Duration::from_secs(3);
    while rig.engine.with(|f| f.cast_watches.len()) < 2 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(rig.engine.with(|f| f.cast_watches.clone()), vec![true, false]);
}

#[test]
fn end_if_idle_closes_only_when_paused_or_stopped_and_alone() {
    // Playing: stays alive and answers Busy.
    let rig = Rig::start(FakeEngine::new(2, Mode::Playing), |_| {});
    let mut w = rig.window();
    assert_eq!(w.call(Cmd::EndIfIdle), CmdResult::Err { code: Code::Busy, args: vec![] });
    assert!(!rig.host.as_ref().unwrap().has_ended());

    // Paused with another window open: stays alive and answers Busy.
    w.call(Cmd::Pause);
    let w2 = rig.window();
    assert_eq!(w.call(Cmd::EndIfIdle), CmdResult::Err { code: Code::Busy, args: vec![] });
    assert!(!rig.host.as_ref().unwrap().has_ended());

    // A CLI client alone does not count as another window; once w2 leaves, w's EndIfIdle ends the host.
    drop(w2);
    let mut cli = rig.raw();
    write_frame(&mut cli, &Message::Hello { protocol: CURRENT, build: "test".into(), client: ClientKind::Cli }).unwrap();
    assert!(matches!(recv(&mut cli, Duration::from_secs(5)), Some(Message::Welcome { .. })));
    assert_eq!(w.call(Cmd::EndIfIdle), CmdResult::Ok);
    let end = rig.host.unwrap().wait();
    assert_eq!(end.reason, EndReason::Requested);
}

#[test]
fn a_cli_client_does_not_hold_back_the_quiet_timer() {
    let rig = Rig::start(FakeEngine::new(2, Mode::Paused), |c| c.quiet = Duration::from_millis(250));
    let mut cli = rig.raw();
    write_frame(&mut cli, &Message::Hello { protocol: CURRENT, build: "test".into(), client: ClientKind::Cli }).unwrap();
    assert!(matches!(recv(&mut cli, Duration::from_secs(5)), Some(Message::Welcome { .. })));
    let end = rig.host.unwrap().wait();
    assert_eq!(end.reason, EndReason::Quiet);
}

#[test]
fn end_if_idle_and_quiet_wait_when_engine_is_busy_even_while_stopped() {
    let engine = FakeEngine::new(0, Mode::Stopped);
    engine.with(|f| f.busy = true);
    let rig = Rig::start(engine.clone(), |c| c.quiet = Duration::from_millis(250));
    let mut w = rig.window();
    // Stopped, alone, but the engine has a station on its way: EndIfIdle answers Busy and keeps the host alive.
    assert_eq!(w.call(Cmd::EndIfIdle), CmdResult::Err { code: Code::Busy, args: vec![] });
    assert!(!rig.host.as_ref().unwrap().has_ended());

    // Even with no window open, the quiet timer waits while the engine is busy.
    drop(w);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!rig.host.as_ref().unwrap().has_ended(), "quiet timer ended while engine was busy");

    // Once the engine is no longer busy, EndIfIdle ends the host (and quiet timer would too).
    engine.with(|f| f.busy = false);
    let mut w = rig.window();
    assert_eq!(w.call(Cmd::EndIfIdle), CmdResult::Ok);
    assert_eq!(rig.host.unwrap().wait().reason, EndReason::Requested);
}

#[test]
fn end_if_idle_is_rate_limited() {
    let rig = Rig::start(FakeEngine::new(2, Mode::Stopped), |_| {});
    let mut s = rig.raw();
    write_frame(&mut s, &hello(CURRENT)).unwrap();
    assert!(matches!(recv(&mut s, Duration::from_secs(5)), Some(Message::Welcome { .. })));
    // Burn the per-client burst (200 commands) with a harmless command, then send EndIfIdle.
    for req in 0..200 {
        write_frame(&mut s, &Message::Command { req, cmd: Cmd::Stop }).unwrap();
    }
    for _ in 0..200 {
        assert!(matches!(recv(&mut s, Duration::from_secs(5)), Some(Message::Done { .. })));
    }
    write_frame(&mut s, &Message::Command { req: 200, cmd: Cmd::EndIfIdle }).unwrap();
    match recv(&mut s, Duration::from_secs(5)).expect("an answer") {
        Message::Done { req: 200, result } => {
            assert_eq!(result, CmdResult::Err { code: Code::RateLimited, args: vec![] });
        }
        other => panic!("{other:?}"),
    }
    assert!(!rig.host.as_ref().unwrap().has_ended(), "rate-limited EndIfIdle must not end the host");
    rig.handle().shutdown(false);
    assert_eq!(rig.host.unwrap().wait().reason, EndReason::Requested);
}
