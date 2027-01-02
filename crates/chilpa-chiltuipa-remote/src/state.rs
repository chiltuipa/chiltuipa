//! The state of the player as the protocol sees it, and what each operation does to it.
//!
//! [`State`] belongs to the player's command loop. [`State::apply`] takes one [`Op`], changes the
//! state and returns an [`Outcome`]: the answer for the one who asked ([`CmdResult`]) and the
//! [`Event`]s (changes, each with the next `seq`) for everybody who watches. A window's
//! [`Mirror`](crate::mirror::Mirror) applies the same changes and so ends in the same state.
//!
//! # Stable ids and what "stale" means
//!
//! Every queue entry has an [`ItemId`] that the state gives out once and never again within its
//! run (the counter only goes up; `run` tells two runs of the player apart). Every operation that
//! means a particular entry names it, so the answer never depends on where the entry is now:
//!
//! - an id that is not in the queue (removed, or never there): [`CmdResult::Stale`], and nothing
//!   changes, not even `seq`;
//! - `Next { from }`, `Previous { from }` and `Seek { item, .. }` name the entry the sender saw
//!   playing; if it is no longer the current one, they are `Stale`. So two windows that both
//!   press "next" on 41 skip one track, not two: the second finds 41 no longer current;
//! - `Remove { ids }` removes the ids that are still there, wherever they have moved, and is
//!   `Ok` if at least one was; if none was, `Stale`. Asking twice is harmless;
//! - `Move` and `Enqueue ... After(id)` are `Stale` when the id they name, or the one they place
//!   after, is gone;
//! - an operation that would change nothing (pause while paused, volume to the value it has) is
//!   `Ok` and emits no change.
//!
//! A `Stale` or `Err` answer never changes the state. A sender that gets `Stale` corrects its
//! view from the changes that follow; it never repeats the command with a new guess.
//!
//! When the current entry is removed the entry that came after it (the first one that stays)
//! becomes current, at position 0, and the mode stays; if there is none, nothing is current and
//! the player stops.

use std::collections::HashSet;
use std::sync::Arc;

// Under Miri, which interprets every step, the three limits below are smaller, so that a test can still reach
// them: its time grows with the square of the queue.

/// Most entries in the queue.
pub const MAX_QUEUE: usize = if cfg!(miri) { 400 } else { 100_000 };
/// Most tracks one `Enqueue` may add (and the most in one frame of a list).
pub const MAX_ENQUEUE: usize = if cfg!(miri) { 100 } else { 5_000 };
/// Most entries in one snapshot chunk.
pub const MAX_CHUNK: usize = if cfg!(miri) { 100 } else { 5_000 };
/// Longest text (bytes) in a title, name, notice code or argument.
pub const MAX_TEXT: usize = 4 * 1024;
/// Most bytes one piece of the queue may weigh (see [`item_weight`]): a snapshot chunk or an insertion.
/// Far below [`crate::MAX_FRAME`], so that a piece with long texts still fits one frame.
pub const MAX_PIECE_WEIGHT: usize = 512 * 1024;
/// Most arguments in a notice.
pub const MAX_ARGS: usize = 16;
/// Largest position or duration (ms) taken from a peer: 2^53, the most a JavaScript number holds.
pub const MAX_POSITION_MS: u64 = 1 << 53;
/// Largest playback rate (thousandths): ten times normal speed.
pub const MAX_RATE_MILLI: u32 = 10_000;

/// What an entry takes in a frame at most: a fixed part and six bytes for each byte of text (a control
/// character is written as `\u00XX`).
pub fn item_weight(item: &QueueItem) -> usize {
    128 + item.text.as_ref().map_or(0, |t| 6 * (t.title.len() + t.artist.len() + t.album.len()))
}

