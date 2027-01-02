//! The conversion between the wire types (`message`) and the model types (`state`, `mirror`),
//! in one place, as the table in the README describes it.
//!
//! The wire carries what a window draws, the model what is needed to keep two states equal.
//! Going out ([`SnapshotMessages`], [`event_to_wire`]) is total except for a model that holds an
//! item twice or a now-playing entry that is not in the queue, which the state never produces.
//! Coming in ([`update_from_wire`], [`result_from_wire`]) refuses what the model cannot hold, with
//! an [`Invalid`] that names the field by a fixed word and no value.

use std::fmt;
use std::sync::Arc;

use crate::message as w;
use crate::mirror::{SnapshotBegin, Update};
use crate::state::{self as m, Event, ItemId, Mode, Model, NowPlaying, Snapshot};

/// A wire value the model cannot hold, or a model value the wire cannot name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invalid(pub &'static str);

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid {}", self.0)
    }
}

impl std::error::Error for Invalid {}

/// The wire's volume is in thousandths, the model's in percent (rounded to the nearest).
pub fn volume_from_wire(v: u16) -> Result<u8, Invalid> {
    if v > w::VOLUME_MAX {
        return Err(Invalid("volume"));
    }
    u8::try_from((u32::from(v) + 5) / 10).map_err(|_| Invalid("volume"))
}

pub fn repeat_to_wire(r: m::Repeat) -> w::RepeatMode {
    match r {
        m::Repeat::Off => w::RepeatMode::Off,
        m::Repeat::All => w::RepeatMode::All,
        m::Repeat::One => w::RepeatMode::One,
    }
}

/// `None` for a mode of a newer version.
pub fn repeat_from_wire(r: w::RepeatMode) -> Option<m::Repeat> {
    match r {
        w::RepeatMode::Off => Some(m::Repeat::Off),
        w::RepeatMode::All => Some(m::Repeat::All),
        w::RepeatMode::One => Some(m::Repeat::One),
        w::RepeatMode::Unknown => None,
    }
}

pub fn sound_to_wire(s: &m::Sound) -> w::Sound {
    w::Sound {
        muted: s.muted,
        locked: s.locked.clone(),
        source: s.source.clone(),
        output: s.output.clone(),
        route: s.route.clone(),
        status: s.status.clone(),
        summary: s.summary.clone(),
        processing: s.processing.clone(),
        trouble: s.trouble.clone(),
        output_id: s.output_id.clone(),
        live: s.live,
        station: s.station.to_string(),
        station_name: s.station_name.to_string(),
        station_public: s.station_public,
        station_title: s.station_title.to_string(),
        station_said: s.station_said.to_string(),
        cast: Box::new(cast_to_wire(&s.cast)),
        dj: Box::new(dj_to_wire(&s.dj)),
    }
}

fn dj_to_wire(d: &m::DjState) -> w::DjState {
    w::DjState { on: d.on, preparing: d.preparing, title: d.title.clone(), artist: d.artist.clone(), how: d.how.clone(), why: d.why.clone(), at_ms: d.at_ms }
}

fn dj_from_wire(d: &w::DjState) -> m::DjState {
    m::DjState { on: d.on, preparing: d.preparing, title: d.title.clone(), artist: d.artist.clone(), how: d.how.clone(), why: d.why.clone(), at_ms: d.at_ms }
}

pub fn sound_from_wire(s: &w::Sound) -> Result<m::Sound, Invalid> {
    let sound = m::Sound {
        muted: s.muted,
        locked: s.locked.clone(),
        source: s.source.clone(),
        output: s.output.clone(),
        route: s.route.clone(),
        status: s.status.clone(),
        summary: s.summary.clone(),
        processing: s.processing.clone(),
        trouble: s.trouble.clone(),
        output_id: s.output_id.clone(),
        live: s.live,
        station: s.station.as_str().into(),
        station_name: s.station_name.as_str().into(),
        station_public: s.station_public,
        station_title: s.station_title.as_str().into(),
        station_said: s.station_said.as_str().into(),
        cast: Box::new(cast_from_wire(&s.cast)),
        dj: Box::new(dj_from_wire(&s.dj)),
    };
    if sound.ok() { Ok(sound) } else { Err(Invalid("sound")) }
}

