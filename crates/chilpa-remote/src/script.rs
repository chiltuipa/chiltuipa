//! Bytes into operations and into updates, with the checks of the model: used by the fuzz
//! targets (`fuzz/`) and replayed by `tests/model.rs` over seeds and generated inputs, so a
//! failure found by the fuzzer is a plain test input.
//!
//! Both functions return `Err(text)` when a promise of the model is broken; they never panic on
//! any input.

use std::collections::HashSet;

use crate::mirror::{Mirror, SnapshotBegin, Update};
use crate::state::{
    At, Change, CmdResult, Event, ItemId, Mode, Model, NowPlaying, Op, QueueItem, Repeat, Sound,
    State, Transport,
};

struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bytes<'_> {
    fn done(&self) -> bool {
        self.at >= self.data.len()
    }
    fn u8(&mut self) -> u8 {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        b
    }
    fn u16(&mut self) -> u16 {
        u16::from(self.u8()) << 8 | u16::from(self.u8())
    }
}

/// A queue id by selector: mostly one that is in the queue, sometimes one that never was or is
/// gone (that is the stale case).
fn pick(model: &Model, sel: u16) -> ItemId {
    if sel.is_multiple_of(5) || model.queue.is_empty() {
        ItemId(1_000_000 + u64::from(sel))
    } else {
        model.queue[usize::from(sel) % model.queue.len()].id
    }
}

fn op(by: &mut Bytes, model: &Model) -> Op {
    let kind = by.u8() % 16;
    let sel = by.u16();
    match kind {
        0..=2 => {
            let n = usize::from(by.u8() % 6) + usize::from(kind == 2) * 40;
            let tracks = (0..n).map(|i| u64::from(sel) + i as u64).collect();
            let at = match by.u8() % 3 {
                0 => At::Next,
                1 => At::Later,
                _ => At::After(pick(model, by.u16())),
            };
            Op::Enqueue { tracks, at }
        }
        3 => Op::Remove {
            ids: vec![pick(model, sel), pick(model, by.u16())],
        },
        4 => Op::Move {
            id: pick(model, sel),
            after: if by.u8().is_multiple_of(4) {
                None
            } else {
                Some(pick(model, by.u16()))
            },
        },
        5 => Op::Clear,
        6 => Op::PlayFrom {
            id: pick(model, sel),
        },
        7 => Op::Next {
            from: model
                .current
                .filter(|_| !by.u8().is_multiple_of(4))
                .unwrap_or_else(|| pick(model, sel)),
        },
        8 => Op::Previous {
            from: model
                .current
                .filter(|_| !by.u8().is_multiple_of(4))
                .unwrap_or_else(|| pick(model, sel)),
        },
        9 => Op::Play {
            position_ms: u64::from(sel),
        },
        10 => Op::Pause {
            position_ms: u64::from(sel),
        },
        11 => Op::Stop,
        12 => Op::Seek {
            item: model
                .current
                .filter(|_| !by.u8().is_multiple_of(4))
                .unwrap_or_else(|| pick(model, sel)),
            to_ms: u64::from(by.u16()),
        },
        13 => Op::SetVolume((sel % 120) as u8),
        14 => Op::Metadata(if sel.is_multiple_of(3) {
            None
        } else {
            Some(NowPlaying {
                item: pick(model, sel),
                title: format!("t{sel}"),
                artist: String::new(),
                album: String::new(),
                duration_ms: u64::from(sel),
            })
        }),
        _ => {
            if sel.is_multiple_of(3) {
                Op::Sound(Sound {
                    muted: sel.is_multiple_of(2),
                    locked: if sel.is_multiple_of(5) {
                        "why".into()
                    } else {
                        String::new()
                    },
                    ..Sound::default()
                })
            } else if sel.is_multiple_of(2) {
                Op::LibraryChanged {
                    rev: u64::from(sel % 40),
                }
            } else {
                Op::Notice {
                    code: "n".into(),
                    args: vec![],
                }
            }
        }
    }
}

