//! `State::observe`: a mirror fed a snapshot plus the changes equals what was observed, for any
//! run of observations, `seq` has no gap, entries that stay keep their ids, and ordinary playing
//! gives no change.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chilpa_chiltuipa_remote::convert::{update_from_wire, SnapshotMessages};
use chilpa_chiltuipa_remote::mirror::{Mirror, Update};
use chilpa_chiltuipa_remote::observe::{Observed, ObservedItem, ObservedText};
use chilpa_chiltuipa_remote::state::{Change, Mode, Repeat, State};
use proptest::prelude::*;

fn observed(queue: &[ObservedItem], current: Option<usize>, mode: Mode, position_ms: u64) -> Observed {
    Observed {
        queue: queue.to_vec(),
        current,
        mode,
        position_ms,
        rate_milli: 1000,
        volume: 80,
        shuffle: false,
        stop_after: false,
        repeat: chilpa_chiltuipa_remote::state::Repeat::Off,
        now_playing: current.map(|i| ObservedText { title: format!("t{}", queue[i].track), artist: "a".into(), album: "b".into(), duration_ms: 1000 }),
        texts: Default::default(),
        sound: Default::default(),
        server_setup: Default::default(),
        servers: Default::default(),
    }
}

fn item(track: u64, key: u64) -> ObservedItem {
    ObservedItem { track, key: Some(key) }
}

/// A mirror that starts from a snapshot of `s` through the wire.
fn start(s: &State) -> Mirror {
    let mut m = Mirror::new();
    for msg in SnapshotMessages::new(Arc::new(s.snapshot())) {
        m.apply(update_from_wire(&msg, 1).unwrap().unwrap()).unwrap();
    }
    m
}

fn feed(m: &mut Mirror, events: Vec<chilpa_chiltuipa_remote::state::Event>) {
    for e in events {
        m.apply(Update::Change(e)).unwrap();
    }
}

#[test]
fn a_new_queue_is_one_insert_and_the_first_track_is_current() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q: Vec<_> = (0..5).map(|i| item(10 + i, i)).collect();
    let ev = s.observe(&observed(&q, Some(0), Mode::Playing, 0), t);
    assert!(matches!(ev[0].change, Change::QueueInsert { .. }));
    assert_eq!(s.model().queue.len(), 5);
    assert_eq!(s.model().seq, ev.len() as u64);
}

#[test]
fn an_advance_is_current_and_now_playing_not_a_new_queue() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q: Vec<_> = (0..5).map(|i| item(10 + i, i)).collect();
    s.observe(&observed(&q, Some(0), Mode::Playing, 0), t);
    let ids: Vec<_> = s.model().queue.iter().map(|x| x.id).collect();
    let ev = s.observe(&observed(&q, Some(1), Mode::Playing, 0), t + Duration::from_millis(250));
    assert!(ev.iter().all(|e| matches!(e.change, Change::QueueCurrent { .. } | Change::NowPlaying(_) | Change::Transport(_))), "{ev:?}");
    assert!(ev.iter().any(|e| matches!(e.change, Change::QueueCurrent { id: Some(i) } if i == ids[1])));
    assert!(ev.iter().any(|e| matches!(e.change, Change::NowPlaying(Some(_)))));
    assert_eq!(s.model().queue.iter().map(|x| x.id).collect::<Vec<_>>(), ids);
}

#[test]
fn ordinary_playing_is_no_change_and_a_jump_is() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q = [item(1, 1)];
    s.observe(&observed(&q, Some(0), Mode::Playing, 0), t);
    for k in 1..=20u64 {
        let ev = s.observe(&observed(&q, Some(0), Mode::Playing, k * 250), t + Duration::from_millis(k * 250));
        assert!(ev.is_empty(), "k={k}: {ev:?}");
    }
    // The same minute, but the player is 5 s ahead of where it should be: a seek.
    let ev = s.observe(&observed(&q, Some(0), Mode::Playing, 10_000), t + Duration::from_millis(5000));
    assert!(matches!(ev.as_slice(), [e] if matches!(e.change, Change::Transport(_))));
    // Paused: the position does not move, and a small drift is no change.
    s.observe(&observed(&q, Some(0), Mode::Paused, 10_000), t + Duration::from_secs(6));
    assert!(s.observe(&observed(&q, Some(0), Mode::Paused, 10_400), t + Duration::from_secs(60)).is_empty());
}

