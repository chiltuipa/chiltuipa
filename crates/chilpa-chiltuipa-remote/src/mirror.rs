//! The copy of the player's state that a window keeps: one snapshot, then the changes after it.
//!
//! A [`Mirror`] takes [`Update`]s in the order they came. It is strict: a change whose `seq` is
//! not exactly the next one (a gap: a frame was lost; a repeat: a frame came twice), or one that
//! does not fit what it holds, is an error, and from then on it takes nothing but a new
//! snapshot ([`Mirror::needs_snapshot`]). It never guesses and never half-applies a change: an
//! error leaves the model as it was. The window then asks for a snapshot (a slow client's queue
//! is also dropped and replaced by one, see the design) and keeps drawing the last good model
//! until the new one is complete.
//!
//! A snapshot is cut at a `seq` between two operations. The changes that follow it start at
//! `seq + 1`. A snapshot may be replaced by a newer one at any moment, also half-way.

use std::collections::HashSet;
use std::sync::Arc;

use crate::state::{
    notice_ok, now_playing_ok, servers_ok, transport_ok, Change, Event, ItemId, Model, NowPlaying, QueueItem,
    Repeat, ServerSetup, ServerState, Sound, Transport, MAX_CHUNK, MAX_ENQUEUE, MAX_QUEUE,
};

/// The head of a snapshot: everything but the queue entries, which come in chunks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotBegin {
    pub run: u64,
    /// The `seq` the snapshot was cut at; the first change after it is `seq + 1`.
    pub seq: u64,
    pub now_playing: Option<NowPlaying>,
    pub transport: Transport,
    pub volume: u8,
    pub shuffle: bool,
    pub stop_after: bool,
    pub repeat: Repeat,
    pub library_rev: u64,
    pub current: Option<ItemId>,
    /// How many entries the chunks add up to.
    pub queue_len: usize,
    pub sound: Sound,
    pub server_setup: Box<ServerSetup>,
    pub servers: Vec<ServerState>,
}

/// What a client receives about the state, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Update {
    Begin(SnapshotBegin),
    Chunk(Vec<QueueItem>),
    End,
    Change(Event),
}

/// What is wrong with a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotFault {
    /// More than [`MAX_QUEUE`] entries, or a chunk of more than [`MAX_CHUNK`].
    TooLarge,
    /// A chunk or the end without a begin.
    NoBegin,
    /// A change in the middle of a snapshot.
    ChangeInside,
    /// An id twice.
    DuplicateItem,
    /// More entries than the begin said, or fewer at the end.
    WrongLength,
    /// The current entry, or the volume, is not possible.
    Invalid,
}

/// What is wrong with a change that did not fit what the mirror holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeFault {
    /// It names an id that is not in the queue.
    UnknownItem,
    /// It adds an id that is already there, or names one twice.
    DuplicateItem,
    /// The queue would pass [`MAX_QUEUE`].
    TooLarge,
    /// A value that cannot be (volume over 100, an entry moved after itself).
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirrorError {
    /// A change came before any snapshot, or after an error and before the next snapshot.
    NoSnapshot,
    /// `got` came where `expected` was due: at least one change is missing.
    Gap {
        expected: u64,
        got: u64,
    },
    /// `seq` was already applied (or is older): a frame came twice.
    Duplicate {
        seq: u64,
    },
    Snapshot(SnapshotFault),
    Change(ChangeFault),
}

struct Loading {
    head: SnapshotBegin,
    items: Vec<QueueItem>,
    ids: HashSet<ItemId>,
}

/// A window's copy of the player's state.
pub struct Mirror {
    live: Option<Model>,
    loading: Option<Loading>,
    lost: bool,
}

impl Default for Mirror {
    fn default() -> Self {
        Mirror::new()
    }
}

impl Mirror {
    pub fn new() -> Mirror {
        Mirror {
            live: None,
            loading: None,
            lost: true,
        }
    }

    /// The last complete model: while a new snapshot is coming (or after an error) it is the
    /// previous one, to go on drawing; `None` before the first snapshot is complete.
    pub fn model(&self) -> Option<&Model> {
        self.live.as_ref()
    }