/// What must hold for any model at the end of an operation.
pub fn check_model(m: &Model) -> Result<(), String> {
    let ids: HashSet<ItemId> = m.queue.iter().map(|q| q.id).collect();
    if ids.len() != m.queue.len() {
        return Err("an id twice in the queue".into());
    }
    if m.current.is_some_and(|c| !ids.contains(&c)) {
        return Err("the current entry is not in the queue".into());
    }
    if m.volume > 100 {
        return Err("volume over 100".into());
    }
    Ok(())
}

fn feed(mirror: &mut Mirror, snap: &crate::state::Snapshot, chunk: usize) -> Result<(), String> {
    for u in snap.updates(chunk) {
        mirror
            .apply(u)
            .map_err(|e| format!("snapshot refused: {e:?}"))?;
    }
    Ok(())
}

/// Reads `data` as a run of operations (and snapshot points) against a [`State`]. Checks that
/// a refusal changes nothing, that the `seq` of the events counts up by one, that ids are never
/// reused, that the model stays possible, and that every mirror, started from a snapshot taken
/// at some point and given the changes after it, ends equal to the state.
pub fn run_ops(data: &[u8]) -> Result<(), String> {
    let mut by = Bytes { data, at: 0 };
    let mut state = State::new(u64::from(by.u8()));
    let mut mirrors: Vec<Mirror> = Vec::new();
    // The one that follows from the first snapshot, taken before anything happened.
    let mut first = Mirror::new();
    feed(&mut first, &state.snapshot(), 1)?;
    mirrors.push(first);
    let mut highest_id = 0u64;
    let mut ops = 0;
    while !by.done() && ops < 400 {
        ops += 1;
        let o = op(&mut by, state.model());
        let before = state.model().clone();
        let out = state.apply(o);
        let after = state.model();
        check_model(after)?;
        if out.result != CmdResult::Ok && (&before != after || !out.events.is_empty()) {
            return Err(format!(
                "a refused operation changed something: {:?}",
                out.result
            ));
        }
        let mut seq = before.seq;
        for ev in &out.events {
            seq += 1;
            if ev.seq != seq {
                return Err("seq is not counted up by one".into());
            }
            if let Change::QueueInsert { items, .. } = &ev.change {
                for it in items {
                    if it.id.0 <= highest_id {
                        return Err("an id was used again".into());
                    }
                    highest_id = it.id.0;
                }
            }
            for m in &mut mirrors {
                m.apply(Update::Change(ev.clone()))
                    .map_err(|e| format!("mirror refused {ev:?}: {e:?}"))?;
            }
        }
        if seq != after.seq {
            return Err("the model seq is not that of the last event".into());
        }
        // A snapshot point: a new mirror from here, chunks of the size the next byte says.
        if by.u8().is_multiple_of(8) {
            let mut m = Mirror::new();
            let chunk = usize::from(by.u8() % 70) + 1;
            feed(&mut m, &state.snapshot(), chunk)?;
            mirrors.push(m);
        }
    }
    for (i, m) in mirrors.iter().enumerate() {
        if m.model() != Some(state.model()) {
            return Err(format!("mirror {i} differs from the state"));
        }
    }
    Ok(())
}

fn item(by: &mut Bytes) -> QueueItem {
    QueueItem {
        id: ItemId(u64::from(by.u8() % 24)),
        track: u64::from(by.u8()),
        text: None,
    }
}

fn opt_id(by: &mut Bytes) -> Option<ItemId> {
    let b = by.u8();
    if b.is_multiple_of(6) {
        None
    } else {
        Some(ItemId(u64::from(b % 24)))
    }
}