#[test]
fn a_shuffle_keeps_every_id_and_equal_tracks_are_told_apart_by_key() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q = vec![item(7, 1), item(7, 2), item(8, 3), item(7, 4)];
    s.observe(&observed(&q, Some(0), Mode::Playing, 0), t);
    let by_key: HashMap<u64, _> = q.iter().zip(s.model().queue.iter()).map(|(o, m)| (o.key.unwrap(), m.id)).collect();
    let shuffled = vec![q[3], q[0], q[2], q[1]];
    let ev = s.observe(&observed(&shuffled, Some(2), Mode::Playing, 0), t);
    assert!(ev.iter().all(|e| !matches!(e.change, Change::QueueInsert { .. } | Change::QueueRemove { .. })));
    for (o, m) in shuffled.iter().zip(s.model().queue.iter()) {
        assert_eq!(by_key[&o.key.unwrap()], m.id);
    }
}

#[test]
fn one_moved_entry_is_one_move() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q: Vec<_> = (0..50).map(|i| item(i, i)).collect();
    s.observe(&observed(&q, None, Mode::Stopped, 0), t);
    let mut r = q.clone();
    let first = r.remove(0);
    r.push(first);
    let ev = s.observe(&observed(&r, None, Mode::Stopped, 0), t);
    assert_eq!(ev.len(), 1, "{ev:?}");
}

#[test]
fn values_past_the_limits_are_cut_and_never_refused() {
    let mut s = State::new(1);
    let t = Instant::now();
    let mut o = observed(&[item(1, 1)], Some(0), Mode::Playing, u64::MAX);
    o.volume = 250;
    o.rate_milli = 0;
    o.now_playing = Some(ObservedText { title: "x".repeat(10_000), artist: String::new(), album: String::new(), duration_ms: u64::MAX });
    let ev = s.observe(&o, t);
    let mut m = Mirror::new();
    let snap = State::new(1);
    for msg in SnapshotMessages::new(Arc::new(snap.snapshot())) {
        m.apply(update_from_wire(&msg, 1).unwrap().unwrap()).unwrap();
    }
    feed(&mut m, ev);
    assert_eq!(m.model(), Some(s.model()));
}