    /// True before the first snapshot and after any error: ask the player for one. Changes are
    /// refused until a snapshot begins.
    pub fn needs_snapshot(&self) -> bool {
        self.lost
    }

    /// True while the chunks of a snapshot are coming in.
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    /// The `seq` the next change must have, when the mirror is in step.
    pub fn next_seq(&self) -> Option<u64> {
        if self.lost || self.loading.is_some() {
            return None;
        }
        self.live.as_ref().map(|m| m.seq + 1)
    }

    /// Takes the next update. On an error the model is as it was and the mirror needs a snapshot.
    pub fn apply(&mut self, update: Update) -> Result<(), MirrorError> {
        let r = self.apply_inner(update);
        if r.is_err() {
            self.lost = true;
            self.loading = None;
        }
        r
    }

    fn apply_inner(&mut self, update: Update) -> Result<(), MirrorError> {
        match update {
            Update::Begin(head) => {
                // A new snapshot always replaces what was coming, and a lost mirror takes it.
                if head.queue_len > MAX_QUEUE {
                    return Err(MirrorError::Snapshot(SnapshotFault::TooLarge));
                }
                // `seq + 1` must exist, and the values must be ones a player can send.
                if head.volume > 100
                    || head.seq == u64::MAX
                    || !transport_ok(&head.transport)
                    || !head.sound.ok()
                    || !head.server_setup.ok()
                    || !servers_ok(&head.servers)
                    || head
                        .now_playing
                        .as_ref()
                        .is_some_and(|n| !now_playing_ok(n))
                {
                    return Err(MirrorError::Snapshot(SnapshotFault::Invalid));
                }
                self.loading = Some(Loading {
                    items: Vec::with_capacity(head.queue_len.min(MAX_CHUNK)),
                    ids: HashSet::new(),
                    head,
                });
                Ok(())
            }
            Update::Chunk(items) => {
                let l = self
                    .loading
                    .as_mut()
                    .ok_or(MirrorError::Snapshot(SnapshotFault::NoBegin))?;
                if items.len() > MAX_CHUNK {
                    return Err(MirrorError::Snapshot(SnapshotFault::TooLarge));
                }
                if l.items.len() + items.len() > l.head.queue_len {
                    return Err(MirrorError::Snapshot(SnapshotFault::WrongLength));
                }
                for it in &items {
                    if !l.ids.insert(it.id) {
                        return Err(MirrorError::Snapshot(SnapshotFault::DuplicateItem));
                    }
                }
                l.items.extend(items);
                Ok(())
            }
            Update::End => {
                let l = self
                    .loading
                    .take()
                    .ok_or(MirrorError::Snapshot(SnapshotFault::NoBegin))?;
                if l.items.len() != l.head.queue_len {
                    return Err(MirrorError::Snapshot(SnapshotFault::WrongLength));
                }
                if l.head.current.is_some_and(|c| !l.ids.contains(&c)) {
                    return Err(MirrorError::Snapshot(SnapshotFault::Invalid));
                }
                let h = l.head;
                self.live = Some(Model {
                    run: h.run,
                    seq: h.seq,
                    now_playing: h.now_playing,
                    transport: h.transport,
                    volume: h.volume,
                    shuffle: h.shuffle,
                    stop_after: h.stop_after,
                    repeat: h.repeat,
                    library_rev: h.library_rev,
                    queue: std::sync::Arc::new(l.items),
                    current: h.current,
                    sound: h.sound,
                    server_setup: *h.server_setup,
                    servers: h.servers,
                });
                self.lost = false;
                Ok(())
            }
            Update::Change(ev) => {
                if self.loading.is_some() {
                    return Err(MirrorError::Snapshot(SnapshotFault::ChangeInside));
                }
                let model = match (&mut self.live, self.lost) {
                    (Some(m), false) => m,
                    _ => return Err(MirrorError::NoSnapshot),
                };
                let expected = model
                    .seq
                    .checked_add(1)
                    .ok_or(MirrorError::Snapshot(SnapshotFault::Invalid))?;
                if ev.seq < expected {
                    return Err(MirrorError::Duplicate { seq: ev.seq });
                }
                if ev.seq > expected {
                    return Err(MirrorError::Gap {
                        expected,
                        got: ev.seq,
                    });
                }
                // A change that does not fit is refused before anything is touched.
                apply_change(model, &ev.change).map_err(MirrorError::Change)?;
                model.seq = ev.seq;
                Ok(())
            }
        }
    }
}