/// How many of the first entries make one piece: at most `max_count`, at most [`MAX_PIECE_WEIGHT`], and
/// always one (an entry is cut to [`MAX_TEXT`] a text, so one fits). Not for an empty slice.
pub fn piece_len(items: &[QueueItem], max_count: usize) -> usize {
    let mut weight = 0;
    let mut n = 0;
    for item in items.iter().take(max_count) {
        weight += item_weight(item);
        if n > 0 && weight > MAX_PIECE_WEIGHT {
            break;
        }
        n += 1;
    }
    n.max(1).min(items.len())
}

/// Texts and duration of a "now playing" within the limits.
pub(crate) fn now_playing_ok(n: &NowPlaying) -> bool {
    [&n.title, &n.artist, &n.album]
        .iter()
        .all(|s| s.len() <= MAX_TEXT)
        && n.duration_ms <= MAX_POSITION_MS
}

/// Position and rate within the limits, and no standing clock (rate 0 while playing).
pub(crate) fn transport_ok(t: &Transport) -> bool {
    t.position_ms <= MAX_POSITION_MS
        && t.rate_milli <= MAX_RATE_MILLI
        && !(t.rate_milli == 0 && t.mode == Mode::Playing)
}

/// A notice within the limits.
pub(crate) fn notice_ok(code: &str, args: &[String]) -> bool {
    code.len() <= MAX_TEXT && args.len() <= MAX_ARGS && args.iter().all(|a| a.len() <= MAX_TEXT)
}

/// A queue entry's id: never reused within one run of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(pub u64);

/// The text of an entry that is not a library track (a server song, a loose file): the player
/// keeps it, a window cannot look it up by number. Library entries have none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemText {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}

/// One entry of the queue: its id and the id of the track (no path). A library track is a small
/// number; an entry that is not one has a number from [`INTERNED_FROM`] up and carries its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueItem {
    pub id: ItemId,
    pub track: u64,
    pub text: Option<ItemText>,
}

/// Track numbers from here up are not library ids: the player hands them out for entries it
/// keeps by path.
pub const INTERNED_FROM: u64 = 1 << 63;

/// What is playing: text from tags (untrusted, drawn only after stripping control characters).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowPlaying {
    pub item: ItemId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}

/// Whether sound is going.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Stopped,
    Playing,
    Paused,
}

/// The position is an **anchor**: the place at the moment of the last change of this value. A
/// window that wants the place now adds its own clock's time since it got the anchor, while the
/// mode is `Playing`; nothing ticks on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transport {
    pub mode: Mode,
    pub position_ms: u64,
    /// Speed in thousandths (1000 = normal).
    pub rate_milli: u32,
}

impl Default for Transport {
    fn default() -> Self {
        Transport {
            mode: Mode::Stopped,
            position_ms: 0,
            rate_milli: 1000,
        }
    }
}

/// One discovered network speaker in the model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CastSpeaker {
    pub protocol: String,
    pub id: String,
    pub name: String,
    pub detail: String,
}

/// One network speaker protocol group in the model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CastGroup {
    pub label: String,
    pub caveat: String,
    pub speakers: Vec<CastSpeaker>,
}

/// Network speaker status and groups mirrored from the player.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CastState {
    pub active: bool,
    pub searching: bool,
    pub offline: bool,
    pub name: String,
    pub protocol: String,
    pub state: String,
    pub error: String,
    pub chosen_id: String,
    pub groups: Vec<CastGroup>,
}

impl CastState {
    pub(crate) fn ok(&self) -> bool {
        let texts_ok = [&self.name, &self.protocol, &self.state, &self.error, &self.chosen_id].iter().all(|s| s.len() <= MAX_TEXT);
        let groups_ok = self.groups.len() <= crate::message::MAX_CAST_GROUPS
            && self.groups.iter().map(|g| g.speakers.len()).sum::<usize>() <= crate::message::MAX_CAST_SPEAKERS
            && self.groups.iter().all(|g| {
                g.label.len() <= MAX_TEXT
                    && g.caveat.len() <= MAX_TEXT
                    && g.speakers.iter().all(|s| [&s.protocol, &s.id, &s.name, &s.detail].iter().all(|t| t.len() <= MAX_TEXT))
            });
        texts_ok && groups_ok
    }
}

