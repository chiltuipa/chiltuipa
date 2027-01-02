//! The window's client of the player: against the real host on a real facade (a temporary
//! profile, generated WAV files, the file output: no sound), and against a scripted player for
//! the faults a real one does not make (a cut line, a gap, answers, a player that never reads).
#![cfg(unix)]


mod common;

use chilpa_chiltuipa_remote::state::{Mode, Model, Repeat};
use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
use chilpa_chiltuipa_remote::*;
use chiltuipa::player::client::{code_text, plan_play, Refused, RemotePlayer, State, Why};
use chiltuipa::player::FacadeEngine;
use chilpa_chiltuipa_tui_player::{Config, Host};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Lock;
impl HoldsProfileLock for Lock {}

struct Runtime(PathBuf);

impl Runtime {
    fn new() -> Runtime {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("pc-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
        Runtime(p)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A real host on a facade of the test profile; the folders go when it is dropped.
struct Rig {
    host: Option<Host>,
    paths: SocketPaths,
    _runtime: Runtime,
}

impl Rig {
    fn start() -> Rig {
        let runtime = Runtime::new();
        let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        let host = Host::start(listener, || {
            let mut api = chiltuipa::services::new_facade();
            api.use_output("file:capture", false);
            FacadeEngine::new(api)
        }, Config::new("test", 9)).unwrap();
        Rig { host: Some(host), paths, _runtime: runtime }
    }

    fn client(&self) -> RemotePlayer {
        RemotePlayer::connect(&self.paths, "test", Duration::from_secs(10)).expect("connect")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(h) = self.host.take() {
            h.handle().shutdown(false);
            let _ = h.wait();
        }
    }
}

/// Waits (as a window's ticks would) until the model satisfies the condition.
fn until(p: &RemotePlayer, what: &str, done: impl Fn(&Model) -> bool) -> std::sync::Arc<Model> {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let m = p.model();
        if done(&m) {
            return m;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The library ids of the six generated tracks.
fn ids() -> Vec<String> {
    let mut api = chiltuipa::services::new_facade();
    let mut ids: Vec<u64> = api.albums(100, 0).iter().flat_map(|a| api.album_tracks(a.id)).map(|t| t.id as u64).collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 6);
    ids.iter().map(u64::to_string).collect()
}

fn play_all(p: &RemotePlayer, ids: &[String]) {
    let played = p.play(ids, 0).unwrap();
    assert_eq!(played, Default::default());
    until(p, "playing", |m| m.transport.mode == Mode::Playing && m.queue.len() == ids.len());
}

#[test]
fn every_command_is_seen_in_the_model() {
    let _turn = common::turn();
    let ids = ids();
    let rig = Rig::start();
    let p = rig.client();
    let rev0 = p.rev();
    play_all(&p, &ids);
    assert!(p.rev() > rev0, "the revision goes up with the model");
    let cur = |p: &RemotePlayer| p.model().current.unwrap();

    p.send(Cmd::Pause).unwrap();
    until(&p, "paused", |m| m.transport.mode == Mode::Paused);
    p.send(Cmd::Play).unwrap();
    until(&p, "playing again", |m| m.transport.mode == Mode::Playing);

    let c = cur(&p);
    p.send(Cmd::Seek { item: c.0, to_ms: 12_000 }).unwrap();
    until(&p, "sought", |m| m.transport.position_ms >= 11_000);
    p.send(Cmd::Next { from: c.0 }).unwrap();
    until(&p, "next", |m| m.current.is_some_and(|n| n != c));
    let second = cur(&p);
    p.send(Cmd::Previous { from: second.0 }).unwrap();
    until(&p, "previous", |m| m.current.is_some_and(|n| n != second));

    p.send(Cmd::SetVolume { volume: 400 }).unwrap();
    until(&p, "volume", |m| m.volume == 40);
    p.send(Cmd::Shuffle { on: true }).unwrap();
    until(&p, "shuffle", |m| m.shuffle);
    p.send(Cmd::Repeat { mode: RepeatMode::All }).unwrap();
    until(&p, "repeat", |m| m.repeat == Repeat::All);

    let q = p.model().queue.clone();
    p.send(Cmd::Enqueue { tracks: vec![ids[0].clone()], at: At::Next }).unwrap();
    let m = until(&p, "added next", |m| m.queue.len() == 7);
    p.send(Cmd::Enqueue { tracks: vec![ids[1].clone()], at: At::Later }).unwrap();
    let m2 = until(&p, "added later", |m| m.queue.len() == 8);
    assert_eq!(m2.queue.last().unwrap().track.to_string(), ids[1]);
    let gone = m.queue.iter().find(|i| !q.iter().any(|o| o.id == i.id)).unwrap().id;
    p.send(Cmd::Remove { ids: vec![gone.0] }).unwrap();
    until(&p, "removed", |m| m.queue.len() == 7 && m.queue.iter().all(|i| i.id != gone));
    let last = p.model().queue.last().unwrap().id;
    p.send(Cmd::Move { id: last.0, after: None }).unwrap();
    until(&p, "moved", |m| m.queue.first().is_some_and(|i| i.id == last));
    p.send(Cmd::Clear).unwrap();
    until(&p, "cleared", |m| m.queue.is_empty());
    // The queue can be empty before the answer to the command is here.
    until(&p, "every command answered", |_| p.waiting() == 0);
    assert!(p.answers().is_empty(), "nothing failed");
    assert_eq!(p.state(), State::Connected);
}

#[test]
fn the_position_moves_without_a_message() {
    let _turn = common::turn();
    let ids = ids();
    let rig = Rig::start();
    let p = rig.client();
    play_all(&p, &ids);
    let (seq, at) = (p.model().seq, p.position());
    std::thread::sleep(Duration::from_millis(500));
    let now = p.position();
    assert!(now >= at + 400, "moved {at} -> {now}");
    assert!(now <= p.model().transport.position_ms + 30_000, "held within the length");
    p.send(Cmd::Pause).unwrap();
    until(&p, "paused", |m| m.transport.mode == Mode::Paused);
    let held = p.position();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(p.position(), held, "paused is still");
    let _ = seq;
}

#[test]
fn two_clients_see_each_others_changes() {
    let _turn = common::turn();
    let ids = ids();
    let rig = Rig::start();
    let (a, b) = (rig.client(), rig.client());
    play_all(&a, &ids);
    until(&b, "b sees the queue", |m| m.queue.len() == 6);
    b.send(Cmd::SetVolume { volume: 250 }).unwrap();
    until(&a, "a sees b's volume", |m| m.volume == 25);
    a.send(Cmd::Shuffle { on: true }).unwrap();
    until(&b, "b sees a's shuffle", |m| m.shuffle);
}

#[test]
fn twelve_thousand_tracks_from_place_seven_thousand() {
    let _turn = common::turn();
    let ids = ids();
    let rig = Rig::start();
    let p = rig.client();
    let refs: Vec<String> = (0..12_000).map(|i| ids[i % ids.len()].clone()).collect();
    let played = p.play(&refs, 7_000).unwrap();
    // 7,000 to the end is 5,000 entries: all that one command takes, so 7,000 before it are left out.
    assert_eq!(played.dropped_before, 7_000);
    let m = until(&p, "queue", |m| m.queue.len() == 5_000 && m.transport.mode == Mode::Playing);
    assert_eq!(m.current, Some(m.queue[0].id));
    assert_eq!(m.queue[0].track.to_string(), refs[7_000]);
    // From 2,000: 5,000 in the first command, the rest enqueued, nothing but the first 2,000 left out.
    let played = p.play(&refs, 2_000).unwrap();
    assert_eq!(played.dropped_before, 2_000);
    let m = until(&p, "queue 10,000", |m| m.queue.len() == 10_000);
    assert_eq!(m.queue[9_999].track.to_string(), refs[11_999]);
    assert!(played.note().unwrap().contains("2000"));
}

#[test]
fn plan_keeps_every_frame_inside_the_limits_and_the_order() {
    let long = |i: usize| format!("path:/music/{i:05}{}", "x".repeat(4000));
    let refs: Vec<String> = (0..700).map(long).collect();
    let (cmds, played) = plan_play(&refs, 300);
    assert!(cmds.len() >= 2, "{} commands", cmds.len());
    let mut sent: Vec<String> = Vec::new();
    for (n, cmd) in cmds.iter().enumerate() {
        let msg = Message::Command { req: 1, cmd: cmd.clone() };
        let frame = encode_frame(&msg).expect("a frame inside the limits");
        assert!(frame.len() <= MAX_FRAME);
        match cmd {
            Cmd::PlayTracks { tracks, start } if n == 0 => {
                assert_eq!(tracks[*start as usize], refs[300], "starts where it was told");
                sent.extend(tracks.iter().cloned());
            }
            Cmd::Enqueue { tracks, at: At::Later } if n > 0 => sent.extend(tracks.iter().cloned()),
            other => panic!("unexpected {other:?} at {n}"),
        }
    }
    assert_eq!(sent.len() + played.dropped_before, 700, "nothing is lost without being counted");
    assert!(sent.windows(2).all(|w| w[0] < w[1]), "in order");
    // One that is too long for the protocol is left out and counted, and does not move the start.
    let mut refs = vec!["1".to_owned(), "x".repeat(5000), "2".to_owned(), "3".to_owned()];
    let (cmds, played) = plan_play(&refs, 2);
    assert_eq!(played.too_long, 1);
    assert!(matches!(&cmds[0], Cmd::PlayTracks { tracks, start: 1 } if tracks == &["1", "2", "3"]), "{cmds:?}");
    // Two or more left out before the start: it is still the one that was asked for.
    for (refs, start, want) in [
        (vec!["a", "", "", "b", "c"], 3, "b"),
        (vec!["a", "", "b", "", "c", "d"], 4, "c"),
        (vec!["a", "", "", "b"], 1, "b"),
        (vec!["a", "b", "", ""], 3, "b"),
    ] {
        let refs: Vec<String> = refs.into_iter().map(String::from).collect();
        let (cmds, _) = plan_play(&refs, start);
        assert!(matches!(&cmds[0], Cmd::PlayTracks { tracks, start } if tracks[*start as usize] == want), "{refs:?} from {start}: {cmds:?}");
    }
    refs.clear();
    assert!(plan_play(&refs, 0).0.is_empty());
}

// The scripted player.

struct Script {
    paths: SocketPaths,
    _runtime: Runtime,
    listener: Listener,
}

impl Script {
    fn new() -> Script {
        let runtime = Runtime::new();
        let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
        let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
        Script { paths, _runtime: runtime, listener }
    }

    /// Connects a client in a thread and greets it, ready to be driven.
    fn join(&self) -> (RemotePlayer, UnixStream) {
        let paths = self.paths.clone();
        let c = std::thread::spawn(move || RemotePlayer::connect(&paths, "test", Duration::from_secs(10)));
        let mut s = self.listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Hello { .. })));
        write_frame(&mut s, &Message::Welcome { protocol: CURRENT, build: "t".into(), player_run: 1, library: None }).unwrap();
        assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Subscribe { .. })));
        snapshot(&mut s, 0);
        (c.join().unwrap().expect("connected"), s)
    }
}

