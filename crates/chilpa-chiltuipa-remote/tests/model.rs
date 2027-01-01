//! The model against the mirror: any run of operations, a snapshot taken at any point plus the
//! changes after it, equals the player's state; a lost or doubled change is always found; the
//! stale-id cases are written out one by one.

use chilpa_chiltuipa_remote::mirror::*;
use chilpa_chiltuipa_remote::script::{check_model, run_ops, run_updates};
use chilpa_chiltuipa_remote::state::*;
use proptest::prelude::*;

fn id(n: u64) -> ItemId {
    ItemId(n)
}

fn ids(s: &State) -> Vec<u64> {
    s.model().queue.iter().map(|q| q.id.0).collect()
}

/// A state with queue 1 2 3 4 5 and 1 playing at 0.
fn five() -> State {
    let mut s = State::new(7);
    assert_eq!(
        s.apply(Op::Enqueue {
            tracks: vec![10, 20, 30, 40, 50],
            at: At::Later
        })
        .result,
        CmdResult::Ok
    );
    assert_eq!(s.apply(Op::PlayFrom { id: id(1) }).result, CmdResult::Ok);
    s
}

fn mirror_of(s: &State, chunk: usize) -> Mirror {
    let mut m = Mirror::new();
    for u in s.snapshot().updates(chunk) {
        m.apply(u).unwrap();
    }
    m
}

fn feed(m: &mut Mirror, out: &Outcome) {
    for e in &out.events {
        m.apply(Update::Change(e.clone())).unwrap();
    }
}

// --- stale ids ----------------------------------------------------------------------------

#[test]
fn next_from_is_idempotent_two_windows_skip_one_track() {
    let mut s = five();
    assert_eq!(s.apply(Op::Next { from: id(1) }).result, CmdResult::Ok);
    assert_eq!(s.model().current, Some(id(2)));
    let seq = s.model().seq;
    // The second window, which still saw 1 playing:
    let again = s.apply(Op::Next { from: id(1) });
    assert_eq!(again.result, CmdResult::Stale);
    assert!(again.events.is_empty());
    assert_eq!(s.model().current, Some(id(2)));
    assert_eq!(s.model().seq, seq);
}

#[test]
fn previous_and_seek_name_the_current_entry() {
    let mut s = five();
    s.apply(Op::Next { from: id(1) });
    assert_eq!(
        s.apply(Op::Previous { from: id(1) }).result,
        CmdResult::Stale
    );
    assert_eq!(
        s.apply(Op::Seek {
            item: id(1),
            to_ms: 5
        })
        .result,
        CmdResult::Stale
    );
    assert_eq!(
        s.apply(Op::Seek {
            item: id(2),
            to_ms: 5
        })
        .result,
        CmdResult::Ok
    );
    assert_eq!(s.model().transport.position_ms, 5);
    assert_eq!(s.apply(Op::Previous { from: id(2) }).result, CmdResult::Ok);
    assert_eq!(s.model().current, Some(id(1)));
    // At the first entry, previous starts it again.
    s.apply(Op::Seek {
        item: id(1),
        to_ms: 9,
    });
    assert_eq!(s.apply(Op::Previous { from: id(1) }).result, CmdResult::Ok);
    assert_eq!(
        (s.model().current, s.model().transport.position_ms),
        (Some(id(1)), 0)
    );
}

#[test]
fn remove_finds_the_entry_wherever_it_has_moved() {
    let mut s = five();
    assert_eq!(
        s.apply(Op::Move {
            id: id(4),
            after: None
        })
        .result,
        CmdResult::Ok
    );
    assert_eq!(ids(&s), [4, 1, 2, 3, 5]);
    assert_eq!(
        s.apply(Op::Remove { ids: vec![id(4)] }).result,
        CmdResult::Ok
    );
    assert_eq!(ids(&s), [1, 2, 3, 5]);
    // Twice: harmless, and told.
    let seq = s.model().seq;
    assert_eq!(
        s.apply(Op::Remove { ids: vec![id(4)] }).result,
        CmdResult::Stale
    );
    assert_eq!(s.model().seq, seq);
    // One of two is still there: done for that one.
    let out = s.apply(Op::Remove {
        ids: vec![id(4), id(5)],
    });
    assert_eq!(out.result, CmdResult::Ok);
    assert_eq!(out.events.len(), 1);
    assert_eq!(ids(&s), [1, 2, 3]);
}