#[derive(Clone, Debug)]
enum Step {
    Shuffle(u32),
    Remove(u16, u8),
    Insert(u16, u8, u8),
    Advance,
    Jump(u16),
    SetCurrent(u16),
    Play,
    Pause,
    Stop,
    Volume(u8),
    Flags(bool, u8),
    Tick(u16),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        any::<u32>().prop_map(Step::Shuffle),
        (any::<u16>(), 1..4u8).prop_map(|(a, b)| Step::Remove(a, b)),
        (any::<u16>(), 1..4u8, 0..4u8).prop_map(|(a, b, c)| Step::Insert(a, b, c)),
        Just(Step::Advance),
        any::<u16>().prop_map(Step::Jump),
        any::<u16>().prop_map(Step::SetCurrent),
        Just(Step::Play),
        Just(Step::Pause),
        Just(Step::Stop),
        any::<u8>().prop_map(Step::Volume),
        (any::<bool>(), 0..3u8).prop_map(|(a, b)| Step::Flags(a, b)),
        (0..2000u16).prop_map(Step::Tick),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 8 } else { 200 }))]

    /// With keys or without: a mirror ends equal, `seq` is gapless, and with keys an entry that
    /// is in two observations in a row has the same id in both.
    #[test]
    fn a_mirror_equals_what_was_observed(steps in proptest::collection::vec(step(), 1..(if cfg!(miri) { 12 } else { 40 })), keyed in any::<bool>(), start_len in 0..12usize) {
        let mut next_key = 0u64;
        let mut fresh = |track: u64| { next_key += 1; ObservedItem { track, key: keyed.then_some(next_key) } };
        let mut q: Vec<ObservedItem> = (0..start_len).map(|i| fresh((i % 5) as u64)).collect();
        let mut cur = if q.is_empty() { None } else { Some(0usize) };
        let mut mode = Mode::Stopped;
        let mut pos = 0u64;
        let mut vol = 50u8;
        let mut shuf = false;
        let mut rep = Repeat::Off;
        let t0 = Instant::now();
        let mut now = t0;
        let mut s = State::new(1);
        let mut mirror = start(&s);
        let mut ids: HashMap<u64, u64> = HashMap::new();
        let mut anchor_at = now;
        for st in steps {
            match st {
                Step::Shuffle(seed) => {
                    let cur_key = cur.map(|i| q[i]);
                    let mut k = seed;
                    let mut order: Vec<(u32, ObservedItem)> = q.iter().map(|it| { k = k.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (k, *it) }).collect();
                    order.sort_by_key(|(k, _)| *k);
                    q = order.into_iter().map(|(_, it)| it).collect();
                    cur = cur_key.and_then(|c| q.iter().position(|x| *x == c));
                }
                Step::Remove(at, n) => {
                    for _ in 0..n {
                        if q.is_empty() { break; }
                        let i = at as usize % q.len();
                        q.remove(i);
                        cur = match cur { Some(c) if c == i => None, Some(c) if c > i => Some(c - 1), c => c };
                    }
                }
                Step::Insert(at, n, track) => {
                    let i = at as usize % (q.len() + 1);
                    for k in 0..n {
                        let it = fresh(u64::from(track % 3 + u64::from(k) as u8));
                        q.insert(i + k as usize, it);
                    }
                    if let Some(c) = cur { if c >= i { cur = Some(c + n as usize); } }
                }
                Step::Advance => { cur = match cur { Some(c) if c + 1 < q.len() => Some(c + 1), _ => None }; pos = 0; }
                Step::Jump(p) => pos = u64::from(p) * 7,
                Step::SetCurrent(c) => cur = if q.is_empty() { None } else { Some(c as usize % q.len()) },
                Step::Play => mode = Mode::Playing,
                Step::Pause => mode = Mode::Paused,
                Step::Stop => { mode = Mode::Stopped; pos = 0; }
                Step::Volume(v) => vol = v % 101,
                Step::Flags(a, b) => { shuf = a; rep = [Repeat::Off, Repeat::All, Repeat::One][usize::from(b)]; }
                Step::Tick(ms) => { now += Duration::from_millis(u64::from(ms)); if mode == Mode::Playing { pos += u64::from(ms); } }
            }
            let mut o = observed(&q, cur, mode, pos);
            o.volume = vol;
            o.shuffle = shuf;
            o.repeat = rep;
            let ev = s.observe(&o, now);
            // seq has no gap.
            let before = s.model().seq - ev.len() as u64;
            for (k, e) in ev.iter().enumerate() { prop_assert_eq!(e.seq, before + 1 + k as u64); }
            if ev.iter().any(|e| matches!(e.change, Change::Transport(_))) { anchor_at = now; }
            feed(&mut mirror, ev);
            let m = mirror.model().unwrap();
            prop_assert_eq!(Some(m), Some(s.model()));
            // The model is what was observed.
            prop_assert_eq!(m.queue.iter().map(|x| x.track).collect::<Vec<_>>(), q.iter().map(|x| x.track).collect::<Vec<_>>());
            prop_assert_eq!(m.current.map(|c| m.index_of(c).unwrap()), cur);
            prop_assert_eq!(m.transport.mode, mode);
            prop_assert_eq!(m.volume, vol);
            prop_assert_eq!((m.shuffle, m.repeat), (shuf, rep));
            prop_assert_eq!(m.now_playing.as_ref().map(|n| n.title.clone()), cur.map(|i| format!("t{}", q[i].track)));
            let expected = m.transport.position_ms + if mode == Mode::Playing { now.duration_since(anchor_at).as_millis() as u64 } else { 0 };
            prop_assert!(expected.abs_diff(pos) <= 1000, "anchor {} expected {} observed {}", m.transport.position_ms, expected, pos);
            if keyed {
                for (it, mi) in q.iter().zip(m.queue.iter()) {
                    let key = it.key.unwrap();
                    if let Some(old) = ids.get(&key) { prop_assert_eq!(*old, mi.id.0); }
                }
                ids = q.iter().zip(m.queue.iter()).map(|(it, mi)| (it.key.unwrap(), mi.id.0)).collect();
            }
        }
    }
}