/// Reads `data` as a run of arbitrary updates (many of them wrong) into a [`Mirror`]. Checks
/// that it never panics, that an error leaves it needing a snapshot, that it then takes no
/// change, and that whenever it holds a model, that model is possible.
pub fn run_updates(data: &[u8]) -> Result<(), String> {
    let mut by = Bytes { data, at: 0 };
    let mut mirror = Mirror::new();
    let mut n = 0;
    while !by.done() && n < 400 {
        n += 1;
        let seq_hint = mirror.model().map_or(0, |m| m.seq);
        let u = match by.u8() % 14 {
            0 => Update::Begin(SnapshotBegin {
                run: u64::from(by.u8()),
                seq: u64::from(by.u8() % 8),
                now_playing: None,
                transport: Transport {
                    mode: Mode::Paused,
                    position_ms: u64::from(by.u16()),
                    rate_milli: u32::from(by.u8()) * 10,
                },
                volume: by.u8() % 120,
                shuffle: by.u8().is_multiple_of(2),
                repeat: [Repeat::Off, Repeat::All, Repeat::One][usize::from(by.u8() % 3)],
                library_rev: 0,
                current: opt_id(&mut by),
                queue_len: usize::from(by.u8() % 6),
                sound: Sound {
                    muted: by.u8().is_multiple_of(2),
                    ..Sound::default()
                },
            }),
            1 | 2 => Update::Chunk((0..by.u8() % 4).map(|_| item(&mut by)).collect()),
            3 => Update::End,
            k => {
                // Mostly the right next seq, sometimes not.
                let seq = match by.u8() % 5 {
                    0 => seq_hint,
                    1 => seq_hint + 2,
                    _ => seq_hint + 1,
                };
                let change = match k {
                    4 => Change::QueueInsert {
                        after: opt_id(&mut by),
                        items: (0..by.u8() % 3).map(|_| item(&mut by)).collect(),
                    },
                    5 => Change::QueueRemove {
                        ids: (0..by.u8() % 3)
                            .map(|_| ItemId(u64::from(by.u8() % 24)))
                            .collect(),
                    },
                    6 => Change::QueueMove {
                        id: ItemId(u64::from(by.u8() % 24)),
                        after: opt_id(&mut by),
                    },
                    7 => Change::QueueCurrent {
                        id: opt_id(&mut by),
                    },
                    8 => match by.u8() % 5 {
                        0 => Change::Shuffle(by.u8().is_multiple_of(2)),
                        1 => Change::Repeat(
                            [Repeat::Off, Repeat::All, Repeat::One][usize::from(by.u8() % 3)],
                        ),
                        2 => Change::Sound(Sound {
                            muted: by.u8().is_multiple_of(2),
                            trouble: "x".repeat(usize::from(by.u8() % 4)),
                            ..Sound::default()
                        }),
                        3 => Change::Unknown,
                        _ => Change::Volume(by.u8() % 130),
                    },
                    9 => Change::Transport(Transport {
                        mode: Mode::Playing,
                        position_ms: 0,
                        rate_milli: u32::from(by.u8() % 3) * 500,
                    }),
                    10 => Change::LibraryChanged {
                        rev: u64::from(by.u8()),
                    },
                    11 => Change::NowPlaying(None),
                    _ => Change::Notice {
                        code: String::new(),
                        args: vec![],
                    },
                };
                Update::Change(Event { seq, change })
            }
        };
        let was_lost = mirror.needs_snapshot();
        let is_change = matches!(u, Update::Change(_));
        let r = mirror.apply(u);
        if r.is_err() && !mirror.needs_snapshot() {
            return Err("an error did not leave the mirror needing a snapshot".into());
        }
        if was_lost && is_change && r.is_ok() {
            return Err("a lost mirror took a change".into());
        }
        if let Some(m) = mirror.model() {
            if !mirror.is_loading() && !mirror.needs_snapshot() {
                // `current` is always an entry of the queue.
                let ids: HashSet<ItemId> = m.queue.iter().map(|q| q.id).collect();
                if ids.len() != m.queue.len() {
                    return Err("an id twice in the mirror's queue".into());
                }
                if m.current.is_some_and(|c| !ids.contains(&c)) {
                    return Err("the mirror's current entry is not in its queue".into());
                }
            }
        }
    }
    Ok(())
}