/// What a window shows about the sound: every text is cut to [`MAX_TEXT`] and may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sound {
    pub muted: bool,
    /// Why the volume is fixed; empty when it is not.
    pub locked: String,
    pub source: String,
    pub output: String,
    pub route: String,
    pub status: String,
    pub summary: String,
    pub processing: String,
    pub trouble: String,
    /// The id of the output the player uses (a 1.x addition; empty when the player does not say).
    pub output_id: String,
    /// True when the active playback is an unbounded live stream (radio).
    pub live: bool,
    /// The address of the built-in radio station that is the source; empty when none is.
    /// (Boxed text keeps this struct, and the changes that carry it, small.)
    pub station: Box<str>,
    pub station_name: Box<str>,
    /// That station came from a public directory.
    pub station_public: bool,
    /// Announced song title on a live station when playing on a speaker.
    pub station_title: Box<str>,
    /// The last line the station said.
    pub station_said: Box<str>,
    /// Network speakers and active cast session.
    /// (Boxed so `Sound`, and the enums that carry it, stay small.)
    pub cast: Box<CastState>,
    /// DJ mode and the change that comes.
    pub dj: Box<DjState>,
}

/// Longest text (bytes) of [`DjState`].
pub const MAX_DJ_TEXT: usize = 1024;

/// What DJ mode does next, in the player's words (a 1.x addition; empty when it is off).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DjState {
    pub on: bool,
    /// The next song is being made ready.
    pub preparing: bool,
    pub title: String,
    pub artist: String,
    /// What kind of change it is, and why this one.
    pub how: String,
    pub why: String,
    /// The place in the song that is heard at which the change begins.
    pub at_ms: Option<u64>,
}

impl DjState {
    fn ok(&self) -> bool { [&self.title, &self.artist, &self.how, &self.why].iter().all(|s| s.len() <= MAX_DJ_TEXT) }
}

impl Sound {
    /// Every text within the limit.
    pub(crate) fn ok(&self) -> bool {
        [&self.locked, &self.source, &self.output, &self.route, &self.status, &self.summary, &self.processing, &self.trouble, &self.output_id].iter().all(|s| s.len() <= MAX_TEXT)
            && [&self.station, &self.station_name, &self.station_title, &self.station_said].iter().all(|s| s.len() <= MAX_TEXT)
            && self.cast.ok()
            && self.dj.ok()
    }
}

/// Most choices in a server setup step.
pub const MAX_SETUP_CHOICES: usize = 500;
/// Most JSON-escaped bytes in `ServerSetup::choices` so `SnapshotBegin` and `Change::ServerSetup`
/// always fit inside [`crate::MAX_FRAME`] even when every field has JSON-escaped characters.
pub const MAX_SETUP_CHOICES_WEIGHT: usize = 384 * 1024;
/// Most music-server runtime states in one snapshot or change.
pub const MAX_SERVER_STATES: usize = 64;
/// Longest status text (bytes) for one music server.
pub const MAX_SERVER_STATE_TEXT: usize = 512;
/// Most JSON-escaped bytes across all music-server states in one frame.
pub const MAX_SERVER_STATES_WEIGHT: usize = 32 * 1024;

