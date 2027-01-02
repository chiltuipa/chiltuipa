//! The messages of protocol 1. Plain data in facade terms: nothing about terminals, no paths
//! (one command, `AddLocal`, carries one from a window to the player and is for the local
//! socket only), no secrets.
//!
//! Every enum has an `Unknown` variant that a tag this build does not know decodes to, so a newer
//! peer's additions are skipped or refused one by one and never break the connection.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::version::Version;

/// Most queue entries in one `QueueChunk` (a snapshot sends the queue in chunks).
pub const QUEUE_CHUNK: usize = 1000;
/// Most rows in one `Query` answer.
pub const MAX_PAGE: u32 = 500;
/// Largest cover piece before base64 encoding.
pub const COVER_PIECE: usize = 256 * 1024;
/// Most pieces of one cover (8 MiB).
pub const COVER_PIECES: u32 = 32;
/// Volume is in thousandths: 0 to 1000.
pub const VOLUME_MAX: u16 = 1000;
/// Most arguments of an error or a notice.
pub const MAX_ARGS: usize = 16;
/// Most cast protocol groups carried in one `Sound`.
pub const MAX_CAST_GROUPS: usize = 16;
/// Most network speakers carried in one `Sound`.
pub const MAX_CAST_SPEAKERS: usize = 128;

/// Who is connecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Window,
    Cli,
    #[serde(other)]
    Unknown,
}

/// Why a player refused a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefuseReason {
    Protocol,
    LibraryNewer,
    LibraryUnreadable,
    /// The player has all the places for windows it gives (or too many that have not said Hello); try again.
    Busy,
    #[serde(other)]
    Other,
}

/// What a client wants to hear about after `Subscribe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    Playback,
    Queue,
    Library,
    Notices,
    #[serde(other)]
    Unknown,
}

/// One entry of the queue, or what plays. `id` is never reused within one player run;
/// `track` is the library's id of the track, not a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: u64,
    pub track: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

/// Where playback is. The position is an anchor: it is true at the moment of sending and moves
/// at `rate_milli` thousandths of real time while `playing`; nothing ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transport {
    pub playing: bool,
    pub paused: bool,
    pub position_ms: u64,
    pub rate_milli: u32,
}

/// A sound output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub current: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// One discovered or remembered network speaker.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastSpeaker {
    pub protocol: String,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// One network speaker protocol group (`UPnP / DLNA`, `Chromecast`, `BluOS`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastGroup {
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caveat: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speakers: Vec<CastSpeaker>,
}

/// Network speaker state mirrored from the player.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastState {
    #[serde(default, skip_serializing_if = "is_false")]
    pub active: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub searching: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub offline: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub protocol: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chosen_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<CastGroup>,
}

impl CastState {
    pub fn is_empty(&self) -> bool {
        !self.active
            && !self.searching
            && !self.offline
            && self.name.is_empty()
            && self.protocol.is_empty()
            && self.state.is_empty()
            && self.error.is_empty()
            && self.chosen_id.is_empty()
            && self.groups.is_empty()
    }
}

/// What a window shows about the sound. Every field has a default, so a window of a newer minor that
/// adds one still reads an older player, and the other way round.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sound {
    #[serde(default)]
    pub muted: bool,
    /// Why the volume is fixed; empty when it is not.
    #[serde(default)]
    pub locked: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub route: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub processing: String,
    #[serde(default)]
    pub trouble: String,
    /// The id of the output the player uses; empty when not said (an older player).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output_id: String,
    /// True when the active playback is an unbounded live stream (radio).
    #[serde(default, skip_serializing_if = "is_false")]
    pub live: bool,
    /// The address of the built-in radio station that is the source; empty when none is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub station: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub station_name: String,
    /// That station came from a public directory (see `Cmd::Station`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub station_public: bool,
    /// Announced song title on a live station (filled when playing on a speaker, where no queue track carries it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub station_title: String,
    /// The last line the station said (connecting, joining again, given up).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub station_said: String,
    /// Discovered network speakers and active cast session (1.x addition; empty for older players).
    #[serde(default, skip_serializing_if = "CastState::is_empty")]
    pub cast: Box<CastState>,
    /// DJ mode and the change that comes (1.x addition; empty when it is off and for older players).
    #[serde(default, skip_serializing_if = "DjState::is_empty")]
    pub dj: Box<DjState>,
}

/// What DJ mode does next, in the player's words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DjState {
    #[serde(default)]
    pub on: bool,
    /// The next song is being made ready.
    #[serde(default, skip_serializing_if = "is_false")]
    pub preparing: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub artist: String,
    /// What kind of change it is, and why this one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub how: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The place in the song that is heard at which the change begins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
}