fn snapshot(s: &mut UnixStream, seq: u64) {
    let item = |id: u64| QueueItem { id, track: id.to_string(), title: String::new(), artist: String::new(), album: String::new(), duration_ms: None };
    let transport = Transport { playing: true, paused: false, position_ms: 1_000, rate_milli: 1000 };
    write_frame(s, &Message::SnapshotBegin { seq, now_playing: Some(item(1)), transport, volume: 500, outputs: vec![], library_rev: 1, queue_len: 2, current: Some(1), shuffle: false, stop_after: false, repeat: RepeatMode::Off, sound: Default::default(), server_setup: Default::default(), servers: Default::default() }).unwrap();
    write_frame(s, &Message::QueueChunk { items: vec![item(1), item(2)] }).unwrap();
    write_frame(s, &Message::SnapshotEnd).unwrap();
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_player_that_goes_is_lost_within_a_second_and_never_a_panic() {
    let _turn = common::turn();
    let ids = ids();
    // Shutdown said by a real host.
    let rig = Rig::start();
    let p = rig.client();
    play_all(&p, &ids);
    let t = Instant::now();
    rig.host.as_ref().unwrap().handle().shutdown(true);
    wait_for("lost", || matches!(p.state(), State::Lost(_)));
    assert_eq!(p.state(), State::Lost(Why::Shutdown { save: true }));
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    assert_eq!(p.send(Cmd::Pause), Err(Refused::Lost));
    assert_eq!(p.waiting(), 0);
    // A line cut without a word.
    let script = Script::new();
    let (p, s) = script.join();
    let t = Instant::now();
    drop(s);
    wait_for("closed", || matches!(p.state(), State::Lost(_)));
    assert_eq!(p.state(), State::Lost(Why::Closed));
    assert!(t.elapsed() < Duration::from_secs(1));
    // Something that is not a frame.
    let script = Script::new();
    let (p, mut s) = script.join();
    std::io::Write::write_all(&mut s, &[3, 0, 0, 0, b'n', b'o', b'!']).unwrap();
    wait_for("garbled", || matches!(p.state(), State::Lost(_)));
    assert_eq!(p.state(), State::Lost(Why::Garbled));
}

#[test]
fn a_gap_asks_for_a_new_snapshot_and_answers_are_told_or_kept_quiet() {
    let _turn = common::turn();
    let script = Script::new();
    let (p, mut s) = script.join();
    // Change 5 where 1 is due: a gap.
    write_frame(&mut s, &Message::Change { seq: 5, change: Change::Volume { volume: 100 } }).unwrap();
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Subscribe { .. })), "asks as the protocol says");
    snapshot(&mut s, 7);
    wait_for("the new snapshot", || p.model().seq == 7);
    write_frame(&mut s, &Message::Change { seq: 8, change: Change::Volume { volume: 300 } }).unwrap();
    wait_for("the change after it", || p.model().volume == 30);

    // Three commands: stale, an error with a control character in an argument, a code from the future.
    for cmd in [Cmd::Pause, Cmd::Play, Cmd::Stop] {
        p.send(cmd).unwrap();
    }
    assert_eq!(p.waiting(), 3);
    let mut reqs = Vec::new();
    for _ in 0..3 {
        match read_frame(&mut s).unwrap() {
            Some(Message::Command { req, .. }) => reqs.push(req),
            other => panic!("{other:?}"),
        }
    }
    write_frame(&mut s, &Message::Done { req: reqs[0], result: CmdResult::Stale }).unwrap();
    write_frame(&mut s, &Message::Done { req: reqs[1], result: CmdResult::Err { code: Code::Busy, args: vec!["a\u{1b}[31mb".into()] } }).unwrap();
    write_frame(&mut s, &Message::Done { req: reqs[2], result: CmdResult::Err { code: Code::Other, args: vec![] } }).unwrap();
    wait_for("answers", || p.waiting() == 0);
    let said = p.sentences();
    assert_eq!(said, vec![code_text(Code::Busy), code_text(Code::Other)], "stale is silent");
    assert!(!code_text(Code::Other).is_empty());
    assert!(p.answers().is_empty(), "read once");
    assert_eq!(p.state(), State::Connected);
}