/// Number of bytes `serde_json` emits inside quotes for `s`.
pub fn json_escaped_len(s: &str) -> usize {
    s.bytes()
        .map(|b| match b {
            b'"' | b'\\' | b'\x08' | b'\x0c' | b'\n' | b'\r' | b'\t' => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum()
}

/// JSON byte weight of one `(id, name, detail)` choice tuple in `ServerSetup::choices`.
pub fn setup_choice_weight(id: &str, name: &str, detail: &str) -> usize {
    10 + json_escaped_len(id) + json_escaped_len(name) + json_escaped_len(detail)
}

/// Total JSON byte weight of `choices`.
pub fn setup_choices_weight(choices: &[(String, String, String)]) -> usize {
    choices.iter().map(|(a, b, c)| setup_choice_weight(a, b, c)).sum()
}

/// JSON byte weight of one server state object.
pub fn server_state_weight(state: &str) -> usize {
    64 + json_escaped_len(state)
}

/// Music-server setup view held by the player's state model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSetup {
    pub step: String,
    pub error: String,
    pub busy: bool,
    pub product: String,
    pub code: String,
    pub link: String,
    pub api_key: bool,
    pub choices: Vec<(String, String, String)>,
}

impl ServerSetup {
    pub(crate) fn ok(&self) -> bool {
        [&self.step, &self.error, &self.product, &self.code, &self.link].iter().all(|s| s.len() <= MAX_TEXT)
            && self.choices.len() <= MAX_SETUP_CHOICES
            && self.choices.iter().all(|(a, b, c)| a.len() <= MAX_TEXT && b.len() <= MAX_TEXT && c.len() <= MAX_TEXT)
            && setup_choices_weight(&self.choices) <= MAX_SETUP_CHOICES_WEIGHT
    }
}

/// Runtime sync/auth status of one music server held by the player's state model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerState {
    pub id: i64,
    pub syncing: bool,
    pub reachable: bool,
    pub state: String,
}

pub(crate) fn servers_ok(servers: &[ServerState]) -> bool {
    servers.len() <= MAX_SERVER_STATES
        && servers.iter().all(|s| s.state.len() <= MAX_SERVER_STATE_TEXT)
        && servers.iter().map(|s| server_state_weight(&s.state)).sum::<usize>() <= MAX_SERVER_STATES_WEIGHT
}

/// Whether and how the queue repeats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// All the state a window mirrors. The player's [`State`] and a [`Mirror`](crate::mirror::Mirror) hold
/// one each and the tests compare them.
///
/// At the end of every operation `current` is `None` or an id in `queue`, and no id appears twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub run: u64,
    /// The `seq` of the last change that is in this model (0: none yet).
    pub seq: u64,
    pub now_playing: Option<NowPlaying>,
    pub transport: Transport,
    /// Volume in percent, 0 to 100.
    pub volume: u8,
    /// The engine plays the queue in an order of its own (the queue shown stays in place).
    pub shuffle: bool,
    /// Stop playback after the current track finishes, keeping the queue intact.
    pub stop_after: bool,
    pub repeat: Repeat,
    pub library_rev: u64,
    pub queue: std::sync::Arc<Vec<QueueItem>>,
    pub current: Option<ItemId>,
    /// Sound, output and why the volume is fixed (see [`Sound`]).
    pub sound: Sound,
    /// Active music-server setup view on the player.
    pub server_setup: ServerSetup,
    /// Per-server runtime sync and auth state held by the player.
    pub servers: Vec<ServerState>,
}

impl Model {
    pub(crate) fn empty(run: u64) -> Model {
        Model {
            run,
            seq: 0,
            now_playing: None,
            transport: Transport::default(),
            volume: 100,
            shuffle: false,
            stop_after: false,
            repeat: Repeat::Off,
            library_rev: 0,
            queue: Default::default(),
            current: None,
            sound: Sound::default(),
            server_setup: ServerSetup::default(),
            servers: Vec::new(),
        }
    }

    /// Where an id is in the queue.
    pub fn index_of(&self, id: ItemId) -> Option<usize> {
        self.queue.iter().position(|q| q.id == id)
    }
}

/// Where `Enqueue` puts the tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// After the current entry (at the front if nothing is current).
    Next,
    /// At the end.
    Later,
    /// After the entry with this id.
    After(ItemId),
}