/// Applies one change to a model, or says why it does not fit and leaves the model untouched.
/// (`seq` is the caller's.)
pub(crate) fn apply_change(m: &mut Model, change: &Change) -> Result<(), ChangeFault> {
    match change {
        Change::NowPlaying(np) => {
            if np.as_ref().is_some_and(|n| !now_playing_ok(n)) {
                return Err(ChangeFault::Invalid);
            }
            m.now_playing = np.clone();
        }
        Change::Transport(t) => {
            if !transport_ok(t) {
                return Err(ChangeFault::Invalid);
            }
            m.transport = *t;
        }
        Change::Volume(v) => {
            if *v > 100 {
                return Err(ChangeFault::Invalid);
            }
            m.volume = *v;
        }
        Change::Sound(s) => {
            if !s.ok() {
                return Err(ChangeFault::Invalid);
            }
            m.sound = s.clone();
        }
        Change::ServerSetup(s) => {
            if !s.ok() {
                return Err(ChangeFault::Invalid);
            }
            m.server_setup = s.clone();
        }
        Change::Servers(s) => {
            if !servers_ok(s) {
                return Err(ChangeFault::Invalid);
            }
            m.servers = s.clone();
        }
        // Its `seq` counted in the caller; nothing else happens.
        Change::Unknown => {}
        Change::Shuffle(on) => m.shuffle = *on,
        Change::StopAfter(on) => m.stop_after = *on,
        Change::Repeat(r) => m.repeat = *r,
        Change::LibraryChanged { rev } => m.library_rev = *rev,
        Change::Notice { code, args } => {
            if !notice_ok(code, args) {
                return Err(ChangeFault::Invalid);
            }
        }
        Change::QueueCurrent { id } => {
            if let Some(id) = id {
                m.index_of(*id).ok_or(ChangeFault::UnknownItem)?;
            }
            m.current = *id;
        }
        Change::QueueInsert { after, items } => {
            let pos = match after {
                None => 0,
                Some(a) => m.index_of(*a).ok_or(ChangeFault::UnknownItem)? + 1,
            };
            if items.len() > MAX_ENQUEUE || m.queue.len() + items.len() > MAX_QUEUE {
                return Err(ChangeFault::TooLarge);
            }
            let mut seen: HashSet<ItemId> = m.queue.iter().map(|q| q.id).collect();
            if items.iter().any(|it| !seen.insert(it.id)) {
                return Err(ChangeFault::DuplicateItem);
            }
            Arc::make_mut(&mut m.queue).splice(pos..pos, items.iter().cloned());
        }
        Change::QueueRemove { ids } => {
            if ids.len() > MAX_ENQUEUE {
                return Err(ChangeFault::TooLarge);
            }
            let mut gone: HashSet<ItemId> = HashSet::new();
            let have: HashSet<ItemId> = m.queue.iter().map(|q| q.id).collect();
            for id in ids {
                if !have.contains(id) {
                    return Err(ChangeFault::UnknownItem);
                }
                if !gone.insert(*id) {
                    return Err(ChangeFault::DuplicateItem);
                }
            }
            Arc::make_mut(&mut m.queue).retain(|q| !gone.contains(&q.id));
            // Never a current entry that is not in the queue: a `QueueCurrent` follows.
            if m.current.is_some_and(|c| gone.contains(&c)) {
                m.current = None;
            }
        }
        Change::QueueMove { id, after } => {
            let from = m.index_of(*id).ok_or(ChangeFault::UnknownItem)?;
            if *after == Some(*id) {
                return Err(ChangeFault::Invalid);
            }
            if let Some(a) = after {
                m.index_of(*a).ok_or(ChangeFault::UnknownItem)?;
            }
            let item = Arc::make_mut(&mut m.queue).remove(from);
            let to = match after {
                None => 0,
                Some(a) => m.index_of(*a).map_or(0, |i| i + 1),
            };
            Arc::make_mut(&mut m.queue).insert(to, item);
        }
    }
    Ok(())
}