pub fn server_setup_to_wire(s: &m::ServerSetup) -> w::ServerSetup {
    w::ServerSetup {
        step: s.step.clone(),
        error: s.error.clone(),
        busy: s.busy,
        product: s.product.clone(),
        code: s.code.clone(),
        link: s.link.clone(),
        api_key: s.api_key,
        choices: s.choices.clone(),
    }
}

pub fn server_setup_from_wire(s: &w::ServerSetup) -> Result<m::ServerSetup, Invalid> {
    let setup = m::ServerSetup {
        step: s.step.clone(),
        error: s.error.clone(),
        busy: s.busy,
        product: s.product.clone(),
        code: s.code.clone(),
        link: s.link.clone(),
        api_key: s.api_key,
        choices: s.choices.clone(),
    };
    if setup.ok() { Ok(setup) } else { Err(Invalid("server_setup")) }
}

pub fn servers_to_wire(list: &[m::ServerState]) -> Vec<w::ServerState> {
    list.iter().map(|s| w::ServerState { id: s.id, syncing: s.syncing, reachable: s.reachable, state: s.state.clone() }).collect()
}

pub fn servers_from_wire(list: &[w::ServerState]) -> Result<Vec<m::ServerState>, Invalid> {
    let out: Vec<m::ServerState> = list.iter().map(|s| m::ServerState { id: s.id, syncing: s.syncing, reachable: s.reachable, state: s.state.clone() }).collect();
    if m::servers_ok(&out) { Ok(out) } else { Err(Invalid("servers")) }
}

fn cast_to_wire(c: &m::CastState) -> w::CastState {
    w::CastState {
        active: c.active,
        searching: c.searching,
        offline: c.offline,
        name: c.name.clone(),
        protocol: c.protocol.clone(),
        state: c.state.clone(),
        error: c.error.clone(),
        chosen_id: c.chosen_id.clone(),
        groups: c
            .groups
            .iter()
            .map(|g| w::CastGroup {
                label: g.label.clone(),
                caveat: g.caveat.clone(),
                speakers: g
                    .speakers
                    .iter()
                    .map(|sp| w::CastSpeaker { protocol: sp.protocol.clone(), id: sp.id.clone(), name: sp.name.clone(), detail: sp.detail.clone() })
                    .collect(),
            })
            .collect(),
    }
}

fn cast_from_wire(c: &w::CastState) -> m::CastState {
    m::CastState {
        active: c.active,
        searching: c.searching,
        offline: c.offline,
        name: c.name.clone(),
        protocol: c.protocol.clone(),
        state: c.state.clone(),
        error: c.error.clone(),
        chosen_id: c.chosen_id.clone(),
        groups: c
            .groups
            .iter()
            .map(|g| m::CastGroup {
                label: g.label.clone(),
                caveat: g.caveat.clone(),
                speakers: g
                    .speakers
                    .iter()
                    .map(|sp| m::CastSpeaker { protocol: sp.protocol.clone(), id: sp.id.clone(), name: sp.name.clone(), detail: sp.detail.clone() })
                    .collect(),
            })
            .collect(),
    }
}

pub fn volume_to_wire(v: u8) -> u16 {
    u16::from(v.min(100)) * 10
}

pub fn transport_from_wire(t: &w::Transport) -> Result<m::Transport, Invalid> {
    let mode = match (t.playing, t.paused) {
        (true, true) => return Err(Invalid("transport")),
        (true, false) => Mode::Playing,
        (false, true) => Mode::Paused,
        (false, false) => Mode::Stopped,
    };
    Ok(m::Transport { mode, position_ms: t.position_ms, rate_milli: t.rate_milli })
}

pub fn transport_to_wire(t: &m::Transport) -> w::Transport {
    w::Transport {
        playing: t.mode == Mode::Playing,
        paused: t.mode == Mode::Paused,
        position_ms: t.position_ms,
        rate_milli: t.rate_milli,
    }
}

fn track_from_wire(s: &str) -> Result<u64, Invalid> {
    s.parse().map_err(|_| Invalid("track"))
}