#[test]
fn ids_of_removed_entries_are_not_given_out_again() {
    let mut s = five();
    s.apply(Op::Clear);
    assert!(s.model().queue.is_empty());
    s.apply(Op::Enqueue {
        tracks: vec![10],
        at: At::Later,
    });
    assert_eq!(ids(&s), [6]);
    assert_eq!(s.apply(Op::PlayFrom { id: id(1) }).result, CmdResult::Stale);
}

#[test]
fn move_and_enqueue_after_a_gone_id_are_stale() {
    let mut s = five();
    s.apply(Op::Remove { ids: vec![id(3)] });
    let seq = s.model().seq;
    for op in [
        Op::Move {
            id: id(3),
            after: None,
        },
        Op::Move {
            id: id(2),
            after: Some(id(3)),
        },
        Op::Enqueue {
            tracks: vec![1],
            at: At::After(id(3)),
        },
        Op::PlayFrom { id: id(3) },
    ] {
        let out = s.apply(op);
        assert_eq!(out.result, CmdResult::Stale);
        assert!(out.events.is_empty());
    }
    assert_eq!(s.model().seq, seq);
    assert_eq!(
        s.apply(Op::Move {
            id: id(2),
            after: Some(id(2))
        })
        .result,
        CmdResult::Err(ErrCode::Invalid)
    );
}

#[test]
fn removing_the_current_entry_moves_on_to_the_one_after_it() {
    let mut s = five();
    s.apply(Op::Remove {
        ids: vec![id(1), id(2)],
    });
    assert_eq!(s.model().current, Some(id(3)));
    assert_eq!(s.model().transport.mode, Mode::Playing);
    s.apply(Op::Remove {
        ids: vec![id(3), id(4), id(5)],
    });
    assert_eq!(s.model().current, None);
    assert_eq!(s.model().transport.mode, Mode::Stopped);
}

#[test]
fn next_at_the_end_stops() {
    let mut s = five();
    s.apply(Op::PlayFrom { id: id(5) });
    assert_eq!(s.apply(Op::Next { from: id(5) }).result, CmdResult::Ok);
    assert_eq!(
        (s.model().current, s.model().transport.mode),
        (None, Mode::Stopped)
    );
}

#[test]
fn changes_that_change_nothing_say_nothing() {
    let mut s = five();
    s.apply(Op::Pause { position_ms: 3 });
    for op in [
        Op::Pause { position_ms: 9 },
        Op::SetVolume(100),
        Op::Move {
            id: id(1),
            after: None,
        },
        Op::Clear,
        Op::Metadata(None),
    ] {
        let out = s.apply(op);
        assert_eq!(out.result, CmdResult::Ok);
        assert!(
            out.events.iter().all(|e| matches!(
                e.change,
                Change::QueueRemove { .. } | Change::QueueCurrent { .. } | Change::Transport(_)
            )) || out.events.is_empty()
        );
    }
    let mut t = State::new(1);
    for op in [
        Op::Pause { position_ms: 0 },
        Op::SetVolume(100),
        Op::Clear,
        Op::Stop,
        Op::Metadata(None),
    ] {
        let out = t.apply(op);
        assert_eq!((out.result, out.events.len()), (CmdResult::Ok, 0));
    }
}

#[test]
fn limits_are_refused_without_a_change() {
    let mut s = State::new(1);
    assert_eq!(
        s.apply(Op::Enqueue {
            tracks: vec![],
            at: At::Later
        })
        .result,
        CmdResult::Err(ErrCode::Empty)
    );
    assert_eq!(
        s.apply(Op::Enqueue {
            tracks: vec![0; MAX_ENQUEUE + 1],
            at: At::Later
        })
        .result,
        CmdResult::Err(ErrCode::TooMany)
    );
    assert_eq!(
        s.apply(Op::SetVolume(101)).result,
        CmdResult::Err(ErrCode::Invalid)
    );
    assert_eq!(
        s.apply(Op::Play { position_ms: 0 }).result,
        CmdResult::Err(ErrCode::Empty)
    );
    let long = "x".repeat(MAX_TEXT + 1);
    assert_eq!(
        s.apply(Op::Notice {
            code: long,
            args: vec![]
        })
        .result,
        CmdResult::Err(ErrCode::TooLong)
    );
    for _ in 0..(MAX_QUEUE / MAX_ENQUEUE) {
        assert_eq!(
            s.apply(Op::Enqueue {
                tracks: vec![0; MAX_ENQUEUE],
                at: At::Later
            })
            .result,
            CmdResult::Ok
        );
    }
    assert_eq!(
        s.apply(Op::Enqueue {
            tracks: vec![0],
            at: At::Later
        })
        .result,
        CmdResult::Err(ErrCode::QueueFull)
    );
    assert_eq!(s.model().seq, (MAX_QUEUE / MAX_ENQUEUE) as u64);
}