impl DjState {
    pub fn is_empty(&self) -> bool { *self == DjState::default() }
}

/// Most minutes a sleep timer may be set to (a day).
pub const MAX_SLEEP_MINUTES: u32 = 24 * 60;

/// A change after a snapshot. Each travels in a `Message::Change` with the next `seq`.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    NowPlaying { item: Option<QueueItem> },
    Transport(Transport),
    Volume { volume: u16 },
    Shuffle { on: bool },
    StopAfter { on: bool },
    Repeat { mode: RepeatMode },
    QueueInsert { after: Option<u64>, items: Vec<QueueItem> },
    QueueRemove { ids: Vec<u64> },
    QueueMove { id: u64, after: Option<u64> },
    QueueCurrent { id: Option<u64> },
    LibraryChanged { rev: u64 },
    Notice { code: String, #[serde(default)] args: Vec<String> },
    Sound(Sound),
    /// Server setup state (1.x addition).
    ServerSetup(ServerSetup),
    /// Per-server runtime sync and auth state (1.x addition).
    Servers { servers: Vec<ServerState> },
    /// A change of a newer minor version: skipped by the reader.
    #[serde(other)]
    Unknown,
}

/// A secret sent only from a local window to the player over the Unix socket;
/// redacted in `Debug` and zeroed on drop.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretText(String);

impl SecretText {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

impl Drop for SecretText {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

/// Runtime sync/auth status of one music server sent from the player (1.x addition).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerState {
    pub id: i64,
    #[serde(default)]
    pub syncing: bool,
    #[serde(default)]
    pub reachable: bool,
    #[serde(default)]
    pub state: String,
}

/// Music-server setup view sent from the player (1.x addition).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSetup {
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub product: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub link: String,
    #[serde(default)]
    pub api_key: bool,
    #[serde(default)]
    pub choices: Vec<(String, String, String)>,
}

impl ServerSetup {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Interactive server-setup action forwarded to the player (credentials honoured on local Unix socket only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum ServerSetupCmd {
    Begin { provider: String },
    Address { address: String },
    SignIn { user: String, secret: SecretText, as_key: bool },
    SendPassword { user: String, secret: SecretText, only_here: bool },
    Pick { identity: String },
    Finish { libraries: Vec<String> },
    Cancel,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
    #[serde(other)]
    Unknown,
}

/// Where `Enqueue` puts tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "where", rename_all = "snake_case")]
pub enum At {
    Next,
    Later,
    After { id: u64 },
    #[serde(other)]
    Unknown,
}

/// What `Query` lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    Albums,
    Artists,
    Tracks { album: String },
    Search { text: String },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    Name,
    Added,
    #[serde(other)]
    Unknown,
}

/// What `Cover` asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "of", rename_all = "snake_case")]
pub enum CoverOf {
    Album { id: String },
    Item { id: u64 },
    #[serde(other)]
    Unknown,
}

/// A command of a client. Anything that means one item names it (`from`, `item`, `id`), and the
/// answer is `Stale` when that item is no longer the one meant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Cmd {
    Play,
    Pause,
    Toggle,
    Stop,
    Next { from: u64 },
    Previous { from: u64 },
    Seek { item: u64, to_ms: u64 },
    SeekBy { item: u64, by_ms: i64 },
    SetVolume { volume: u16 },
    SetOutput { id: String },
    Shuffle { on: bool },
    Repeat { mode: RepeatMode },
    /// A track is a library id (a number), or `path:` and a path the player can read (an entry that
    /// is not in the library: a loose file or a server song). `path:` is honoured on the local Unix
    /// socket only; the path is at most 4096 bytes and has no NUL.
    Enqueue { tracks: Vec<String>, at: At },
    /// Replaces the queue with these tracks (the same references as `Enqueue`) and starts the one at
    /// `start`, as one step. The same limits as `Enqueue`; `start` is an index into `tracks`.
    PlayTracks { tracks: Vec<String>, start: u64 },
    PlayFrom { id: u64 },
    Remove { ids: Vec<u64> },
    Move { id: u64, after: Option<u64> },
    Clear,
    Query { what: What, order: Order, offset: u64, limit: u32 },
    Cover { of: CoverOf },
    /// A loose file or folder from the window; honoured on the local Unix socket only.
    AddLocal { path: String },
    /// Mute or unmute; the volume is kept.
    Mute { on: bool },
    /// Stop playing after this many minutes (0 cancels), at most [`MAX_SLEEP_MINUTES`].
    Sleep { minutes: u32 },
    /// Stop playing after the current track finishes, keeping the queue intact.
    StopAfter { on: bool },
    /// A setting of the player by its key, as `:set` knows it.
    Set { key: String, value: String },
    /// Save the queue under a name.
    SaveQueue { name: String },
    /// Songs, records, playlists or stations of a service (a plugin) that a window found, for the player to play or queue. `act` is
    /// `play` (the first row starts, the rest follow it), `queue`, `next` or `later`; at most [`MAX_FOUND`] rows. The player takes
    /// each into its own catalogue and plays it as it would a hit of its own search. A player of 1.0 answers `unsupported`.
    Found { act: String, rows: Vec<FoundCard> },
    /// Play a built-in radio station. The player resolves the address, keeps the station as the source, steps through
    /// the saved list on next and previous and joins again after a break.
    /// `public`: the address came from a public directory and never leads to a private one.
    Station {
        url: String,
        name: String,
        #[serde(default, skip_serializing_if = "is_false")]
        public: bool,
    },
    /// Ask the player's server syncer to sync this server id.
    SyncServer { id: i64 },
    /// Enable or disable a music server on the player.
    SetServerEnabled { id: i64, on: bool },
    /// Remove a music server and its credentials via the player.
    RemoveServer { id: i64 },
    /// Rate a library or catalog item (stars 0..=5) via the player so server ratings sync.
    Rate { kind: String, id: i64, stars: i32 },
    /// Mark or unmark a library item as favorite via the player so server favorites sync.
    SetFavorite { kind: String, key: String, on: bool },
    /// Interactive server setup steps (sign-in credentials honoured on local Unix socket only).
    ServerSetup { action: ServerSetupCmd },
    /// Add library tracks to a music-server playlist via the player so its server writer sends them.
    AddToPlaylist { playlist: i64, tracks: Vec<i64> },
    /// Delete a playlist of a music server on that server, via the player's server writer. The library's own are
    /// deleted by the window itself and refused here.
    DeletePlaylist { playlist: i64 },
    /// Ask the player's artist network for artists similar to `artist`. Answered with `Message::Page`
    /// (`total == 1` while loading, `0` when done) followed by `Done::Ok`.
    SimilarArtists { artist: String },
    /// Ask the player to start or stop searching for network speakers while `:outputs` or `:output NAME` is open.
    CastWatch { open: bool },
    /// Connect to a network speaker by protocol and identifier.
    CastConnect { protocol: String, id: String },
    /// Closes the player with a save only when nothing is playing and no other window is open; answers `Busy`
    /// otherwise so the caller knows the player stayed alive.
    EndIfIdle,
    /// A command of a newer minor version: answered with `unsupported`.
    #[serde(other)]
    Unknown,
}