/// An entry of the queue as the wire carries it in a chunk: a library track has no text (a window
/// fetches it), an entry that is not one carries its own.
pub fn item_to_wire(q: &m::QueueItem) -> w::QueueItem {
    let mut item = w::QueueItem { id: q.id.0, track: q.track.to_string(), title: String::new(), artist: String::new(), album: String::new(), duration_ms: None };
    // An entry that is not a library track carries its text, so a window can show it.
    if let Some(t) = &q.text {
        (item.title, item.artist, item.album, item.duration_ms) = (t.title.clone(), t.artist.clone(), t.album.clone(), Some(t.duration_ms));
    }
    item
}

pub fn item_from_wire(q: &w::QueueItem) -> Result<m::QueueItem, Invalid> {
    let has_text = q.duration_ms.is_some() || !(q.title.is_empty() && q.artist.is_empty() && q.album.is_empty());
    let text = has_text.then(|| m::ItemText { title: q.title.clone(), artist: q.artist.clone(), album: q.album.clone(), duration_ms: q.duration_ms.unwrap_or(0) });
    Ok(m::QueueItem { id: ItemId(q.id), track: track_from_wire(&q.track)?, text })
}

/// What plays, with its text. The track comes from the queue of `model`.
pub fn now_playing_to_wire(np: &NowPlaying, model: &Model) -> Result<w::QueueItem, Invalid> {
    let track = model.queue.iter().find(|q| q.id == np.item).map(|q| q.track).ok_or(Invalid("now playing"))?;
    Ok(w::QueueItem {
        id: np.item.0,
        track: track.to_string(),
        title: np.title.clone(),
        artist: np.artist.clone(),
        album: np.album.clone(),
        duration_ms: Some(np.duration_ms),
    })
}

pub fn now_playing_from_wire(q: &w::QueueItem) -> Result<NowPlaying, Invalid> {
    track_from_wire(&q.track)?;
    Ok(NowPlaying {
        item: ItemId(q.id),
        title: q.title.clone(),
        artist: q.artist.clone(),
        album: q.album.clone(),
        duration_ms: q.duration_ms.unwrap_or(0),
    })
}

/// A change as the wire carries it. `model` is the state after the change (for the track of a
/// now-playing entry).
pub fn change_to_wire(c: &m::Change, model: &Model) -> Result<w::Change, Invalid> {
    let id = |i: &ItemId| i.0;
    Ok(match c {
        m::Change::NowPlaying(np) => w::Change::NowPlaying { item: np.as_ref().map(|n| now_playing_to_wire(n, model)).transpose()? },
        m::Change::Transport(t) => w::Change::Transport(transport_to_wire(t)),
        m::Change::Volume(v) => w::Change::Volume { volume: volume_to_wire(*v) },
        m::Change::Shuffle(on) => w::Change::Shuffle { on: *on },
        m::Change::StopAfter(on) => w::Change::StopAfter { on: *on },
        m::Change::Repeat(r) => w::Change::Repeat { mode: repeat_to_wire(*r) },
        m::Change::QueueInsert { after, items } => {
            w::Change::QueueInsert { after: after.as_ref().map(id), items: items.iter().map(item_to_wire).collect() }
        }
        m::Change::QueueRemove { ids } => w::Change::QueueRemove { ids: ids.iter().map(id).collect() },
        m::Change::QueueMove { id: i, after } => w::Change::QueueMove { id: i.0, after: after.as_ref().map(id) },
        m::Change::QueueCurrent { id: i } => w::Change::QueueCurrent { id: i.as_ref().map(id) },
        m::Change::LibraryChanged { rev } => w::Change::LibraryChanged { rev: *rev },
        m::Change::Notice { code, args } => w::Change::Notice { code: code.clone(), args: args.clone() },
        m::Change::Sound(s) => w::Change::Sound(sound_to_wire(s)),
        m::Change::ServerSetup(s) => w::Change::ServerSetup(server_setup_to_wire(s)),
        m::Change::Servers(s) => w::Change::Servers { servers: servers_to_wire(s) },
        // Only a mirror holds one; the state never makes it.
        m::Change::Unknown => return Err(Invalid("change")),
    })
}