// --- the mirror ------------------------------------------------------------------------------

#[test]
fn a_gap_and_a_repeat_are_found_and_a_snapshot_cures_them() {
    let mut s = five();
    let mut m = mirror_of(&s, 2);
    let a = s.apply(Op::Next { from: id(1) });
    let b = s.apply(Op::SetVolume(40));
    let c = s.apply(Op::Next { from: id(2) });
    // `a` arrives, `b` is lost, `c` arrives.
    feed(&mut m, &a);
    let first_of_c = c.events[0].clone();
    assert_eq!(
        m.apply(Update::Change(first_of_c.clone())),
        Err(MirrorError::Gap {
            expected: first_of_c.seq - 1,
            got: first_of_c.seq
        })
    );
    assert!(m.needs_snapshot());
    assert_eq!(
        m.apply(Update::Change(b.events[0].clone())),
        Err(MirrorError::NoSnapshot)
    );
    for u in s.snapshot().updates(3) {
        m.apply(u).unwrap();
    }
    assert_eq!(m.model(), Some(s.model()));

    // A frame twice.
    let d = s.apply(Op::SetVolume(10));
    m.apply(Update::Change(d.events[0].clone())).unwrap();
    assert_eq!(
        m.apply(Update::Change(d.events[0].clone())),
        Err(MirrorError::Duplicate {
            seq: d.events[0].seq
        })
    );
    assert!(m.needs_snapshot());
}

#[test]
fn a_change_that_does_not_fit_is_an_error_and_changes_nothing() {
    let s = five();
    let mut m = mirror_of(&s, 100);
    let before = m.model().cloned();
    let seq = s.model().seq + 1;
    let bad = Event {
        seq,
        change: Change::QueueRemove {
            ids: vec![id(1), id(99)],
        },
    };
    assert_eq!(
        m.apply(Update::Change(bad)),
        Err(MirrorError::Change(ChangeFault::UnknownItem))
    );
    assert_eq!(m.model().cloned(), before);
    assert!(m.needs_snapshot());
}

#[test]
fn a_broken_snapshot_is_refused() {
    let s = five();
    let ups: Vec<Update> = s.snapshot().updates(2).collect();
    // Without the last chunk.
    let mut m = Mirror::new();
    for u in &ups[..ups.len() - 2] {
        m.apply(u.clone()).unwrap();
    }
    assert_eq!(
        m.apply(Update::End),
        Err(MirrorError::Snapshot(SnapshotFault::WrongLength))
    );
    // A change in the middle, a chunk without a begin, the same chunk twice.
    let mut m = Mirror::new();
    m.apply(ups[0].clone()).unwrap();
    assert!(m
        .apply(Update::Change(Event {
            seq: 1,
            change: Change::Volume(1)
        }))
        .is_err());
    assert_eq!(
        Mirror::new().apply(ups[1].clone()),
        Err(MirrorError::Snapshot(SnapshotFault::NoBegin))
    );
    let mut m = Mirror::new();
    m.apply(ups[0].clone()).unwrap();
    m.apply(ups[1].clone()).unwrap();
    assert_eq!(
        m.apply(ups[1].clone()),
        Err(MirrorError::Snapshot(SnapshotFault::DuplicateItem))
    );
}

#[test]
fn a_newer_snapshot_replaces_one_that_was_half_way_and_the_old_model_stays_until_then() {
    let mut s = five();
    let mut m = mirror_of(&s, 1);
    let old = m.model().cloned();
    s.apply(Op::Clear);
    let mut it = s.snapshot().updates(1).collect::<Vec<_>>().into_iter();
    // Half of a snapshot of the six-entry state, then the player sends a fresh one.
    s.apply(Op::Enqueue {
        tracks: vec![1, 2, 3],
        at: At::Later,
    });
    let fresh = s.snapshot();
    m.apply(it.next().unwrap()).unwrap();
    assert!(m.is_loading());
    assert_eq!(m.model().cloned(), old);
    for u in fresh.updates(2) {
        m.apply(u).unwrap();
    }
    assert_eq!(m.model(), Some(s.model()));
}