#[test]
fn control_characters_in_an_answer_are_taken_out() {
    let _turn = common::turn();
    let script = Script::new();
    let (p, mut s) = script.join();
    p.send(Cmd::Pause).unwrap();
    let Some(Message::Command { req, .. }) = read_frame(&mut s).unwrap() else { panic!() };
    write_frame(&mut s, &Message::Done { req, result: CmdResult::Err { code: Code::NotFound, args: vec!["a\u{1b}[31mb\u{7}".into()] } }).unwrap();
    wait_for("answer", || p.waiting() == 0);
    let a = p.answers();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].args, vec!["a[31mb".to_owned()]);
}

#[test]
fn a_player_that_never_reads_makes_a_full_queue_not_a_stuck_window() {
    let _turn = common::turn();
    let script = Script::new();
    let (p, _s) = script.join();
    let big = "9".repeat(3000);
    let t = Instant::now();
    let mut refused = None;
    for _ in 0..20_000 {
        match p.send(Cmd::Enqueue { tracks: vec![big.clone(); 300], at: At::Later }) {
            Ok(()) => {}
            Err(e) => {
                refused = Some(e);
                break;
            }
        }
    }
    assert_eq!(refused, Some(Refused::Full), "the queue of frames is bounded");
    assert!(t.elapsed() < Duration::from_secs(5), "never waited for the socket: {:?}", t.elapsed());
    assert!(!Refused::Full.text().is_empty());
    // And one action of several commands goes whole or not at all.
    let waiting = p.waiting();
    assert!(p.play(&vec![big; 4000], 0).is_err());
    assert_eq!(p.waiting(), waiting, "nothing of the refused action was queued");
    let t = Instant::now();
    drop(p);
    assert!(t.elapsed() < Duration::from_millis(1500), "dropped within a second: {:?}", t.elapsed());
}