fn ids(s: &State) -> Vec<u64> {
    s.model().queue.iter().map(|x| x.id.0).collect()
}

#[test]
fn removing_the_first_twin_keeps_the_id_of_the_second() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q = vec![item(7, 1), item(7, 2), item(8, 3)];
    s.observe(&observed(&q, None, Mode::Stopped, 0), t);
    let [a1, a2, b] = <[u64; 3]>::try_from(ids(&s)).unwrap();
    let ev = s.observe(&observed(&q[1..], None, Mode::Stopped, 0), t);
    assert_eq!(ids(&s), vec![a2, b]);
    assert!(matches!(&ev[..], [e] if e.change == Change::QueueRemove { ids: vec![chilpa_chiltuipa_remote::state::ItemId(a1)] }), "{ev:?}");
    // The first twin's id is gone for good, so a later Remove of it (the host answers Stale) cannot reach A2.
    assert!(s.model().index_of(chilpa_chiltuipa_remote::state::ItemId(a1)).is_none());
    assert!(s.model().index_of(chilpa_chiltuipa_remote::state::ItemId(a2)).is_some());
}

#[test]
fn a_move_and_a_shuffle_of_twins_keep_the_ids_by_key() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q = vec![item(7, 1), item(7, 2), item(8, 3), item(7, 4)];
    s.observe(&observed(&q, None, Mode::Stopped, 0), t);
    let id: HashMap<u64, u64> = q.iter().zip(ids(&s)).map(|(o, i)| (o.key.unwrap(), i)).collect();
    // Move the second twin to the end, then reverse.
    let moved = vec![q[0], q[2], q[3], q[1]];
    s.observe(&observed(&moved, None, Mode::Stopped, 0), t);
    assert_eq!(ids(&s), moved.iter().map(|o| id[&o.key.unwrap()]).collect::<Vec<_>>());
    let rev: Vec<_> = moved.iter().rev().copied().collect();
    s.observe(&observed(&rev, None, Mode::Stopped, 0), t);
    assert_eq!(ids(&s), rev.iter().map(|o| id[&o.key.unwrap()]).collect::<Vec<_>>());
}

#[test]
fn a_key_twice_in_one_observation_does_not_panic_and_the_model_matches() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q = vec![item(7, 1), item(7, 1), item(8, 3)];
    let mut m = start(&s);
    for _ in 0..3 {
        let ev = s.observe(&observed(&q, None, Mode::Stopped, 0), t);
        feed(&mut m, ev);
        assert_eq!(m.model().unwrap(), s.model());
        assert_eq!(s.model().queue.iter().map(|x| x.track).collect::<Vec<_>>(), vec![7, 7, 8]);
    }
    // And the doubled key can go away again.
    let ev = s.observe(&observed(&q[1..], None, Mode::Stopped, 0), t);
    feed(&mut m, ev);
    assert_eq!(m.model().unwrap(), s.model());
}