/// A change from the wire. One this build does not know is `Change::Unknown`: it is not applied,
/// but its `seq` counts, so a mirror stays in step and never asks for a snapshot because of it.
pub fn change_from_wire(c: &w::Change) -> Result<m::Change, Invalid> {
    let id = |i: &u64| ItemId(*i);
    Ok(match c {
        w::Change::NowPlaying { item } => m::Change::NowPlaying(item.as_ref().map(now_playing_from_wire).transpose()?),
        w::Change::Transport(t) => m::Change::Transport(transport_from_wire(t)?),
        w::Change::Volume { volume } => m::Change::Volume(volume_from_wire(*volume)?),
        w::Change::Shuffle { on } => m::Change::Shuffle(*on),
        w::Change::StopAfter { on } => m::Change::StopAfter(*on),
        // A mode this build does not know is skipped like a change it does not know.
        w::Change::Repeat { mode } => match repeat_from_wire(*mode) {
            Some(r) => m::Change::Repeat(r),
            None => m::Change::Unknown,
        },
        w::Change::QueueInsert { after, items } => m::Change::QueueInsert {
            after: after.as_ref().map(id),
            items: items.iter().map(item_from_wire).collect::<Result<_, _>>()?,
        },
        w::Change::QueueRemove { ids } => m::Change::QueueRemove { ids: ids.iter().map(id).collect() },
        w::Change::QueueMove { id: i, after } => m::Change::QueueMove { id: ItemId(*i), after: after.as_ref().map(id) },
        w::Change::QueueCurrent { id: i } => m::Change::QueueCurrent { id: i.as_ref().map(id) },
        w::Change::LibraryChanged { rev } => m::Change::LibraryChanged { rev: *rev },
        w::Change::Notice { code, args } => m::Change::Notice { code: code.clone(), args: args.clone() },
        w::Change::Sound(s) => m::Change::Sound(sound_from_wire(s)?),
        w::Change::ServerSetup(s) => m::Change::ServerSetup(server_setup_from_wire(s)?),
        w::Change::Servers { servers } => m::Change::Servers(servers_from_wire(servers)?),
        w::Change::Unknown => m::Change::Unknown,
    })
}

/// A change with its `seq` as the message that carries it.
pub fn event_to_wire(e: &Event, model: &Model) -> Result<w::Message, Invalid> {
    Ok(w::Message::Change { seq: e.seq, change: change_to_wire(&e.change, model)? })
}

/// The messages of a snapshot: `SnapshotBegin`, the queue in chunks of [`w::QUEUE_CHUNK`],
/// `SnapshotEnd`. Built one message at a time from a shared copy, so a long queue is never one
/// buffer. A now-playing entry that is not in the queue is left out.
pub struct SnapshotMessages {
    snap: Arc<Snapshot>,
    next: usize,
    /// How many entries of the queue the chunks given hold.
    pos: usize,
    /// The end was given.
    ended: bool,
    /// The time the begin says the place of the track for.
    now: std::time::Instant,
}

impl SnapshotMessages {
    /// The messages of a snapshot for a window that joins at `now` (tests; [`SnapshotMessages::new`] takes the clock).
    pub fn at(snap: Arc<Snapshot>, now: std::time::Instant) -> Self {
        SnapshotMessages { snap, next: 0, pos: 0, ended: false, now }
    }

    pub fn new(snap: Arc<Snapshot>) -> Self {
        SnapshotMessages { snap, next: 0, pos: 0, ended: false, now: std::time::Instant::now() }
    }
}

impl Iterator for SnapshotMessages {
    type Item = w::Message;

    fn next(&mut self) -> Option<w::Message> {
        let model = self.snap.model();
        let step = self.next;
        self.next += 1;
        if step == 0 {
            return Some(w::Message::SnapshotBegin {
                seq: model.seq,
                now_playing: model.now_playing.as_ref().and_then(|n| now_playing_to_wire(n, model).ok()),
                transport: transport_to_wire(&m::Transport { position_ms: self.snap.position_at(self.now), ..model.transport }),
                volume: volume_to_wire(model.volume),
                shuffle: model.shuffle,
                stop_after: model.stop_after,
                repeat: repeat_to_wire(model.repeat),
                outputs: Vec::new(),
                library_rev: model.library_rev,
                queue_len: model.queue.len() as u64,
                current: model.current.map(|c| c.0),
                sound: Box::new(sound_to_wire(&model.sound)),
                server_setup: Box::new(server_setup_to_wire(&model.server_setup)),
                servers: servers_to_wire(&model.servers),
            });
        }
        // A chunk ends at a count or at a weight, whichever comes first: long texts make short chunks.
        if self.pos < model.queue.len() {
            let rest = &model.queue[self.pos..];
            let n = crate::state::piece_len(rest, w::QUEUE_CHUNK);
            self.pos += n;
            return Some(w::Message::QueueChunk { items: rest[..n].iter().map(item_to_wire).collect() });
        }
        if std::mem::replace(&mut self.ended, true) {
            return None;
        }
        Some(w::Message::SnapshotEnd)
    }
}