#[test]
fn an_unknown_socket_is_no_player() {
    let runtime = Runtime::new();
    let paths = SocketPaths::new(Some(&runtime.0), "test").unwrap();
    assert!(matches!(RemotePlayer::connect(&paths, "test", Duration::from_millis(100)), Err(Why::NoPlayer)));
}

fn refs(n: usize) -> Vec<String> {
    (0..n).map(|i| i.to_string()).collect()
}

#[test]
fn only_the_rows_that_are_sent_are_looked_up() {
    use chiltuipa::player::client::lookup_window;
    // One path: the row under the cursor only, however large the page.
    assert_eq!(lookup_window(300_000, 41, 1, None), 41..42);
    // A play: `start` and at most 5,000 after it.
    assert_eq!(lookup_window(300_000, 0, 300_000, Some(100)), 100..5_101);
    assert_eq!(lookup_window(300, 0, 300, Some(250)), 250..300);
    // Several paths: the first 5,000.
    assert_eq!(lookup_window(300_000, 7, 12, None), 0..5_000);
    // A cursor or a start past the end is no row.
    assert!(lookup_window(10, 99, 1, None).is_empty());
    assert!(lookup_window(10, 0, 5, Some(99)).is_empty());
}

#[test]
fn a_large_add_is_split_in_order_and_next_keeps_the_order() {
    use chiltuipa::player::client::plan_add;
    let all = refs(12_000);
    let tracks = |cmds: &[Cmd]| -> Vec<Vec<String>> {
        cmds.iter().map(|c| match c { Cmd::Enqueue { tracks, .. } => tracks.clone(), _ => panic!("not an enqueue") }).collect()
    };
    let (later, _) = plan_add(&all, At::Later).unwrap();
    let parts = tracks(&later);
    assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), vec![5_000, 5_000, 2_000]);
    assert_eq!(parts.concat(), all, "Later: first part first");
    // Each part of Next goes right after the entry that plays, so the last part is sent first.
    let (next, _) = plan_add(&all, At::Next).unwrap();
    let mut parts = tracks(&next);
    parts.reverse();
    assert_eq!(parts.concat(), all, "Next: last part first, so the queue reads in order");
    // More than 64 frames: refused, nothing sent.
    assert!(plan_add(&refs(5_000 * 64 + 1), At::Later).is_none());
    assert_eq!(plan_add(&refs(5_000 * 64), At::Later).unwrap().0.len(), 64);
    // Nothing to add: no command; a reference that cannot be carried is counted.
    assert!(plan_add(&[], At::Later).unwrap().0.is_empty());
    assert_eq!(plan_add(&["1".into(), String::new()], At::Later).unwrap().1, 1);
}