#[test]
fn without_keys_equal_tracks_are_paired_in_order() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q = vec![ObservedItem { track: 7, key: None }, ObservedItem { track: 7, key: None }, ObservedItem { track: 8, key: None }];
    s.observe(&observed(&q, None, Mode::Stopped, 0), t);
    let [a1, _a2, b] = <[u64; 3]>::try_from(ids(&s)).unwrap();
    s.observe(&observed(&q[1..], None, Mode::Stopped, 0), t);
    // Documented: without keys the survivor keeps the first twin's id.
    assert_eq!(ids(&s), vec![a1, b]);
}

#[test]
fn a_doubled_key_does_not_churn_the_queue_on_every_observation() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q = vec![item(7, 1), item(7, 1), item(8, 3)];
    s.observe(&observed(&q, None, Mode::Stopped, 0), t);
    let before = ids(&s);
    for _ in 0..3 {
        assert!(s.observe(&observed(&q, None, Mode::Stopped, 0), t).is_empty());
        assert_eq!(ids(&s), before);
    }
}

#[test]
fn a_key_that_now_stands_for_another_track_is_a_new_entry() {
    let mut s = State::new(1);
    let t = Instant::now();
    let mut m = start(&s);
    let ev = s.observe(&observed(&[item(7, 1), item(8, 2)], None, Mode::Stopped, 0), t);
    feed(&mut m, ev);
    let before = ids(&s);
    let ev = s.observe(&observed(&[item(9, 1), item(8, 2)], None, Mode::Stopped, 0), t);
    feed(&mut m, ev);
    assert_eq!(m.model().unwrap(), s.model());
    assert_eq!(s.model().queue.iter().map(|x| x.track).collect::<Vec<_>>(), vec![9, 8]);
    assert_ne!(ids(&s)[0], before[0]);
    assert_eq!(ids(&s)[1], before[1]);
}

#[test]
fn shuffle_and_repeat_are_one_change_each_and_only_when_they_differ() {
    let mut s = State::new(1);
    let t = Instant::now();
    let mut m = start(&s);
    let q = [item(1, 1)];
    let mut o = observed(&q, None, Mode::Stopped, 0);
    let ev = s.observe(&o, t);
    feed(&mut m, ev);
    o.shuffle = true;
    o.repeat = Repeat::One;
    let ev = s.observe(&o, t);
    assert_eq!(ev.iter().map(|e| e.change.clone()).collect::<Vec<_>>(), vec![Change::Shuffle(true), Change::Repeat(Repeat::One)]);
    feed(&mut m, ev);
    assert!(s.observe(&o, t).is_empty());
    assert_eq!((m.model().unwrap().shuffle, m.model().unwrap().repeat), (true, Repeat::One));
    // A window that joins now gets them in the snapshot, through the wire.
    let late = start(&s);
    assert_eq!((late.model().unwrap().shuffle, late.model().unwrap().repeat), (true, Repeat::One));
}

#[test]
fn an_entry_that_is_not_a_library_track_carries_its_text_through_changes_and_a_snapshot() {
    use chilpa_chiltuipa_remote::state::INTERNED_FROM;
    let mut s = State::new(1);
    let mut m = start(&s);
    let t = Instant::now();
    let loose = INTERNED_FROM + 3;
    let q = [item(7, 1), item(loose, 2)];
    let mut o = observed(&q, Some(0), Mode::Paused, 0);
    o.texts.insert(loose, ObservedText { title: "loose".into(), artist: "x".into(), album: String::new(), duration_ms: 42 });
    let ev = s.observe(&o, t);
    feed(&mut m, ev);
    let want = [None, Some("loose")];
    assert_eq!(s.model().queue.iter().map(|q| q.text.as_ref().map(|t| t.title.as_str())).collect::<Vec<_>>(), want);
    // The window that was there for the change and one that joins later see the same.
    assert_eq!(m.model(), Some(s.model()));
    assert_eq!(start(&s).model(), Some(s.model()));
}

// ---- the places a window that joins later sees, a shuffle of a large queue, the sound ----