/// What the player's command loop applies. The commands of the protocol become these (a
/// `Toggle` becomes `Play` or `Pause` with the player's own position); `Metadata`,
/// `LibraryChanged` and `Notice` come from the player itself.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Enqueue {
        tracks: Vec<u64>,
        at: At,
    },
    Remove {
        ids: Vec<ItemId>,
    },
    /// Move `id` to after `after` (`None`: to the front).
    Move {
        id: ItemId,
        after: Option<ItemId>,
    },
    Clear,
    PlayFrom {
        id: ItemId,
    },
    Next {
        from: ItemId,
    },
    Previous {
        from: ItemId,
    },
    Play {
        position_ms: u64,
    },
    Pause {
        position_ms: u64,
    },
    Stop,
    Seek {
        item: ItemId,
        to_ms: u64,
    },
    SetVolume(u8),
    Metadata(Option<NowPlaying>),
    LibraryChanged {
        rev: u64,
    },
    Notice {
        code: String,
        args: Vec<String>,
    },
    /// The player reports the sound and its output.
    Sound(Sound),
}

/// One change, as every watcher gets it.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    NowPlaying(Option<NowPlaying>),
    Transport(Transport),
    Volume(u8),
    Shuffle(bool),
    StopAfter(bool),
    Repeat(Repeat),
    /// `items` go in, in this order, right after `after` (`None`: at the front).
    QueueInsert {
        after: Option<ItemId>,
        items: Vec<QueueItem>,
    },
    /// These ids, all present, leave the queue. `current` is not touched: a `QueueCurrent` follows.
    QueueRemove {
        ids: Vec<ItemId>,
    },
    QueueMove {
        id: ItemId,
        after: Option<ItemId>,
    },
    QueueCurrent {
        id: Option<ItemId>,
    },
    Sound(Sound),
    ServerSetup(ServerSetup),
    Servers(Vec<ServerState>),
    /// A change of a newer minor version: its `seq` counts and nothing else happens.
    Unknown,
    LibraryChanged {
        rev: u64,
    },
    /// A message for the window to say; no state changes (the `seq` still counts).
    Notice {
        code: String,
        args: Vec<String>,
    },
}

/// A change with its place in the order: `seq` goes up by exactly one for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub seq: u64,
    pub change: Change,
}

/// Why an operation was refused (the window turns the code into text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrCode {
    /// Nothing to add, or nothing to play.
    Empty,
    /// More than [`MAX_ENQUEUE`] tracks in one command.
    TooMany,
    /// The queue would pass [`MAX_QUEUE`].
    QueueFull,
    /// A value that cannot be (volume over 100, moving an entry after itself).
    Invalid,
    /// A text longer than [`MAX_TEXT`].
    TooLong,
}

/// The answer to the sender of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmdResult {
    Ok,
    /// The view of the sender was out of date; nothing was done.
    Stale,
    Err(ErrCode),
}

/// What [`State::apply`] returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub result: CmdResult,
    /// Empty unless `result` is `Ok`, and may be empty then (nothing to change).
    pub events: Vec<Event>,
}

/// The player's state.
#[derive(Clone, Debug)]
pub struct State {
    pub(crate) model: Model,
    pub(crate) next_id: u64,
    /// The engine's own key of an entry, where it has a stable one (see `observe`).
    pub(crate) keys: std::collections::HashMap<ItemId, u64>,
    /// When the transport anchor was set (see `observe`).
    pub(crate) anchor_at: Option<std::time::Instant>,
}

impl State {
    /// A new, empty state. `run` is a random number per run of the player.
    pub fn new(run: u64) -> State {
        State {
            model: Model::empty(run),
            next_id: 1,
            keys: Default::default(),
            anchor_at: None,
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    /// An immutable copy to build a snapshot from on a client's own thread, so that a large
    /// queue never holds up the command loop (put it in an `Arc` to share it).
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            model: self.model.clone(),
            anchor_at: self.anchor_at,
        }
    }