#[test]
fn the_window_keeps_the_players_build_also_when_it_is_refused() {
    let _turn = common::turn();
    let script = Script::new();
    let (p, _s) = script.join();
    // `join` greets with the build "t".
    assert_eq!(p.build(), "t");
    let paths = script.paths.clone();
    let c = std::thread::spawn(move || RemotePlayer::connect(&paths, "test", Duration::from_secs(10)));
    let mut s = script.listener.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Hello { .. })));
    write_frame(&mut s, &Message::Refused { reason: RefuseReason::Protocol, player_protocol: Version { major: 2, minor: 0 }, player_build: "9.9.9".into() }).unwrap();
    match c.join().unwrap() {
        Err(Why::Refused { reason, protocol, build }) => {
            assert_eq!((reason, protocol, build.as_str()), (RefuseReason::Protocol, Version { major: 2, minor: 0 }, "9.9.9"));
        }
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn stop_sends_shutdown_as_the_first_message_without_a_hello() {
    use chiltuipa::player::start::{stop, Stopped};
    let _turn = common::turn();
    let script = Script::new();
    let paths = script.paths.clone();
    let t = std::thread::spawn(move || stop(&paths, "test", Duration::from_secs(10)));
    let mut s = script.listener.accept().unwrap();
    let _ = s.set_read_timeout(Some(Duration::from_secs(10))); // macOS refuses it on a closed socket
    // Whatever `save` says, the player saves; the window says `true`.
    assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Shutdown { save: true })));
    // The player goes: the socket goes with its listener.
    drop(s);
    drop(script);
    assert_eq!(t.join().unwrap(), Stopped::Gone);
}

