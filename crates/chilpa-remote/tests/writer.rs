//! The per-client writer: chunked snapshots built on its own thread, a client that leaves in
//! the middle of one, and a client that does not read.
#![cfg(unix)]

mod common;

use std::collections::VecDeque;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chilpa_remote::writer::*;
use chilpa_remote::*;
use common::*;
use proptest::prelude::*;

fn begin(seq: u64, queue_len: u64) -> Message {
    Message::SnapshotBegin {
        seq,
        now_playing: None,
        transport: transport(),
        volume: 500,
        outputs: vec![],
        library_rev: 1,
        queue_len,
        current: None,
        shuffle: false,
        repeat: RepeatMode::Off,
        sound: Default::default(),
    }
}

/// A snapshot function over `n` queue entries at sequence `seq`, and the thread it ran on.
fn source(
    n: u64,
    seq: Arc<AtomicU64>,
    threads: Arc<Mutex<Vec<std::thread::ThreadId>>>,
) -> Arc<SnapshotFn> {
    Arc::new(move || {
        threads.lock().unwrap().push(std::thread::current().id());
        let items: Vec<QueueItem> = (0..n).map(item).collect();
        let first = begin(seq.load(Ordering::SeqCst), n);
        let chunks: Vec<Message> = queue_chunks(&items).collect();
        Box::new(
            std::iter::once(first)
                .chain(chunks)
                .chain(std::iter::once(Message::SnapshotEnd)),
        )
    })
}

fn read_all(s: &mut UnixStream, timeout: Duration) -> Vec<Message> {
    s.set_read_timeout(Some(timeout)).unwrap();
    let mut out = Vec::new();
    while let Ok(Some(m)) = read_frame(s) {
        out.push(m);
    }
    out
}

fn change(seq: u64) -> Message {
    Message::Change {
        seq,
        change: Change::Volume {
            volume: (seq % 1000) as u16,
        },
    }
}

#[test]
fn a_snapshot_goes_out_in_chunks_after_what_was_queued_before_it() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let threads = Arc::new(Mutex::new(Vec::new()));
    let w = ClientWriter::spawn(
        a,
        source(2500, Arc::new(AtomicU64::new(7)), threads.clone()),
    )
    .unwrap();
    w.send(Message::Welcome {
        protocol: CURRENT,
        build: "t".into(),
        player_run: 1,
        library: None,
    })
    .unwrap();
    w.request_snapshot().unwrap();
    w.send(change(8)).unwrap();
    let reader = std::thread::spawn(move || read_all(&mut b, Duration::from_secs(5)));
    w.finish_within(Duration::from_secs(10));
    let got = reader.join().unwrap();
    assert!(matches!(got[0], Message::Welcome { .. }));
    assert!(matches!(
        got[1],
        Message::SnapshotBegin {
            seq: 7,
            queue_len: 2500,
            ..
        }
    ));
    let sizes: Vec<usize> = got[2..5]
        .iter()
        .map(|m| match m {
            Message::QueueChunk { items } => items.len(),
            m => panic!("{m:?}"),
        })
        .collect();
    assert_eq!(sizes, [1000, 1000, 500]);
    assert_eq!(got[5], Message::SnapshotEnd);
    assert_eq!(got[6], change(8));
    assert_eq!(got.len(), 7);
    // The snapshot was built on the writer's thread, not on this one.
    let ids = threads.lock().unwrap().clone();
    assert_eq!(ids.len(), 1);
    assert_ne!(ids[0], std::thread::current().id());
}