    /// Does one operation. The state is the same as before unless the result is `Ok`.
    pub fn apply(&mut self, op: Op) -> Outcome {
        let mut b = Batch {
            model: &mut self.model,
            events: Vec::new(),
        };
        let result = match op {
            Op::Enqueue { tracks, at } => enqueue(&mut b, &mut self.next_id, tracks, at),
            Op::Remove { ids } if ids.len() > MAX_ENQUEUE => CmdResult::Err(ErrCode::TooMany),
            Op::Remove { ids } => remove(&mut b, &ids),
            Op::Move { id, after } => move_item(&mut b, id, after),
            Op::Clear => {
                let all: Vec<ItemId> = b.model.queue.iter().map(|q| q.id).collect();
                if all.is_empty() {
                    CmdResult::Ok
                } else {
                    remove(&mut b, &all)
                }
            }
            Op::PlayFrom { id } => match b.model.index_of(id) {
                None => CmdResult::Stale,
                Some(_) => {
                    b.set_current(Some(id));
                    b.set_transport(Mode::Playing, 0);
                    CmdResult::Ok
                }
            },
            Op::Next { from } => step(&mut b, from, true),
            Op::Previous { from } => step(&mut b, from, false),
            Op::Play { position_ms } => {
                if position_ms > MAX_POSITION_MS {
                    CmdResult::Err(ErrCode::Invalid)
                } else if b.model.queue.is_empty() {
                    CmdResult::Err(ErrCode::Empty)
                } else {
                    if b.model.current.is_none() {
                        let first = b.model.queue[0].id;
                        b.set_current(Some(first));
                    }
                    b.set_transport(Mode::Playing, position_ms);
                    CmdResult::Ok
                }
            }
            Op::Pause { position_ms } => {
                if position_ms > MAX_POSITION_MS {
                    CmdResult::Err(ErrCode::Invalid)
                } else {
                    if b.model.transport.mode == Mode::Playing {
                        b.set_transport(Mode::Paused, position_ms);
                    }
                    CmdResult::Ok
                }
            }
            Op::Stop => {
                b.set_transport(Mode::Stopped, 0);
                CmdResult::Ok
            }
            Op::Seek { item, to_ms } => {
                if to_ms > MAX_POSITION_MS {
                    CmdResult::Err(ErrCode::Invalid)
                } else if b.model.current != Some(item) {
                    CmdResult::Stale
                } else {
                    let mode = b.model.transport.mode;
                    b.set_transport(mode, to_ms);
                    CmdResult::Ok
                }
            }
            Op::SetVolume(v) => {
                if v > 100 {
                    CmdResult::Err(ErrCode::Invalid)
                } else {
                    if b.model.volume != v {
                        b.model.volume = v;
                        b.emit(Change::Volume(v));
                    }
                    CmdResult::Ok
                }
            }
            Op::Metadata(np) => {
                let bad = np.as_ref().is_some_and(|n| !now_playing_ok(n));
                if bad {
                    CmdResult::Err(ErrCode::TooLong)
                } else {
                    if b.model.now_playing != np {
                        b.model.now_playing = np.clone();
                        b.emit(Change::NowPlaying(np));
                    }
                    CmdResult::Ok
                }
            }
            Op::LibraryChanged { rev } => {
                // A revision goes up; an older or equal one was already seen.
                if rev <= b.model.library_rev {
                    CmdResult::Stale
                } else {
                    b.model.library_rev = rev;
                    b.emit(Change::LibraryChanged { rev });
                    CmdResult::Ok
                }
            }
            Op::Sound(s) => {
                if !s.ok() {
                    CmdResult::Err(ErrCode::TooLong)
                } else {
                    if b.model.sound != s {
                        b.model.sound = s.clone();
                        b.emit(Change::Sound(s));
                    }
                    CmdResult::Ok
                }
            }
            Op::Notice { code, args } => {
                if !notice_ok(&code, &args) {
                    CmdResult::Err(ErrCode::TooLong)
                } else {
                    b.emit(Change::Notice { code, args });
                    CmdResult::Ok
                }
            }
        };
        // Refusals are checked before anything is changed, so a refusal has no events.
        debug_assert!(result == CmdResult::Ok || b.events.is_empty());
        Outcome {
            result,
            events: b.events,
        }
    }
}