#[test]
fn a_window_that_joins_later_is_told_where_the_track_is_now() {
    let mut s = State::new(1);
    let t = Instant::now();
    let q = [item(1, 1), item(2, 2)];
    let long = |mut o: Observed| { o.now_playing.as_mut().unwrap().duration_ms = 10_000; o };
    s.observe(&long(observed(&q, Some(0), Mode::Playing, 0)), t);
    // Playing along, no change: the model still holds the anchor at 0.
    assert!(s.observe(&long(observed(&q, Some(0), Mode::Playing, 700)), t + Duration::from_millis(700)).is_empty());
    let snap = Arc::new(s.snapshot());
    let begin = |at: Instant| match SnapshotMessages::at(Arc::clone(&snap), at).next() {
        Some(chilpa_chiltuipa_remote::Message::SnapshotBegin { transport, .. }) => transport.position_ms,
        other => panic!("{other:?}"),
    };
    let at = begin(t + Duration::from_millis(1500));
    assert!((1490..=1510).contains(&at), "{at}");
    // Never past the duration of 10 s.
    assert_eq!(begin(t + Duration::from_secs(60)), 10_000);
    // Paused: the anchor as it is.
    let mut p = State::new(2);
    p.observe(&observed(&q, Some(0), Mode::Paused, 400), t);
    let snap = Arc::new(p.snapshot());
    assert_eq!(match SnapshotMessages::at(snap, t + Duration::from_secs(5)).next() {
        Some(chilpa_chiltuipa_remote::Message::SnapshotBegin { transport, .. }) => transport.position_ms,
        other => panic!("{other:?}"),
    }, 400);
}

fn shuffled_of(n: u64) -> (Vec<ObservedItem>, Vec<ObservedItem>) {
    let q: Vec<_> = (0..n).map(|i| item(i + 1, i)).collect();
    // A fixed pseudo-random order (a multiplier coprime to n).
    let s: Vec<_> = (0..n).map(|i| q[((i * 7919 + 13) % n) as usize]).collect();
    (q, s)
}