#[test]
fn snapshot_is_built_from_a_copy_and_cut_into_chunks() {
    let (entries, chunk, rest) = if cfg!(miri) { (80, 30, 20) } else { (4000, 1500, 1000) };
    let mut s = State::new(1);
    s.apply(Op::Enqueue {
        tracks: (0..entries as u64).collect(),
        at: At::Later,
    });
    let snap = s.snapshot();
    s.apply(Op::Clear); // the copy does not move
    let ups: Vec<Update> = snap.updates(chunk).collect();
    assert_eq!(ups.len(), 2 + 3);
    assert!(matches!(&ups[3], Update::Chunk(c) if c.len() == rest));
    let mut m = Mirror::new();
    for u in ups {
        m.apply(u).unwrap();
    }
    assert_eq!(m.model().map(|x| x.queue.len()), Some(entries));
}

// --- generated runs ------------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 8 } else { 400 }))]

    /// Any bytes read as a run of operations: the promises of the model hold and every mirror,
    /// from any snapshot point, ends equal to the state.
    #[test]
    fn mirror_equals_state(data in proptest::collection::vec(any::<u8>(), 0..(if cfg!(miri) { 150 } else { 1500 }))) {
        prop_assert_eq!(run_ops(&data), Ok(()));
    }

    /// Any bytes read as updates: no panic, and a mirror never takes a change after an error.
    #[test]
    fn mirror_survives_any_updates(data in proptest::collection::vec(any::<u8>(), 0..(if cfg!(miri) { 150 } else { 1500 }))) {
        prop_assert_eq!(run_updates(&data), Ok(()));
    }

    /// Losing one change that is followed by another is always found, and a new snapshot
    /// brings the mirror back in step.
    #[test]
    fn a_dropped_or_doubled_change_is_always_found(
        data in proptest::collection::vec(any::<u8>(), 20..(if cfg!(miri) { 100 } else { 400 })),
        which in any::<u16>(),
        double in any::<bool>(),
    ) {
        let mut s = State::new(3);
        s.apply(Op::Enqueue { tracks: (0..30).collect(), at: At::Later });
        let mut m = mirror_of(&s, 7);
        // Play ops from the bytes, collecting all changes.
        let mut events = Vec::new();
        for w in data.chunks(3) {
            let sel = u64::from(w[0]);
            let cur = s.model().current.unwrap_or(id(1));
            let op = match w[0] % 6 {
                0 => Op::Next { from: cur },
                1 => Op::SetVolume(w.get(1).copied().unwrap_or(0) % 100),
                2 => Op::Remove { ids: vec![id(1 + sel % 40)] },
                3 => Op::Move { id: id(1 + sel % 40), after: Some(id(1 + u64::from(w.get(1).copied().unwrap_or(0)) % 40)) },
                4 => Op::Enqueue { tracks: vec![sel], at: At::Next },
                _ => Op::Pause { position_ms: sel },
            };
            events.extend(s.apply(op).events);
        }
        prop_assume!(events.len() >= 2);
        let k = usize::from(which) % (events.len() - 1);
        for e in &events[..k] {
            m.apply(Update::Change(e.clone())).unwrap();
        }
        if double {
            m.apply(Update::Change(events[k].clone())).unwrap();
            prop_assert_eq!(m.apply(Update::Change(events[k].clone())), Err(MirrorError::Duplicate { seq: events[k].seq }));
        } else {
            // events[k] is lost; the next one shows it.
            let got = events[k + 1].seq;
            prop_assert_eq!(m.apply(Update::Change(events[k + 1].clone())), Err(MirrorError::Gap { expected: got - 1, got }));
        }
        prop_assert!(m.needs_snapshot());
        for u in s.snapshot().updates(5) {
            m.apply(u).unwrap();
        }
        prop_assert_eq!(m.model(), Some(s.model()));
        prop_assert_eq!(check_model(s.model()), Ok(()));
    }
}

/// Inputs the fuzzer should start from (and any it finds are added here): a few fixed byte runs.
#[test]
fn seed_inputs() {
    let seeds: [&[u8]; 6] = [
        &[],
        &[0, 0, 5, 3, 1, 1, 0, 0, 0],
        &[7; 64],
        &[
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
        ],
        &[2, 0, 9, 0, 1, 7, 0, 1, 7, 0, 1, 3, 0, 1, 3, 0, 1, 5, 0, 0],
        &[255; 300],
    ];
    for s in seeds {
        assert_eq!(run_ops(s), Ok(()));
        assert_eq!(run_updates(s), Ok(()));
    }
}

// --- limits: each check at the cap and one past it --------------------------------------------