/// The most rows one `Found` command carries.
pub const MAX_FOUND: usize = 100;

/// A hit of a service as Chilpa's search lists it (its `RemoteFound`), on the wire. `item` is the hit's JSON as a string, empty when none
/// (at most [`crate::MAX_STRING`] bytes: a longer one is left out by the window).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundCard {
    pub source: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub art: String,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub collection: bool,
    #[serde(default)]
    pub entity: String,
    #[serde(default)]
    pub item: String,
}

/// Codes of an error answer; the window turns each into text with `t()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Unsupported,
    BadRequest,
    NotFound,
    Busy,
    RateLimited,
    Internal,
    #[serde(other)]
    Other,
}

/// The result of a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CmdResult {
    Ok,
    Stale,
    Err { code: Code, #[serde(default)] args: Vec<String> },
    #[serde(other)]
    Unknown,
}

/// A row of a `Query` page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub detail: String,
}

/// One message of the protocol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    // The envelope (provisional, see the crate docs).
    Hello { protocol: Version, build: String, client: ClientKind },
    /// `library`: the version of Chilpa's library the player works with (a 1.x addition, only for information: a
    /// player without it is read as `None`, one that has none says nothing).
    Welcome {
        protocol: Version,
        build: String,
        player_run: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        library: Option<u32>,
    },
    Refused { reason: RefuseReason, player_protocol: Version, player_build: String },
    Shutdown { save: bool },
    /// A window asks whether the command loop of the player is alive.
    /// `n` is the window's own count. Not activity: the quiet period runs on.
    Ping { n: u64 },
    /// The answer to `Ping` with the same `n`, written by the player's command loop in its order, never by a reader or writer
    /// thread: a loop that is stuck in the engine does not answer, though the sockets still live.
    Pong { n: u64 },
    // State.
    Subscribe { topics: Vec<Topic> },
    SnapshotBegin {
        seq: u64,
        now_playing: Option<QueueItem>,
        transport: Transport,
        volume: u16,
        outputs: Vec<Output>,
        library_rev: u64,
        queue_len: u64,
        /// The id of the current entry. It can be set while nothing plays (stopped on an entry), so
        /// `now_playing` is not enough; a 1.x addition, older readers ignore it and a missing one is `None`.
        #[serde(default)]
        current: Option<u64>,
        /// 1.x additions: a missing one is off.
        #[serde(default)]
        shuffle: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stop_after: bool,
        #[serde(default)]
        repeat: RepeatMode,
        /// Sound and output (1.0, a missing one is empty).
        #[serde(default)]
        sound: Box<Sound>,
        /// Server setup view (1.x addition).
        #[serde(default, skip_serializing_if = "ServerSetup::is_empty")]
        server_setup: Box<ServerSetup>,
        /// Per-server runtime sync and auth state (1.x addition).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        servers: Vec<ServerState>,
    },
    QueueChunk { items: Vec<QueueItem> },
    SnapshotEnd,
    Change { seq: u64, change: Change },
    // Commands and answers.
    Command { req: u64, cmd: Cmd },
    Done { req: u64, result: CmdResult },
    Page { req: u64, offset: u64, total: u64, rows: Vec<Row> },
    CoverChunk { req: u64, part: u32, of: u32, mime: String, data_b64: String },
    /// A message of a newer major or minor version: ignored, never an error by itself.
    #[serde(other)]
    Unknown,
}