#[test]
fn the_window_is_set_up_after_the_welcome_and_before_its_threads_and_a_failure_closes_the_line() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static RAN: AtomicUsize = AtomicUsize::new(0);
    fn fine() -> std::result::Result<(), String> {
        RAN.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn broken() -> std::result::Result<(), String> {
        RAN.fetch_add(10, Ordering::SeqCst);
        Err("no folder".into())
    }
    let _turn = common::turn();
    for (hook, ok) in [(fine as fn() -> std::result::Result<(), String>, true), (broken, false)] {
        RAN.store(0, Ordering::SeqCst);
        let script = Script::new();
        let paths = script.paths.clone();
        let c = std::thread::spawn(move || RemotePlayer::connect_with(&paths, "test", Duration::from_secs(10), hook));
        let mut s = script.listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Hello { .. })));
        assert_eq!(RAN.load(Ordering::SeqCst), 0, "not before the player has said anything");
        write_frame(&mut s, &Message::Welcome { protocol: CURRENT, build: "t".into(), player_run: 1, library: None }).unwrap();
        assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Subscribe { .. })));
        snapshot(&mut s, 0);
        let got = c.join().unwrap();
        assert_eq!(RAN.load(Ordering::SeqCst), if ok { 1 } else { 10 }, "the setup ran once");
        if ok {
            assert!(got.is_ok());
        } else {
            assert_eq!(got.err(), Some(Why::Closed));
            assert!(matches!(read_frame(&mut s), Ok(None) | Err(_)), "the line is closed");
        }
    }
}