fn head() -> SnapshotBegin {
    SnapshotBegin {
        run: 1,
        seq: 0,
        now_playing: None,
        transport: Transport {
            mode: Mode::Stopped,
            position_ms: 0,
            rate_milli: 1000,
        },
        volume: 100,
        shuffle: false,
        stop_after: false,
        repeat: Repeat::Off,
        library_rev: 0,
        current: None,
        sound: Default::default(),
        server_setup: Default::default(),
        servers: Default::default(),
        queue_len: 0,
    }
}

fn items(from: u64, n: usize) -> Vec<QueueItem> {
    (0..n as u64)
        .map(|i| QueueItem {
            id: id(from + i),
            track: i,
            text: None,
        })
        .collect()
}

fn live_with(head: SnapshotBegin, queue: Vec<QueueItem>) -> Mirror {
    let mut m = Mirror::new();
    m.apply(Update::Begin(head)).unwrap();
    for c in queue.chunks(MAX_CHUNK) {
        m.apply(Update::Chunk(c.to_vec())).unwrap();
    }
    m.apply(Update::End).unwrap();
    m
}

fn live() -> Mirror {
    live_with(head(), vec![])
}

/// Applies `change` as the next one; the mirror needs a snapshot after any error.
fn change(m: &mut Mirror, c: Change) -> Result<(), MirrorError> {
    let seq = m.model().unwrap().seq + 1;
    m.apply(Update::Change(Event { seq, change: c }))
}

fn tr(mode: Mode, position_ms: u64, rate_milli: u32) -> Transport {
    Transport {
        mode,
        position_ms,
        rate_milli,
    }
}

fn np(text: usize, duration_ms: u64) -> NowPlaying {
    NowPlaying {
        item: id(1),
        title: "x".repeat(text),
        artist: String::new(),
        album: String::new(),
        duration_ms,
    }
}

fn begin_err(h: SnapshotBegin) -> Result<(), MirrorError> {
    Mirror::new().apply(Update::Begin(h))
}

#[test]
fn snapshot_head_limits() {
    let big = |n| SnapshotBegin {
        queue_len: n,
        ..head()
    };
    assert_eq!(begin_err(big(MAX_QUEUE)), Ok(()));
    assert_eq!(
        begin_err(big(MAX_QUEUE + 1)),
        Err(MirrorError::Snapshot(SnapshotFault::TooLarge))
    );
    let vol = |v| SnapshotBegin {
        volume: v,
        ..head()
    };
    assert_eq!(begin_err(vol(100)), Ok(()));
    assert_eq!(
        begin_err(vol(101)),
        Err(MirrorError::Snapshot(SnapshotFault::Invalid))
    );
    let seq = |s| SnapshotBegin { seq: s, ..head() };
    assert_eq!(begin_err(seq(u64::MAX - 1)), Ok(()));
    assert_eq!(
        begin_err(seq(u64::MAX)),
        Err(MirrorError::Snapshot(SnapshotFault::Invalid))
    );
    let t = |t| SnapshotBegin {
        transport: t,
        ..head()
    };
    assert_eq!(
        begin_err(t(tr(Mode::Playing, MAX_POSITION_MS, MAX_RATE_MILLI))),
        Ok(())
    );
    assert!(begin_err(t(tr(Mode::Playing, MAX_POSITION_MS + 1, 1000))).is_err());
    assert!(begin_err(t(tr(Mode::Playing, 0, MAX_RATE_MILLI + 1))).is_err());
    assert!(begin_err(t(tr(Mode::Playing, 0, 0))).is_err());
    assert_eq!(begin_err(t(tr(Mode::Paused, 0, 0))), Ok(()));
    let n = |n| SnapshotBegin {
        now_playing: Some(n),
        ..head()
    };
    assert_eq!(begin_err(n(np(MAX_TEXT, MAX_POSITION_MS))), Ok(()));
    assert!(begin_err(n(np(MAX_TEXT + 1, 0))).is_err());
    assert!(begin_err(n(np(0, MAX_POSITION_MS + 1))).is_err());
}

#[test]
fn a_change_cannot_follow_the_last_possible_seq() {
    let mut m = live_with(
        SnapshotBegin {
            seq: u64::MAX - 1,
            ..head()
        },
        vec![],
    );
    assert_eq!(change(&mut m, Change::Volume(5)), Ok(()));
    assert_eq!(m.model().unwrap().seq, u64::MAX);
    let r = m.apply(Update::Change(Event {
        seq: u64::MAX,
        change: Change::Volume(6),
    }));
    assert!(r.is_err());
    assert!(m.needs_snapshot());
}