/// A snapshot or change message of the wire as an update of a mirror. `run` is the player's run
/// from `Welcome`. Other messages (and a change this build does not know) give `None`.
pub fn update_from_wire(msg: &w::Message, run: u64) -> Result<Option<Update>, Invalid> {
    Ok(Some(match msg {
        w::Message::SnapshotBegin { seq, now_playing, transport, volume, library_rev, queue_len, current, shuffle, stop_after, repeat, sound, server_setup, servers, .. } => {
            let now = now_playing.as_ref().map(now_playing_from_wire).transpose()?;
            // A player without the field: the entry that plays is the current one.
            let current = current.or(now_playing.as_ref().map(|n| n.id)).map(ItemId);
            Update::Begin(SnapshotBegin {
                run,
                seq: *seq,
                now_playing: now,
                transport: transport_from_wire(transport)?,
                volume: volume_from_wire(*volume)?,
                shuffle: *shuffle,
                stop_after: *stop_after,
                // A mode this build does not know is shown as off.
                repeat: repeat_from_wire(*repeat).unwrap_or_default(),
                library_rev: *library_rev,
                sound: sound_from_wire(sound)?,
                server_setup: Box::new(server_setup_from_wire(server_setup)?),
                servers: servers_from_wire(servers)?,
                current,
                queue_len: usize::try_from(*queue_len).map_err(|_| Invalid("queue length"))?,
            })
        }
        w::Message::QueueChunk { items } => Update::Chunk(items.iter().map(item_from_wire).collect::<Result<_, _>>()?),
        w::Message::SnapshotEnd => Update::End,
        w::Message::Change { seq, change } => Update::Change(Event { seq: *seq, change: change_from_wire(change)? }),
        _ => return Ok(None),
    }))
}

pub fn result_to_wire(r: m::CmdResult) -> w::CmdResult {
    match r {
        m::CmdResult::Ok => w::CmdResult::Ok,
        m::CmdResult::Stale => w::CmdResult::Stale,
        m::CmdResult::Err(c) => w::CmdResult::Err { code: code_to_wire(c), args: Vec::new() },
    }
}

fn code_to_wire(c: m::ErrCode) -> w::Code {
    match c {
        m::ErrCode::QueueFull => w::Code::Busy,
        m::ErrCode::Empty | m::ErrCode::TooMany | m::ErrCode::Invalid | m::ErrCode::TooLong => w::Code::BadRequest,
    }
}

/// The answer of the wire as a model answer; `None` for one this build does not know.
pub fn result_from_wire(r: &w::CmdResult) -> Option<m::CmdResult> {
    match r {
        w::CmdResult::Ok => Some(m::CmdResult::Ok),
        w::CmdResult::Stale => Some(m::CmdResult::Stale),
        w::CmdResult::Err { code: w::Code::Busy, .. } => Some(m::CmdResult::Err(m::ErrCode::QueueFull)),
        w::CmdResult::Err { code: w::Code::BadRequest, .. } => Some(m::CmdResult::Err(m::ErrCode::Invalid)),
        w::CmdResult::Err { .. } | w::CmdResult::Unknown => None,
    }
}