/// An immutable copy of the model at one `seq`. It is cut into [`Update`](crate::mirror::Update)s with
/// [`Snapshot::updates`]: a begin, the queue in chunks, an end.
#[derive(Clone, Debug)]
pub struct Snapshot {
    model: Model,
    /// When the transport anchor was set: a window that joins later is told where the track is now.
    pub(crate) anchor_at: Option<std::time::Instant>,
}

impl Snapshot {
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// The place in the track at `now`: the anchor plus the time since it was set, at the rate,
    /// while playing, never past the duration (when it is known).
    pub fn position_at(&self, now: std::time::Instant) -> u64 {
        let m = &self.model;
        let t = &m.transport;
        let (Mode::Playing, Some(at)) = (t.mode, self.anchor_at) else { return t.position_ms };
        let ms = u64::try_from(now.saturating_duration_since(at).as_millis()).unwrap_or(u64::MAX);
        let mut pos = t.position_ms.saturating_add(ms.saturating_mul(u64::from(t.rate_milli)) / 1000).min(MAX_POSITION_MS);
        if let Some(d) = m.now_playing.as_ref().map(|n| n.duration_ms).filter(|d| *d > 0) {
            pos = pos.min(d.max(t.position_ms));
        }
        pos
    }

    /// The updates that make a mirror: `chunk` entries per chunk (at least 1, at most
    /// [`MAX_CHUNK`]). Changes with `seq` above `self.model().seq` follow after them.
    pub fn updates(&self, chunk: usize) -> impl Iterator<Item = crate::mirror::Update> + '_ {
        let chunk = chunk.clamp(1, MAX_CHUNK);
        let m = &self.model;
        let begin = crate::mirror::Update::Begin(crate::mirror::SnapshotBegin {
            run: m.run,
            seq: m.seq,
            now_playing: m.now_playing.clone(),
            transport: m.transport,
            volume: m.volume,
            shuffle: m.shuffle,
            stop_after: m.stop_after,
            repeat: m.repeat,
            library_rev: m.library_rev,
            current: m.current,
            queue_len: m.queue.len(),
            sound: m.sound.clone(),
            server_setup: Box::new(m.server_setup.clone()),
            servers: m.servers.clone(),
        });
        std::iter::once(begin)
            .chain(
                m.queue
                    .chunks(chunk)
                    .map(|c| crate::mirror::Update::Chunk(c.to_vec())),
            )
            .chain(std::iter::once(crate::mirror::Update::End))
    }
}

/// The model being changed and the events it has produced so far.
struct Batch<'a> {
    model: &'a mut Model,
    events: Vec<Event>,
}

impl Batch<'_> {
    fn emit(&mut self, change: Change) {
        self.model.seq += 1;
        self.events.push(Event {
            seq: self.model.seq,
            change,
        });
    }

    fn set_current(&mut self, id: Option<ItemId>) {
        if self.model.current != id {
            self.model.current = id;
            self.emit(Change::QueueCurrent { id });
        }
    }

    fn set_transport(&mut self, mode: Mode, position_ms: u64) {
        let t = Transport {
            mode,
            position_ms,
            rate_milli: self.model.transport.rate_milli,
        };
        if self.model.transport != t {
            self.model.transport = t;
            self.emit(Change::Transport(t));
        }
    }
}

fn enqueue(b: &mut Batch, next_id: &mut u64, tracks: Vec<u64>, at: At) -> CmdResult {
    if tracks.is_empty() {
        return CmdResult::Err(ErrCode::Empty);
    }
    if tracks.len() > MAX_ENQUEUE {
        return CmdResult::Err(ErrCode::TooMany);
    }
    if b.model.queue.len() + tracks.len() > MAX_QUEUE {
        return CmdResult::Err(ErrCode::QueueFull);
    }
    let pos = match at {
        At::Later => b.model.queue.len(),
        At::Next => b
            .model
            .current
            .and_then(|c| b.model.index_of(c))
            .map_or(0, |i| i + 1),
        At::After(id) => match b.model.index_of(id) {
            Some(i) => i + 1,
            None => return CmdResult::Stale,
        },
    };
    let after = if pos == 0 {
        None
    } else {
        Some(b.model.queue[pos - 1].id)
    };
    let items: Vec<QueueItem> = tracks
        .into_iter()
        .map(|track| {
            let id = ItemId(*next_id);
            *next_id += 1;
            QueueItem { id, track, text: None }
        })
        .collect();
    Arc::make_mut(&mut b.model.queue).splice(pos..pos, items.iter().cloned());
    b.emit(Change::QueueInsert { after, items });
    CmdResult::Ok
}