#[test]
fn chunk_and_end_limits() {
    let mut m = Mirror::new();
    m.apply(Update::Begin(SnapshotBegin {
        queue_len: MAX_CHUNK + 1,
        ..head()
    }))
    .unwrap();
    assert_eq!(
        m.apply(Update::Chunk(items(1, MAX_CHUNK + 1))),
        Err(MirrorError::Snapshot(SnapshotFault::TooLarge))
    );
    let mut m = Mirror::new();
    m.apply(Update::Begin(SnapshotBegin {
        queue_len: MAX_CHUNK + 1,
        ..head()
    }))
    .unwrap();
    assert_eq!(m.apply(Update::Chunk(items(1, MAX_CHUNK))), Ok(()));
    assert_eq!(
        m.apply(Update::Chunk(items(1 + MAX_CHUNK as u64, 2))),
        Err(MirrorError::Snapshot(SnapshotFault::WrongLength))
    );
    // The current entry must be in the queue.
    let mut m = Mirror::new();
    m.apply(Update::Begin(SnapshotBegin {
        queue_len: 1,
        current: Some(id(9)),
        ..head()
    }))
    .unwrap();
    m.apply(Update::Chunk(items(1, 1))).unwrap();
    assert_eq!(
        m.apply(Update::End),
        Err(MirrorError::Snapshot(SnapshotFault::Invalid))
    );
    // A change in the middle of a snapshot.
    let mut m = Mirror::new();
    m.apply(Update::Begin(head())).unwrap();
    assert_eq!(
        m.apply(Update::Change(Event {
            seq: 1,
            change: Change::Volume(1)
        })),
        Err(MirrorError::Snapshot(SnapshotFault::ChangeInside))
    );
}

#[test]
fn a_change_at_or_below_the_snapshot_seq_is_a_repeat() {
    let mut s = five();
    let before = s.apply(Op::SetVolume(50));
    let mut m = mirror_of(&s, 100);
    // The sender holds changes until End and drops those at or below the snapshot seq; one that
    // is sent anyway is refused.
    let at = s.model().seq;
    assert_eq!(
        m.apply(Update::Change(before.events[0].clone())),
        Err(MirrorError::Duplicate {
            seq: before.events[0].seq
        })
    );
    let mut m = mirror_of(&s, 100);
    assert_eq!(
        m.apply(Update::Change(Event {
            seq: at,
            change: Change::Volume(1)
        })),
        Err(MirrorError::Duplicate { seq: at })
    );
    let mut m = mirror_of(&s, 100);
    assert_eq!(change(&mut m, Change::Volume(1)), Ok(()));
}

#[test]
fn change_limits() {
    for (c, ok) in [
        (Change::Volume(100), true),
        (Change::Volume(101), false),
        (
            Change::Transport(tr(Mode::Playing, MAX_POSITION_MS, MAX_RATE_MILLI)),
            true,
        ),
        (
            Change::Transport(tr(Mode::Playing, MAX_POSITION_MS + 1, 1000)),
            false,
        ),
        (
            Change::Transport(tr(Mode::Playing, 0, MAX_RATE_MILLI + 1)),
            false,
        ),
        (Change::Transport(tr(Mode::Playing, 0, 0)), false),
        (Change::Transport(tr(Mode::Paused, 0, 0)), true),
        (
            Change::NowPlaying(Some(np(MAX_TEXT, MAX_POSITION_MS))),
            true,
        ),
        (Change::NowPlaying(Some(np(MAX_TEXT + 1, 0))), false),
        (Change::NowPlaying(Some(np(0, MAX_POSITION_MS + 1))), false),
        (
            Change::Notice {
                code: "x".repeat(MAX_TEXT),
                args: vec!["y".repeat(MAX_TEXT); MAX_ARGS],
            },
            true,
        ),
        (
            Change::Notice {
                code: "x".repeat(MAX_TEXT + 1),
                args: vec![],
            },
            false,
        ),
        (
            Change::Notice {
                code: String::new(),
                args: vec!["y".repeat(MAX_TEXT + 1)],
            },
            false,
        ),
        (
            Change::Notice {
                code: String::new(),
                args: vec![String::new(); MAX_ARGS + 1],
            },
            false,
        ),
    ] {
        let mut m = live();
        let r = change(&mut m, c.clone());
        assert_eq!(r.is_ok(), ok, "{c:?}");
        assert_eq!(m.needs_snapshot(), !ok, "{c:?}");
    }
}