impl Message {
    /// The rules of range that serde does not state. Run on every message read and written.
    pub fn validate(&self) -> Result<()> {
        match self {
            Message::Subscribe { topics } if topics.len() > 16 => Err(Error::ListTooLong),
            Message::SnapshotBegin { volume, transport, sound, servers, .. } => {
                check_volume(*volume)?;
                check_transport(transport)?;
                check_cast(&sound.cast)?;
                if servers.len() > crate::state::MAX_SERVER_STATES {
                    return Err(Error::ListTooLong);
                }
                Ok(())
            }
            Message::QueueChunk { items } if items.len() > QUEUE_CHUNK => Err(Error::ListTooLong),
            Message::Change { change, .. } => match change {
                Change::Volume { volume } => check_volume(*volume),
                Change::Transport(t) => check_transport(t),
                Change::Sound(s) => check_cast(&s.cast),
                Change::Notice { args, .. } if args.len() > MAX_ARGS => Err(Error::ListTooLong),
                Change::Servers { servers } if servers.len() > crate::state::MAX_SERVER_STATES => Err(Error::ListTooLong),
                _ => Ok(()),
            },
            Message::Command { cmd, .. } => match cmd {
                Cmd::SetVolume { volume } => check_volume(*volume),
                Cmd::Query { limit, .. } if *limit == 0 || *limit > MAX_PAGE => Err(Error::Invalid("limit")),
                Cmd::AddToPlaylist { tracks, .. } if tracks.len() > crate::state::MAX_ENQUEUE => Err(Error::ListTooLong),
                Cmd::CastConnect { protocol, id } if protocol.is_empty() || id.is_empty() || protocol.len() > 64 => Err(Error::Invalid("cast connect")),
                _ => Ok(()),
            },
            Message::Done { result: CmdResult::Err { args, .. }, .. } if args.len() > MAX_ARGS => {
                Err(Error::ListTooLong)
            }
            Message::Page { rows, .. } if rows.len() > MAX_PAGE as usize => Err(Error::ListTooLong),
            Message::CoverChunk { part, of, data_b64, .. } => {
                if *of == 0 || *of > COVER_PIECES || part >= of {
                    return Err(Error::Invalid("cover part"));
                }
                if data_b64.len() > crate::frame::MAX_COVER_B64 {
                    return Err(Error::StringTooLong);
                }
                use base64::Engine;
                let raw = base64::engine::general_purpose::STANDARD.decode(data_b64).map_err(|_| Error::Invalid("cover data"))?;
                if raw.len() > COVER_PIECE {
                    return Err(Error::Invalid("cover piece"));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn check_volume(v: u16) -> Result<()> {
    if v > VOLUME_MAX { Err(Error::Invalid("volume")) } else { Ok(()) }
}

fn check_transport(t: &Transport) -> Result<()> {
    if t.rate_milli == 0 || t.rate_milli > 4000 { Err(Error::Invalid("rate")) } else { Ok(()) }
}

fn check_cast(cast: &CastState) -> Result<()> {
    if cast.groups.len() > MAX_CAST_GROUPS {
        return Err(Error::ListTooLong);
    }
    let speakers: usize = cast.groups.iter().map(|g| g.speakers.len()).sum();
    if speakers > MAX_CAST_SPEAKERS {
        return Err(Error::ListTooLong);
    }
    Ok(())
}

/// Cuts a queue into the chunks of a snapshot.
pub fn queue_chunks(items: &[QueueItem]) -> impl Iterator<Item = Message> + '_ {
    items.chunks(QUEUE_CHUNK).map(|c| Message::QueueChunk { items: c.to_vec() })
}