#[test]
fn a_change_the_snapshot_already_holds_is_not_written_after_it() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let w = ClientWriter::spawn(
        a,
        source(1, Arc::new(AtomicU64::new(10)), Default::default()),
    )
    .unwrap();
    w.send(change(9)).unwrap();
    w.request_snapshot().unwrap();
    w.send(change(10)).unwrap();
    w.send(change(11)).unwrap();
    w.finish_within(Duration::from_secs(10));
    let got = read_all(&mut b, Duration::from_secs(5));
    // 9 came before the snapshot and is written (the window had no snapshot yet and drops it);
    // 10 is in the snapshot and is skipped; 11 follows.
    let seqs: Vec<u64> = got
        .iter()
        .filter_map(|m| {
            if let Message::Change { seq, .. } = m {
                Some(*seq)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(seqs, [9, 11]);
}

#[test]
fn a_window_that_leaves_in_the_middle_of_a_snapshot_ends_its_writer_and_nothing_else() {
    let scratch = Scratch::new();
    let dir = scratch.0.clone();
    let paths = chilpa_remote::unix::SocketPaths::new(Some(&dir), "p").unwrap();
    struct Held;
    impl chilpa_remote::unix::HoldsProfileLock for Held {}
    let policy = chilpa_remote::unix::Policy::current();
    let l = chilpa_remote::unix::Listener::bind(&paths, policy, Held).unwrap();
    // 50 000 entries: about 50 chunks, far more than the socket buffers hold.
    let src = source(50_000, Arc::new(AtomicU64::new(1)), Default::default());
    for round in 0..10 {
        let mut c = chilpa_remote::unix::connect(&paths, policy).unwrap();
        let w = ClientWriter::spawn(l.accept().unwrap(), src.clone()).unwrap();
        w.request_snapshot().unwrap();
        // Read the beginning and one chunk, then go away without a word.
        assert!(matches!(
            read_frame(&mut c).unwrap(),
            Some(Message::SnapshotBegin { .. })
        ));
        assert!(matches!(
            read_frame(&mut c).unwrap(),
            Some(Message::QueueChunk { .. })
        ));
        drop(c);
        let t = Instant::now();
        while !w.is_closed() {
            assert!(
                t.elapsed() < Duration::from_secs(5),
                "round {round}: the writer did not end"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(w.send(change(2)), Err(Closed));
        assert_eq!(w.request_snapshot(), Err(Closed));
        drop(w);
    }
    // The listener still serves a new window, which gets a whole snapshot.
    let mut c = chilpa_remote::unix::connect(&paths, policy).unwrap();
    let w = ClientWriter::spawn(l.accept().unwrap(), src).unwrap();
    w.request_snapshot().unwrap();
    let mut n = 0;
    loop {
        match read_frame(&mut c).unwrap().unwrap() {
            Message::QueueChunk { items } => n += items.len(),
            Message::SnapshotEnd => break,
            _ => {}
        }
    }
    assert_eq!(n, 50_000);
    drop(w);
    drop(l);
}

#[test]
fn a_client_that_does_not_read_never_slows_the_sender_and_gets_a_fresh_snapshot_after_the_gap() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let seq = Arc::new(AtomicU64::new(0));
    let w = ClientWriter::with_limits(
        a,
        source(3, seq.clone(), Default::default()),
        64,
        Duration::from_secs(30),
    )
    .unwrap();
    w.request_snapshot().unwrap();
    // The first snapshot is read before the flood begins: on a slow machine the writer's thread can start
    // so late that the queue has overflowed by then, and one snapshot, taken after the gap, is right.
    b.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut current: Option<u64> = None;
    let mut snapshots = 0;
    loop {
        match read_frame(&mut b).unwrap().unwrap() {
            Message::SnapshotBegin { seq, .. } => {
                current = Some(seq);
                snapshots += 1;
            }
            Message::SnapshotEnd => break,
            _ => {}
        }
    }
    // Messages of about 2 KiB each, so the socket buffer fills after a few hundred.
    let fat = |seq: u64| Message::Change {
        seq,
        change: Change::Notice {
            code: "x".repeat(2000),
            args: vec![],
        },
    };
    const N: u64 = 3_000;
    let t = Instant::now();
    for i in 1..=N {
        // The state first, then the change, as the player does.
        seq.store(i, Ordering::SeqCst);
        w.send(fat(i)).unwrap();
    }
    assert!(
        t.elapsed() < Duration::from_secs(5),
        "the sender waited for the client: {:?}",
        t.elapsed()
    );
    assert!(w.resyncs() >= 1, "the queue never overflowed");
    // Now the client reads: whenever it sees a snapshot it learns the seq, and from there on every
    // change is the next one. It ends with the last change.
    while let Ok(Some(m)) = read_frame(&mut b) {
        match m {
            Message::SnapshotBegin { seq, .. } => {
                current = Some(seq);
                snapshots += 1;
            }
            Message::Change { seq, .. } => {
                if let Some(c) = current {
                    assert_eq!(seq, c + 1, "a gap or a double after a snapshot");
                }
                current = Some(seq);
            }
            _ => {}
        }
        if current == Some(N) {
            break;
        }
    }
    assert!(snapshots >= 2, "only {snapshots} snapshot");
    assert_eq!(current, Some(N));
}

#[test]
fn a_client_that_never_reads_is_cut_off_after_the_write_timeout() {
    let (a, _b) = UnixStream::pair().unwrap();
    let w = ClientWriter::with_limits(
        a,
        source(50_000, Arc::new(AtomicU64::new(1)), Default::default()),
        8,
        Duration::from_millis(200),
    )
    .unwrap();
    w.request_snapshot().unwrap();
    let t = Instant::now();
    while !w.is_closed() {
        assert!(t.elapsed() < Duration::from_secs(10), "never cut off");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(w.send(change(1)), Err(Closed));
}

#[test]
fn dropping_the_writer_ends_its_thread_at_once_even_while_a_write_waits() {
    let (a, _b) = UnixStream::pair().unwrap();
    let w = ClientWriter::spawn(
        a,
        source(50_000, Arc::new(AtomicU64::new(1)), Default::default()),
    )
    .unwrap();
    w.request_snapshot().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    drop(w);
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
}

#[test]
fn no_message_is_lost_or_reordered_when_the_client_keeps_up() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let w = ClientWriter::spawn(
        a,
        source(1, Arc::new(AtomicU64::new(0)), Default::default()),
    )
    .unwrap();
    let reader = std::thread::spawn(move || read_all(&mut b, Duration::from_secs(10)));
    for i in 1..=200 {
        assert_eq!(w.send(change(i)).unwrap(), Queued::Ok);
        if i % 50 == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    w.finish_within(Duration::from_secs(10));
    let got = reader.join().unwrap();
    let want: Vec<Message> = (1..=200).map(change).collect();
    assert_eq!(got, want);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]
    /// Whatever mix of snapshots and changes is queued, the window decodes exactly the frames the
    /// writer was given, in order, with the snapshot in chunks of at most QUEUE_CHUNK.
    #[test]
    fn what_goes_in_comes_out_in_order(
        steps in proptest::collection::vec(prop_oneof![Just(None), (0u64..2500).prop_map(Some)], 0..20)
    ) {
        let (a, mut b) = UnixStream::pair().unwrap();
        // The snapshots asked for, in order; each call of the function takes the next one.
        let asked: Arc<Mutex<VecDeque<(u64, u64)>>> = Default::default();
        let asked2 = asked.clone();
        let src: Arc<SnapshotFn> = Arc::new(move || {
            let (seq, len) = asked2.lock().unwrap().pop_front().unwrap();
            let items: Vec<QueueItem> = (0..len).map(item).collect();
            let all: Vec<Message> = std::iter::once(begin(seq, len))
                .chain(queue_chunks(&items)).chain(std::iter::once(Message::SnapshotEnd)).collect();
            Box::new(all.into_iter())
        });
        let w = ClientWriter::spawn(a, src).unwrap();
        let reader = std::thread::spawn(move || read_all(&mut b, Duration::from_secs(10)));
        let mut want = Vec::new();
        let mut seq = 0u64;
        for s in &steps {
            match s {
                None => { seq += 1; w.send(change(seq)).unwrap(); want.push(change(seq)); }
                Some(len) => {
                    // The expected frames are the ones asked for, in the order asked.
                    asked.lock().unwrap().push_back((seq, *len));
                    w.request_snapshot().unwrap();
                    let items: Vec<QueueItem> = (0..*len).map(item).collect();
                    want.push(begin(seq, *len));
                    want.extend(queue_chunks(&items));
                    want.push(Message::SnapshotEnd);
                }
            }
        }
        w.finish_within(Duration::from_secs(10));
        let got = reader.join().unwrap();
        prop_assert_eq!(got, want);
    }
}

#[test]
fn a_snapshot_function_that_panics_closes_that_client_and_nothing_else() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let w = ClientWriter::spawn(
        a,
        Arc::new(|| -> Box<dyn Iterator<Item = Message> + Send> { panic!("snapshot failed") }),
    )
    .unwrap();
    w.request_snapshot().unwrap();
    let t = Instant::now();
    while !w.is_closed() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(w.is_closed());
    assert_eq!(w.send(change(1)), Err(Closed));
    // The window sees the end of the stream, not silence.
    assert!(read_all(&mut b, Duration::from_secs(2)).is_empty());
    drop(w);
}

fn done(req: u64) -> Message {
    Message::Done {
        req,
        result: CmdResult::Ok,
    }
}

/// A snapshot function whose first step waits for a signal, so the writer thread stays busy
/// while a test fills its queue.
fn gated(gate: Arc<Mutex<std::sync::mpsc::Receiver<()>>>) -> Arc<SnapshotFn> {
    Arc::new(move || {
        let gate = gate.clone();
        let mut step = 0;
        Box::new(std::iter::from_fn(move || {
            step += 1;
            match step {
                1 => {
                    let _ = gate.lock().unwrap().recv();
                    Some(begin(1, 0))
                }
                2 => Some(Message::SnapshotEnd),
                _ => None,
            }
        }))
    })
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_resync_keeps_the_answers_in_a_full_queue_and_drops_only_what_a_snapshot_carries() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let (open, gate) = std::sync::mpsc::channel();
    let w = ClientWriter::with_limits(
        a,
        gated(Arc::new(Mutex::new(gate))),
        8,
        Duration::from_secs(30),
    )
    .unwrap();
    w.request_snapshot().unwrap();
    wait_for("the snapshot never began", || w.snapshots() == 1);
    for i in 1..=3 {
        assert_eq!(w.send(change(i)).unwrap(), Queued::Ok);
    }
    let refused = Message::Refused {
        reason: RefuseReason::Other,
        player_protocol: CURRENT,
        player_build: "t".into(),
    };
    assert_eq!(w.send(done(77)).unwrap(), Queued::Ok);
    assert_eq!(w.send(refused.clone()).unwrap(), Queued::Ok);
    for i in 4..=6 {
        assert_eq!(w.send(change(i)).unwrap(), Queued::Ok);
    }
    // The queue is full: this one resyncs.
    assert_eq!(w.send(change(7)).unwrap(), Queued::Resync);
    assert_eq!(
        w.send(Message::Shutdown { save: true }).unwrap(),
        Queued::Ok
    );
    drop(open);
    assert!(w.finish_within(Duration::from_secs(5)));
    let got = read_all(&mut b, Duration::from_secs(5));
    let names: Vec<&str> = got
        .iter()
        .map(|m| match m {
            Message::SnapshotBegin { .. } => "begin",
            Message::SnapshotEnd => "end",
            Message::Done { req: 77, .. } => "done",
            Message::Refused { .. } => "refused",
            Message::Shutdown { save: true } => "shutdown",
            Message::Change { .. } => "change",
            m => panic!("{m:?}"),
        })
        .collect();
    // The first snapshot, the answers in order, a fresh snapshot, the end notice; no change.
    assert_eq!(
        names,
        ["begin", "end", "done", "refused", "begin", "end", "shutdown"]
    );
}

#[test]
fn replies_alone_filling_the_queue_fail_that_client_and_nobody_else() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let (open, gate) = std::sync::mpsc::channel();
    let w = ClientWriter::with_limits(
        a,
        gated(Arc::new(Mutex::new(gate))),
        4,
        Duration::from_secs(30),
    )
    .unwrap();
    w.request_snapshot().unwrap();
    wait_for("the snapshot never began", || w.snapshots() == 1);
    for i in 0..4 {
        assert_eq!(w.send(done(i)).unwrap(), Queued::Ok);
    }
    // No room for the snapshot behind four answers: the client is failed, not the memory bound.
    assert_eq!(w.send(done(4)), Err(Closed));
    assert!(w.is_closed());
    assert_eq!(w.send(change(1)), Err(Closed));
    drop(open);
    // The peer sees the connection end.
    let got = read_all(&mut b, Duration::from_secs(5));
    assert!(got
        .iter()
        .all(|m| !matches!(m, Message::Done { req: 4, .. })));
    assert!(!w.finish_within(Duration::from_secs(5)));
}

#[test]
fn finish_within_is_a_bound_over_all_writes_for_a_peer_that_does_not_read() {
    let (a, _b) = UnixStream::pair().unwrap();
    let w = ClientWriter::with_limits(
        a,
        source(1, Arc::new(AtomicU64::new(0)), Default::default()),
        512,
        Duration::from_secs(30),
    )
    .unwrap();
    let fat = |seq: u64| Message::Change {
        seq,
        change: Change::Notice {
            code: "x".repeat(2000),
            args: vec![],
        },
    };
    for i in 1..=500 {
        w.send(fat(i)).unwrap();
    }
    let t = Instant::now();
    assert!(!w.finish_within(Duration::from_millis(300)));
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

#[test]
fn finish_within_bounds_a_peer_that_reads_a_little_at_a_time() {
    let (a, mut b) = UnixStream::pair().unwrap();
    // Every single write succeeds within its timeout, so only a total bound ends this.
    let w = ClientWriter::with_limits(
        a,
        source(1, Arc::new(AtomicU64::new(0)), Default::default()),
        512,
        Duration::from_secs(30),
    )
    .unwrap();
    let fat = |seq: u64| Message::Change {
        seq,
        change: Change::Notice {
            code: "x".repeat(2000),
            args: vec![],
        },
    };
    for i in 1..=500 {
        w.send(fat(i)).unwrap();
    }
    let slow = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = [0u8; 4096];
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(6) {
            match b.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    });
    let t = Instant::now();
    assert!(!w.finish_within(Duration::from_millis(500)));
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    slow.join().unwrap();
}

#[test]
fn a_stalled_client_leaves_a_second_one_flowing() {
    let (a1, _stalled) = UnixStream::pair().unwrap();
    let (a2, mut b2) = UnixStream::pair().unwrap();
    let src = source(1, Arc::new(AtomicU64::new(0)), Default::default());
    let w1 = ClientWriter::with_limits(a1, src.clone(), 64, Duration::from_secs(30)).unwrap();
    let w2 = ClientWriter::with_limits(a2, src, 8192, Duration::from_secs(30)).unwrap();
    let reader = std::thread::spawn(move || read_all(&mut b2, Duration::from_secs(10)));
    const N: u64 = 3_000;
    let t = Instant::now();
    for i in 1..=N {
        let fat = Message::Change {
            seq: i,
            change: Change::Notice {
                code: "x".repeat(2000),
                args: vec![],
            },
        };
        w1.send(fat).unwrap();
        assert_eq!(w2.send(change(i)).unwrap(), Queued::Ok);
    }
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    assert!(w1.resyncs() >= 1, "the stalled client never overflowed");
    assert_eq!(w2.resyncs(), 0);
    assert!(w2.finish_within(Duration::from_secs(10)));
    let seqs: Vec<u64> = reader
        .join()
        .unwrap()
        .iter()
        .filter_map(|m| {
            if let Message::Change { seq, .. } = m {
                Some(*seq)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(seqs, (1..=N).collect::<Vec<_>>());
}

/// A private directory of its own: a name nobody can predict, made with `create_dir` (which
/// fails on anything already there) and removed again by this value only.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Scratch {
        use std::os::unix::fs::DirBuilderExt;
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!(
            "cw-{}-{}-{nanos}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        );
        let p = std::env::temp_dir().join(name);
        std::fs::DirBuilder::new().mode(0o700).create(&p).unwrap();
        Scratch(p)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