#[test]
fn queue_change_limits() {
    // Insert: the list limit of one change, the queue limit, an unknown anchor, a repeated id.
    let mut m = live();
    assert_eq!(
        change(
            &mut m,
            Change::QueueInsert {
                after: None,
                items: items(1, MAX_ENQUEUE)
            }
        ),
        Ok(())
    );
    let mut m = live();
    assert_eq!(
        change(
            &mut m,
            Change::QueueInsert {
                after: None,
                items: items(1, MAX_ENQUEUE + 1)
            }
        ),
        Err(MirrorError::Change(ChangeFault::TooLarge))
    );
    let full = |n| {
        live_with(
            SnapshotBegin {
                queue_len: n,
                ..head()
            },
            items(1, n),
        )
    };
    let mut m = full(MAX_QUEUE - 1);
    assert_eq!(
        change(
            &mut m,
            Change::QueueInsert {
                after: None,
                items: items(1_000_000, 1)
            }
        ),
        Ok(())
    );
    let mut m = full(MAX_QUEUE - 1);
    assert_eq!(
        change(
            &mut m,
            Change::QueueInsert {
                after: None,
                items: items(1_000_000, 2)
            }
        ),
        Err(MirrorError::Change(ChangeFault::TooLarge))
    );
    let mut m = full(2);
    assert_eq!(
        change(
            &mut m,
            Change::QueueInsert {
                after: Some(id(99)),
                items: items(10, 1)
            }
        ),
        Err(MirrorError::Change(ChangeFault::UnknownItem))
    );
    let mut m = full(2);
    assert_eq!(
        change(
            &mut m,
            Change::QueueInsert {
                after: None,
                items: items(2, 1)
            }
        ),
        Err(MirrorError::Change(ChangeFault::DuplicateItem))
    );
    let mut m = full(2);
    let twice = vec![items(10, 1)[0].clone(), items(10, 1)[0].clone()];
    assert_eq!(
        change(
            &mut m,
            Change::QueueInsert {
                after: None,
                items: twice
            }
        ),
        Err(MirrorError::Change(ChangeFault::DuplicateItem))
    );
    // Remove: the list limit, a repeated id, an unknown id.
    let all = |n: usize| (1..=n as u64).map(id).collect::<Vec<_>>();
    let mut m = full(MAX_ENQUEUE + 1);
    assert_eq!(
        change(
            &mut m,
            Change::QueueRemove {
                ids: all(MAX_ENQUEUE)
            }
        ),
        Ok(())
    );
    let mut m = full(MAX_ENQUEUE + 1);
    assert_eq!(
        change(
            &mut m,
            Change::QueueRemove {
                ids: all(MAX_ENQUEUE + 1)
            }
        ),
        Err(MirrorError::Change(ChangeFault::TooLarge))
    );
    let mut m = full(3);
    assert_eq!(
        change(
            &mut m,
            Change::QueueRemove {
                ids: vec![id(1), id(1)]
            }
        ),
        Err(MirrorError::Change(ChangeFault::DuplicateItem))
    );
    let mut m = full(3);
    assert_eq!(
        change(&mut m, Change::QueueRemove { ids: vec![id(9)] }),
        Err(MirrorError::Change(ChangeFault::UnknownItem))
    );
    // Move: after itself, an unknown id, an unknown anchor.
    for (c, e) in [
        (
            Change::QueueMove {
                id: id(1),
                after: Some(id(1)),
            },
            ChangeFault::Invalid,
        ),
        (
            Change::QueueMove {
                id: id(9),
                after: None,
            },
            ChangeFault::UnknownItem,
        ),
        (
            Change::QueueMove {
                id: id(1),
                after: Some(id(9)),
            },
            ChangeFault::UnknownItem,
        ),
    ] {
        let mut m = full(3);
        assert_eq!(change(&mut m, c), Err(MirrorError::Change(e)));
    }
    // Current: an unknown id is refused.
    let mut m = full(3);
    assert_eq!(
        change(&mut m, Change::QueueCurrent { id: Some(id(9)) }),
        Err(MirrorError::Change(ChangeFault::UnknownItem))
    );
}

#[test]
fn removing_the_current_entry_never_leaves_a_dangling_current() {
    let s = five();
    let mut m = mirror_of(&s, 100);
    assert_eq!(m.model().unwrap().current, Some(id(1)));
    // QueueRemove alone: current is cleared at once; the QueueCurrent that follows sets it.
    change(&mut m, Change::QueueRemove { ids: vec![id(1)] }).unwrap();
    assert_eq!(m.model().unwrap().current, None);
    change(&mut m, Change::QueueCurrent { id: Some(id(2)) }).unwrap();
    assert_eq!(m.model().unwrap().current, Some(id(2)));
    // And a remove that leaves the current entry does not touch it.
    change(&mut m, Change::QueueRemove { ids: vec![id(5)] }).unwrap();
    assert_eq!(m.model().unwrap().current, Some(id(2)));
}