fn remove(b: &mut Batch, ids: &[ItemId]) -> CmdResult {
    let want: HashSet<ItemId> = ids.iter().copied().collect();
    let gone: Vec<ItemId> = b
        .model
        .queue
        .iter()
        .map(|q| q.id)
        .filter(|id| want.contains(id))
        .collect();
    if gone.is_empty() {
        return CmdResult::Stale;
    }
    let gone_set: HashSet<ItemId> = gone.iter().copied().collect();
    // The one that follows the current entry, and stays, takes its place.
    let successor = b.model.current.filter(|c| gone_set.contains(c)).map(|c| {
        let i = b.model.index_of(c).unwrap_or(0);
        b.model.queue[i..]
            .iter()
            .map(|q| q.id)
            .find(|id| !gone_set.contains(id))
    });
    Arc::make_mut(&mut b.model.queue).retain(|q| !gone_set.contains(&q.id));
    // A change holds at most MAX_ENQUEUE ids (the wire list limit): a long list is several changes.
    for part in gone.chunks(MAX_ENQUEUE) {
        b.emit(Change::QueueRemove { ids: part.to_vec() });
    }
    if let Some(next) = successor {
        b.set_current(next);
        let mode = if next.is_none() {
            Mode::Stopped
        } else {
            b.model.transport.mode
        };
        b.set_transport(mode, 0);
    }
    CmdResult::Ok
}

fn move_item(b: &mut Batch, id: ItemId, after: Option<ItemId>) -> CmdResult {
    let Some(from) = b.model.index_of(id) else {
        return CmdResult::Stale;
    };
    if after == Some(id) {
        return CmdResult::Err(ErrCode::Invalid);
    }
    let anchor = match after {
        None => None,
        Some(a) => match b.model.index_of(a) {
            Some(i) => Some(i),
            None => return CmdResult::Stale,
        },
    };
    // Already right after `after` (or already first): nothing to do.
    let already = match anchor {
        None => from == 0,
        Some(i) => i + 1 == from,
    };
    if already {
        return CmdResult::Ok;
    }
    let q = Arc::make_mut(&mut b.model.queue);
    let item = q.remove(from);
    let to = match after {
        None => 0,
        Some(a) => b.model.index_of(a).map_or(0, |i| i + 1),
    };
    Arc::make_mut(&mut b.model.queue).insert(to, item);
    b.emit(Change::QueueMove { id, after });
    CmdResult::Ok
}

/// `Next` (forward) and `Previous` (back), for the entry the sender saw playing.
fn step(b: &mut Batch, from: ItemId, forward: bool) -> CmdResult {
    if b.model.current != Some(from) {
        return CmdResult::Stale;
    }
    let Some(i) = b.model.index_of(from) else {
        return CmdResult::Stale;
    };
    let mode = b.model.transport.mode;
    if forward {
        match b.model.queue.get(i + 1).map(|q| q.id) {
            Some(n) => {
                b.set_current(Some(n));
                b.set_transport(mode, 0);
            }
            None => {
                b.set_current(None);
                b.set_transport(Mode::Stopped, 0);
            }
        }
    } else {
        // At the first entry, "previous" starts it again.
        let p = if i == 0 {
            from
        } else {
            b.model.queue[i - 1].id
        };
        b.set_current(Some(p));
        b.set_transport(mode, 0);
    }
    CmdResult::Ok
}