#[test]
fn shuffling_fifty_thousand_entries_is_one_step_not_fifty_thousand_moves() {
    // Miri interprets every step: fewer entries there, and still more moves than `many` allows as single steps.
    let (n, many) = if cfg!(miri) { (100, 20) } else { (50_000, 200) };
    let (q, shuffled) = shuffled_of(n);
    let mut s = State::new(1);
    let t = Instant::now();
    s.observe(&observed(&q, Some(0), Mode::Stopped, 0), t);
    let seq = s.model().seq;
    let started = Instant::now();
    let changes = s.observe_or_whole(&observed(&shuffled, Some(0), Mode::Stopped, 0), t, many);
    assert!(cfg!(miri) || started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    assert!(changes.whole);
    // The queue is in the new order, the ids stayed with their entries, and seq went up once for the queue.
    let tracks: Vec<u64> = s.model().queue.iter().map(|m| m.track).collect();
    assert_eq!(tracks, shuffled.iter().map(|i| i.track).collect::<Vec<_>>());
    assert!(s.model().seq > seq && s.model().seq <= seq + 6);
    // A window that asks for a snapshot now gets the new order and then follows on.
    let mut m = start(&s);
    assert_eq!(m.model().unwrap().queue.iter().map(|m| m.track).collect::<Vec<_>>(), tracks);
    let after = s.observe_or_whole(&observed(&shuffled, Some(0), Mode::Stopped, 0), t, many);
    assert!(!after.whole && after.events.is_empty());
    feed(&mut m, after.events);
}

#[test]
fn a_few_moves_stay_events_and_many_events_are_whole() {
    let (n, limit, inserts) = if cfg!(miri) { (100, 20, 25) } else { (1000, 200, 250) };
    let (q, _) = shuffled_of(n);
    let mut s = State::new(1);
    let t = Instant::now();
    s.observe(&observed(&q, Some(0), Mode::Stopped, 0), t);
    let mut one = q.clone();
    let moved = one.remove(n as usize / 2);
    one.insert(3, moved);
    let c = s.observe_or_whole(&observed(&one, Some(0), Mode::Stopped, 0), t, limit);
    assert!(!c.whole);
    assert!(matches!(c.events.as_slice(), [e] if matches!(e.change, Change::QueueMove { .. })));
    // More than the limit of events in one observation: also whole (single inserts apart).
    let mut many = one.clone();
    for k in 0..inserts {
        many.insert((k as usize) * 3, item(10_000 + k, 10_000 + k));
    }
    let c = s.observe_or_whole(&observed(&many, Some(0), Mode::Stopped, 0), t, limit);
    assert!(c.whole);
    assert_eq!(s.model().queue.len() as u64, n + inserts);
}

#[test]
fn the_sound_is_a_change_cut_to_the_limit_and_a_mirror_follows() {
    use chilpa_chiltuipa_remote::state::Sound;
    let mut s = State::new(1);
    let t = Instant::now();
    let q = [item(1, 1)];
    s.observe(&observed(&q, Some(0), Mode::Stopped, 0), t);
    let mut m = start(&s);
    let mut o = observed(&q, Some(0), Mode::Stopped, 0);
    o.sound = Sound { muted: true, locked: "x".repeat(10_000), source: "FLAC".into(), ..Sound::default() };
    let ev = s.observe(&o, t);
    assert!(matches!(ev.as_slice(), [e] if matches!(e.change, Change::Sound(_))));
    assert_eq!(s.model().sound.locked.len(), chilpa_chiltuipa_remote::state::MAX_TEXT);
    feed(&mut m, ev);
    assert_eq!(m.model().unwrap(), s.model());
    // The same again: nothing.
    assert!(s.observe(&o, t).is_empty());
}

#[test]
fn publishing_after_a_volume_change_copies_no_queue() {
    let (q, _) = shuffled_of(if cfg!(miri) { 100 } else { 1000 });
    let mut s = State::new(1);
    let t = Instant::now();
    s.observe(&observed(&q, Some(0), Mode::Stopped, 0), t);
    let before = s.snapshot();
    let mut o = observed(&q, Some(0), Mode::Stopped, 0);
    o.volume = 20;
    s.observe(&o, t);
    assert!(Arc::ptr_eq(&before.model().queue, &s.model().queue));
}

// ---- long texts: every piece fits one frame ----

#[test]
fn five_thousand_entries_with_three_long_texts_arrive_as_changes_and_as_a_snapshot() {
    use chilpa_chiltuipa_remote::state::{INTERNED_FROM, MAX_TEXT};
    use chilpa_chiltuipa_remote::{encode_message, Message};
    let long = |c: char| c.to_string().repeat(MAX_TEXT);
    let mut s = State::new(1);
    let mut m = start(&s);
    // Seven entries of this size fill a piece; Miri, which interprets every step, gets two pieces.
    let n = if cfg!(miri) { 10 } else { 5000u64 };
    let q: Vec<ObservedItem> = (0..n).map(|i| item(INTERNED_FROM + i, i + 1)).collect();
    let mut o = observed(&q, None, Mode::Paused, 0);
    for it in &q {
        o.texts.insert(it.track, ObservedText { title: long('t'), artist: long('a'), album: long('b'), duration_ms: 1 });
    }
    let events = s.observe(&o, Instant::now());
    // The window that was there: every change encodes into one frame, and what arrives is the queue.
    let mut inserts = 0;
    for e in &events {
        let wire = chilpa_chiltuipa_remote::convert::event_to_wire(e, s.model()).unwrap();
        encode_message(&wire).unwrap_or_else(|why| panic!("a change does not fit one frame: {why:?}"));
        inserts += usize::from(matches!(e.change, Change::QueueInsert { .. }));
    }
    assert!(inserts > 1, "{n} entries of 12 KiB do not go in one piece");
    feed(&mut m, events);
    assert_eq!(m.model(), Some(s.model()));
    // A window that joins later: the same, through the snapshot.
    let mut late = Mirror::new();
    let mut chunks = 0;
    for msg in SnapshotMessages::new(Arc::new(s.snapshot())) {
        encode_message(&msg).unwrap_or_else(|why| panic!("a snapshot piece does not fit one frame: {why:?}"));
        chunks += usize::from(matches!(msg, Message::QueueChunk { .. }));
        late.apply(update_from_wire(&msg, 1).unwrap().unwrap()).unwrap();
    }
    assert!(chunks > 1);
    assert_eq!(late.model(), Some(s.model()));
    assert_eq!(late.model().unwrap().queue.len() as u64, n);
}

#[test]
fn server_setup_with_most_and_longest_escaped_choices_fits_one_frame() {
    use chilpa_chiltuipa_remote::state::{DjState, ServerSetup, Sound, MAX_SETUP_CHOICES, MAX_TEXT};
    use chilpa_chiltuipa_remote::{decode_message, encode_frame, Message};

    // Miri interprets every step: fewer and shorter texts there. That the longest fit is for the ordinary run.
    let (bytes, most) = if cfg!(miri) { (64, 20) } else { (MAX_TEXT, MAX_SETUP_CHOICES) };
    let escaped = "\x00\"\\\n".repeat(bytes / 4);
    let mut s = State::new(1);
    let t = Instant::now();
    let q = [item(1, 1)];
    let mut o = observed(&q, Some(0), Mode::Stopped, 0);
    o.now_playing = Some(ObservedText { title: escaped.clone(), artist: escaped.clone(), album: escaped.clone(), duration_ms: 1 });
    o.sound = Sound {
        muted: true,
        locked: escaped.clone(),
        source: escaped.clone(),
        output: escaped.clone(),
        route: escaped.clone(),
        status: escaped.clone(),
        summary: escaped.clone(),
        processing: escaped.clone(),
        trouble: escaped.clone(),
        output_id: escaped.clone(),
        live: true,
        station: escaped.clone().into(),
        station_name: escaped.clone().into(),
        station_said: escaped.clone().into(),
        dj: Box::new(DjState { on: true, preparing: true, title: escaped.clone(), artist: escaped.clone(), how: escaped.clone(), why: escaped.clone(), at_ms: Some(u64::MAX) }),
        ..Sound::default()
    };
    let mut choices = Vec::with_capacity(most + 1);
    choices.push(("oversized-id-".to_string() + &"x".repeat(MAX_TEXT), "Dropped".into(), "Detail".into()));
    for i in 0..most {
        choices.push((format!("id-{i:04}"), escaped.clone(), escaped.clone()));
    }
    o.server_setup = ServerSetup {
        step: "libraries".into(),
        error: escaped.clone(),
        busy: false,
        product: escaped.clone(),
        code: escaped.clone(),
        link: escaped.clone(),
        api_key: true,
        choices,
    };

    let events = s.observe(&o, t);
    let setup_ev = events.iter().find(|e| matches!(e.change, Change::ServerSetup(_))).expect("ServerSetup change");
    let Change::ServerSetup(setup) = &setup_ev.change else { unreachable!() };
    assert!(!setup.choices.iter().any(|(id, _, _)| id.starts_with("oversized-id-")), "choice with too-long id must be left out, not cut");
    assert!(!setup.choices.is_empty());

    let wire_change = chilpa_chiltuipa_remote::convert::event_to_wire(setup_ev, s.model()).unwrap();
    let change_frame = encode_frame(&wire_change).expect("Change::ServerSetup frame must fit");
    assert!(matches!(decode_message(&change_frame[4..]).unwrap(), Message::Change { .. }));

    let snap_begin = SnapshotMessages::at(Arc::new(s.snapshot()), t).next().expect("SnapshotBegin");
    let snap_frame = encode_frame(&snap_begin).expect("SnapshotBegin frame must fit");
    assert!(matches!(decode_message(&snap_frame[4..]).unwrap(), Message::SnapshotBegin { .. }));
}