#[test]
fn state_limits_at_the_cap_and_one_past() {
    let mut s = State::new(1);
    let t = |n| Op::Notice {
        code: "c".into(),
        args: vec!["a".repeat(n)],
    };
    assert_eq!(s.apply(t(MAX_TEXT)).result, CmdResult::Ok);
    assert_eq!(
        s.apply(t(MAX_TEXT + 1)).result,
        CmdResult::Err(ErrCode::TooLong)
    );
    let args = |n| Op::Notice {
        code: String::new(),
        args: vec![String::new(); n],
    };
    assert_eq!(s.apply(args(MAX_ARGS)).result, CmdResult::Ok);
    assert_eq!(
        s.apply(args(MAX_ARGS + 1)).result,
        CmdResult::Err(ErrCode::TooLong)
    );
    assert_eq!(
        s.apply(Op::Metadata(Some(np(MAX_TEXT, MAX_POSITION_MS))))
            .result,
        CmdResult::Ok
    );
    assert_eq!(
        s.apply(Op::Metadata(Some(np(MAX_TEXT + 1, 0)))).result,
        CmdResult::Err(ErrCode::TooLong)
    );
    assert_eq!(
        s.apply(Op::Metadata(Some(np(0, MAX_POSITION_MS + 1))))
            .result,
        CmdResult::Err(ErrCode::TooLong)
    );
    assert_eq!(s.apply(Op::SetVolume(100)).result, CmdResult::Ok);
    assert_eq!(
        s.apply(Op::SetVolume(101)).result,
        CmdResult::Err(ErrCode::Invalid)
    );
    s.apply(Op::Enqueue {
        tracks: vec![1, 2],
        at: At::Later,
    });
    assert_eq!(
        s.apply(Op::Play {
            position_ms: MAX_POSITION_MS
        })
        .result,
        CmdResult::Ok
    );
    assert_eq!(
        s.apply(Op::Play {
            position_ms: MAX_POSITION_MS + 1
        })
        .result,
        CmdResult::Err(ErrCode::Invalid)
    );
    assert_eq!(
        s.apply(Op::Seek {
            item: id(1),
            to_ms: MAX_POSITION_MS + 1
        })
        .result,
        CmdResult::Err(ErrCode::Invalid)
    );
    assert_eq!(
        s.apply(Op::Seek {
            item: id(1),
            to_ms: 7
        })
        .result,
        CmdResult::Ok
    );
    let seq = s.model().seq;
    assert_eq!(
        s.apply(Op::Pause {
            position_ms: MAX_POSITION_MS + 1
        })
        .result,
        CmdResult::Err(ErrCode::Invalid)
    );
    assert_eq!(s.model().seq, seq);
    assert_eq!(
        s.apply(Op::Pause {
            position_ms: MAX_POSITION_MS
        })
        .result,
        CmdResult::Ok
    );
    // The ids of one Remove.
    let many = |n: usize| Op::Remove {
        ids: (0..n as u64).map(|i| id(1000 + i)).collect(),
    };
    assert_eq!(s.apply(many(MAX_ENQUEUE)).result, CmdResult::Stale);
    assert_eq!(
        s.apply(many(MAX_ENQUEUE + 1)).result,
        CmdResult::Err(ErrCode::TooMany)
    );
}

#[test]
fn clearing_a_full_queue_is_several_changes_that_each_fit_the_wire() {
    let mut s = State::new(1);
    for _ in 0..(MAX_QUEUE / MAX_ENQUEUE) {
        s.apply(Op::Enqueue {
            tracks: vec![0; MAX_ENQUEUE],
            at: At::Later,
        });
    }
    s.apply(Op::Play { position_ms: 0 });
    let mut m = mirror_of(&s, MAX_CHUNK);
    let out = s.apply(Op::Clear);
    assert_eq!(out.result, CmdResult::Ok);
    let removes: Vec<usize> = out
        .events
        .iter()
        .filter_map(|e| match &e.change {
            Change::QueueRemove { ids } => Some(ids.len()),
            _ => None,
        })
        .collect();
    assert_eq!(removes.len(), MAX_QUEUE / MAX_ENQUEUE);
    assert!(removes.iter().all(|n| *n == MAX_ENQUEUE));
    feed(&mut m, &out);
    assert_eq!(m.model(), Some(s.model()));
    assert_eq!(s.model().current, None);
}