/// The wire's `At` as the model's; `Unknown` is answered `unsupported` before the model sees it.
pub fn at_from_wire(at: &w::At) -> Option<m::At> {
    match at {
        w::At::Next => Some(m::At::Next),
        w::At::Later => Some(m::At::Later),
        w::At::After { id } => Some(m::At::After(ItemId(*id))),
        w::At::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mirror::Mirror;
    use crate::state::{At, Op, State};

    fn state_with(n: usize) -> State {
        let mut s = State::new(7);
        if n > 0 {
            s.apply(Op::Enqueue { tracks: (1..=n as u64).collect(), at: At::Later });
        }
        if let Some(first) = s.model().queue.first().map(|q| q.id) {
            s.apply(Op::PlayFrom { id: first });
            s.apply(Op::Metadata(Some(NowPlaying { item: first, title: "T".into(), artist: "A".into(), album: "B".into(), duration_ms: 9 })));
        }
        s.apply(Op::SetVolume(35));
        s
    }

    #[test]
    fn volume_is_thousandths_on_the_wire() {
        assert_eq!(volume_from_wire(1000), Ok(100));
        assert_eq!(volume_from_wire(354), Ok(35));
        assert_eq!(volume_from_wire(355), Ok(36));
        assert_eq!(volume_from_wire(1001), Err(Invalid("volume")));
        for v in 0..=100u8 {
            assert_eq!(volume_from_wire(volume_to_wire(v)), Ok(v));
        }
    }

    #[test]
    fn transport_both_flags_is_refused() {
        let t = w::Transport { playing: true, paused: true, position_ms: 0, rate_milli: 1000 };
        assert_eq!(transport_from_wire(&t), Err(Invalid("transport")));
        for mode in [Mode::Stopped, Mode::Playing, Mode::Paused] {
            let t = m::Transport { mode, position_ms: 5, rate_milli: 1000 };
            assert_eq!(transport_from_wire(&transport_to_wire(&t)), Ok(t));
        }
    }

    #[test]
    fn a_track_that_is_not_a_number_is_refused() {
        let q = w::QueueItem { id: 1, track: "t41".into(), title: String::new(), artist: String::new(), album: String::new(), duration_ms: None };
        assert_eq!(item_from_wire(&q), Err(Invalid("track")));
    }

    #[test]
    fn a_snapshot_over_the_wire_makes_an_equal_mirror() {
        for n in [0usize, 1, 999, 1000, 1001, 2500] {
            let s = state_with(n);
            let msgs: Vec<_> = SnapshotMessages::new(Arc::new(s.snapshot())).collect();
            assert!(matches!(msgs.first(), Some(w::Message::SnapshotBegin { .. })));
            assert!(matches!(msgs.last(), Some(w::Message::SnapshotEnd)));
            let mut mirror = Mirror::new();
            for msg in &msgs {
                // Every message also survives the frame.
                let again = crate::decode_message(&crate::encode_message(msg).unwrap()).unwrap();
                assert_eq!(&again, msg);
                mirror.apply(update_from_wire(msg, 7).unwrap().unwrap()).unwrap();
            }
            assert_eq!(mirror.model(), Some(s.model()), "n={n}");
        }
    }

    #[test]
    fn current_is_carried_while_stopped_and_read_from_an_old_player() {
        let mut s = state_with(3);
        s.apply(Op::Stop);
        s.apply(Op::Metadata(None));
        assert!(s.model().current.is_some());
        let msgs: Vec<_> = SnapshotMessages::new(Arc::new(s.snapshot())).collect();
        let mut mirror = Mirror::new();
        for msg in &msgs {
            mirror.apply(update_from_wire(msg, 7).unwrap().unwrap()).unwrap();
        }
        assert_eq!(mirror.model().map(|m| m.current), Some(s.model().current));

        // A 1.0 player sends no `current`: the entry that plays is the current one.
        let text = r#"{"type":"snapshot_begin","seq":0,"now_playing":{"id":4,"track":"1","title":"T"},
            "transport":{"playing":true,"paused":false,"position_ms":0,"rate_milli":1000},
            "volume":500,"outputs":[],"library_rev":0,"queue_len":1}"#;
        let msg = crate::decode_message(text.as_bytes()).unwrap();
        match update_from_wire(&msg, 1).unwrap() {
            Some(Update::Begin(h)) => assert_eq!(h.current, Some(ItemId(4))),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn changes_cross_the_wire_and_unknown_ones_are_skipped() {
        let mut s = state_with(4);
        let ids: Vec<ItemId> = s.model().queue.iter().map(|q| q.id).collect();
        let events = [
            s.apply(Op::Move { id: ids[3], after: None }),
            s.apply(Op::Remove { ids: vec![ids[1]] }),
            s.apply(Op::Next { from: ids[0] }),
            s.apply(Op::Notice { code: "x".into(), args: vec!["y".into()] }),
            s.apply(Op::LibraryChanged { rev: 9 }),
        ]
        .into_iter()
        .flat_map(|o| o.events)
        .collect::<Vec<_>>();
        assert!(events.len() >= 5);
        let before = state_with(4);
        let mut mirror = Mirror::new();
        for msg in SnapshotMessages::new(Arc::new(before.snapshot())) {
            mirror.apply(update_from_wire(&msg, 7).unwrap().unwrap()).unwrap();
        }
        for e in &events {
            let msg = event_to_wire(e, s.model()).unwrap_or(w::Message::Change { seq: e.seq, change: w::Change::Unknown });
            if let Some(u) = update_from_wire(&msg, 7).unwrap() {
                mirror.apply(u).unwrap();
            }
        }
        assert_eq!(update_from_wire(&w::Message::Change { seq: 1, change: w::Change::Unknown }, 1), Ok(Some(Update::Change(Event { seq: 1, change: m::Change::Unknown }))));
        assert_eq!(update_from_wire(&w::Message::SnapshotEnd, 1).map(|u| u.is_some()), Ok(true));
        assert_eq!(update_from_wire(&w::Message::Shutdown { save: true }, 1), Ok(None));
    }

    #[test]
    fn answers_map_both_ways() {
        assert_eq!(result_from_wire(&result_to_wire(m::CmdResult::Ok)), Some(m::CmdResult::Ok));
        assert_eq!(result_from_wire(&result_to_wire(m::CmdResult::Stale)), Some(m::CmdResult::Stale));
        assert_eq!(result_to_wire(m::CmdResult::Err(m::ErrCode::QueueFull)), w::CmdResult::Err { code: w::Code::Busy, args: vec![] });
        assert_eq!(result_to_wire(m::CmdResult::Err(m::ErrCode::TooLong)), w::CmdResult::Err { code: w::Code::BadRequest, args: vec![] });
        assert_eq!(at_from_wire(&w::At::Unknown), None);
        assert_eq!(at_from_wire(&w::At::After { id: 3 }), Some(m::At::After(ItemId(3))));
    }
}

#[cfg(test)]
mod shuffle_repeat_tests {
    use super::*;
    use crate::mirror::Mirror;

    #[test]
    fn an_older_snapshot_without_the_fields_is_off_and_an_unknown_mode_is_skipped() {
        let old = r#"{"type":"snapshot_begin","seq":1,"now_playing":null,"transport":{"playing":false,"paused":false,"position_ms":0,"rate_milli":1000},
            "volume":500,"outputs":[],"library_rev":0,"queue_len":0}"#;
        let msg = crate::decode_message(old.as_bytes()).unwrap();
        let Some(Update::Begin(b)) = update_from_wire(&msg, 1).unwrap() else { panic!("not a begin") };
        assert!(!b.shuffle);
        assert_eq!(b.repeat, m::Repeat::Off);
        let newer = r#"{"type":"change","seq":2,"change":{"kind":"repeat","mode":"a_new_mode"}}"#;
        let msg = crate::decode_message(newer.as_bytes()).unwrap();
        assert_eq!(update_from_wire(&msg, 1).unwrap(), Some(Update::Change(Event { seq: 2, change: m::Change::Unknown })));
    }

    /// A change of a newer minor counts: the mirror stays in step and never asks for a snapshot.
    #[test]
    fn a_mirror_stays_in_step_over_changes_it_does_not_know() {
        let mut s = crate::state::State::new(1);
        s.apply(crate::state::Op::Enqueue { tracks: vec![1, 2], at: crate::state::At::Later });
        let mut mirror = Mirror::new();
        for msg in SnapshotMessages::new(Arc::new(s.snapshot())) {
            mirror.apply(update_from_wire(&msg, 1).unwrap().unwrap()).unwrap();
        }
        let base = s.model().seq;
        let unknown = |seq| w::Message::Change { seq, change: w::Change::Unknown };
        let newer = r#"{"type":"change","seq":SEQ,"change":{"kind":"something_new","x":1}}"#.replace("SEQ", &(base + 2).to_string());
        let msgs = [unknown(base + 1), crate::decode_message(newer.as_bytes()).unwrap(), w::Message::Change { seq: base + 3, change: w::Change::Volume { volume: 300 } }];
        for msg in &msgs {
            mirror.apply(update_from_wire(msg, 1).unwrap().unwrap()).unwrap();
            assert!(!mirror.needs_snapshot());
        }
        assert_eq!(mirror.model().unwrap().volume, 30);
        assert_eq!(mirror.model().unwrap().seq, base + 3);
    }
}
