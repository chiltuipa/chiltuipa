//! What the player needs from the thing that makes the sound.
//!
//! The engine is the truth about queue and playback: it moves on to the next track, shuffles and
//! drops entries by itself. So the host never applies a command to its own model first. It asks
//! the engine to do it, asks what the engine looks like now ([`Engine::observe`]) and tells the
//! windows the difference. In the next pull request Chilpa's facade (`chilpa-api`) is connected
//! behind this trait; this crate does not depend on it yet, so the host can be tested with a fake.
//!
//! Every method is called from the host's one command-loop thread, never from two at once, and
//! none may block for long: the loop is also what answers every window.

use chilpa_chiltuipa_remote::observe::{Observed, ObservedText};
use chilpa_chiltuipa_remote::RepeatMode;

/// A command about playback. Position and volume are plain numbers: the host has already checked
/// that the window meant the entry that plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerCmd {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    /// To this place in the current entry.
    Seek { to_ms: u64 },
    /// Forward (or, below zero, back) from where it is now.
    SeekBy { by_ms: i64 },
    /// Percent, 0 to 100.
    SetVolume(u8),
    Shuffle(bool),
    Repeat(RepeatMode),
    /// Mute or unmute; the volume it was at is kept.
    Mute(bool),
    /// Stop after this many minutes (0 cancels).
    Sleep(u32),
    /// Stop after the current track finishes, keeping the queue intact.
    StopAfter(bool),
    /// A setting by its key, as `:set` knows it. `NotFound` is for a key the engine does not know.
    Set { key: String, value: String },
    /// Use the output with this id.
    SetOutput(String),
    /// Start or stop network speaker discovery (`:outputs` / `:output NAME`).
    CastWatch(bool),
    /// Connect to the network speaker `(protocol, id)`.
    CastConnect { protocol: String, id: String },
    /// Make this built-in radio station the source; the engine resolves it and looks after it.
    /// `public`: it came from a public directory and never leads to a private address.
    Station { url: String, name: String, public: bool },
    /// Ask the player's server syncer to sync this server id.
    SyncServer(i64),
    /// Enable or disable a music server on the player.
    SetServerEnabled(i64, bool),
    /// Remove a music server and its credentials via the player.
    RemoveServer(i64),
    /// Rate a library or catalog item (stars 0..=5).
    Rate { kind: String, id: i64, stars: i32 },
    /// Mark or unmark a library item as favorite.
    SetFavorite { kind: String, key: String, on: bool },
    /// Forward a server setup step to the player's facade.
    ServerSetup(chilpa_chiltuipa_remote::ServerSetupCmd),
    /// Add library tracks to a music-server playlist.
    AddToPlaylist { playlist: i64, tracks: Vec<i64> },
    /// A playlist of a music server, deleted there.
    DeletePlaylist(i64),
}

/// Where an enqueued track goes. `After` is an index in the queue as it is when the engine is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnqueueAt {
    Next,
    Later,
    After(usize),
}

/// A command about the queue. Entries are named by their place in the queue as the engine has it
/// now (the host looked it up from the model just after observing). A track is a library id, or a
/// number the engine gave out itself ([`Engine::intern`], from `1 << 63` up).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueCmd {
    Enqueue { tracks: Vec<u64>, at: EnqueueAt },
    /// Replace the queue with these tracks and start the one at `start` (checked against `tracks`).
    PlayTracks { tracks: Vec<u64>, start: usize },
    /// Start the entry at this index.
    PlayIndex(usize),
    /// Remove the entries at these indexes (ascending, no repeats).
    Remove(Vec<usize>),
    /// Move the entry at `from` to just after the one at `after` (`None`: to the front).
    Move { from: usize, after: Option<usize> },
    Clear,
    /// Save the queue under this name.
    SaveAs(String),
}

/// Why the engine did not do a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// This engine does not do that (answered `unsupported`).
    Unsupported,
    /// The thing named (a setting, an output) is not known (answered `not_found`).
    NotFound,
    /// It tried and failed (answered `internal`).
    Failed,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Unsupported => f.write_str("the engine does not do that"),
            EngineError::NotFound => f.write_str("the engine does not know that"),
            EngineError::Failed => f.write_str("the engine failed"),
        }
    }
}

impl std::error::Error for EngineError {}

/// What [`crate::Host::start`] takes to make the engine: the engine itself, or a `Result` of it.
pub trait IntoEngine {
    type Engine: Engine;
    fn into_engine(self) -> Result<Self::Engine, EngineError>;
}

impl<E: Engine> IntoEngine for E {
    type Engine = E;
    fn into_engine(self) -> Result<E, EngineError> {
        Ok(self)
    }
}

impl<E: Engine> IntoEngine for Result<E, EngineError> {
    type Engine = E;
    fn into_engine(self) -> Result<E, EngineError> {
        self
    }
}

/// The engine behind the player. After a call to [`Engine::player`] or [`Engine::queue`] that returned
/// `Ok`, [`Engine::observe`] must already show the result (a new queue entry, a new volume): the host
/// observes right after the call and answers the window from that, so a result that shows a moment later is
/// seen as a second change and a window that asks twice may see an old state. It is made on the host's loop thread by the factory given to
/// [`crate::Host::start`] and never leaves it, so it need not be `Send` (Chilpa's facade is not).
pub trait Engine: 'static {
    /// The engine's state now. Called every 250 ms while something plays, at most once a second
    /// otherwise, and around every command.
    fn observe(&mut self) -> Observed;
    fn player(&mut self, cmd: PlayerCmd) -> Result<(), EngineError>;
    fn queue(&mut self, cmd: QueueCmd) -> Result<(), EngineError>;
    /// Plays or queues hits of a service (`act` is `play`, `queue`, `next` or `later`, already checked by the host). An engine
    /// with no services says `Unsupported`. No default: an engine that wraps another must forward it.
    fn found(&mut self, act: &str, rows: Vec<chilpa_chiltuipa_remote::FoundCard>) -> Result<(), EngineError>;
    /// Writes the queue and settings so that the next player starts where this one stopped.
    fn save(&mut self) -> Result<(), EngineError>;
    /// The revision of the library; it goes up when the library changes under a window's lists.
    fn library_rev(&mut self) -> u64;
    /// A number for an entry that is not a library track, from a path a window sent as `path:...`
    /// (the same number for the same path). `None`: the path cannot be used.
    fn intern(&mut self, path: &str) -> Option<u64>;
    /// The text of a track number the engine gave out; the host asks for new queue entries only.
    fn text(&mut self, track: u64) -> Option<ObservedText>;
    /// Called by the loop every time round, before it looks at the engine, so that an engine that
    /// needs to be run now and then (the facade advances tracks in `poll`) is.
    fn tick(&mut self);
    /// Ask the engine's artist network for artists similar to `artist`. Returns `(names, loading)`.
    fn similar_artists(&mut self, _artist: &str) -> Result<(Vec<String>, bool), EngineError> {
        Err(EngineError::Unsupported)
    }
    /// Whether the engine is busy with work that has not reached `Playing` yet (such as a radio
    /// station resolving or reconnecting), so the host must not end on `EndIfIdle` or the quiet timer.
    fn busy(&mut self) -> bool {
        false
    }
}
