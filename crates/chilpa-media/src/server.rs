//! The server, on `mpris-server`, on a thread of its own; what the player says arrives over a
//! channel and what the desktop asks goes out through a callback.

use crate::{Command, Identity, Status, Track};
use mpris_server::zbus::{self, fdo};
use mpris_server::{
    LoopStatus, Metadata, PlaybackRate, PlaybackStatus, PlayerInterface, Property, RootInterface,
    Server, Signal, Time, TrackId, Volume,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Each track gets its own `mpris:trackid`, which is how clients see a track change.
static TRACKS: AtomicU64 = AtomicU64::new(1);

struct State {
    metadata: Metadata,
    status: PlaybackStatus,
    volume: Volume,
    /// The last position told, and when: a read extrapolates while playing.
    position: Time,
    stamped: Instant,
}

enum Update {
    Metadata(Metadata),
    Status(PlaybackStatus, Option<Time>),
    Volume(Volume),
    Seeked(Time),
}

/// What the program tells the server; each call is a channel send that never blocks.
pub struct Handle {
    tx: async_channel::Sender<Update>,
}

fn micros(time: Duration) -> Time {
    Time::from_micros(i64::try_from(time.as_micros()).unwrap_or(i64::MAX))
}

impl Handle {
    /// The track that plays now.
    pub fn set_track(&self, track: &Track) {
        let id = TRACKS.fetch_add(1, Ordering::Relaxed);
        let trackid = TrackId::try_from(format!("/io/github/aclater/media/track/{id}"))
            .unwrap_or(TrackId::NO_TRACK);
        let mut metadata = Metadata::builder()
            .trackid(trackid)
            .title(track.title.clone());
        if !track.artist.is_empty() {
            metadata = metadata.artist([track.artist.clone()]);
        }
        if !track.album.is_empty() {
            metadata = metadata.album(track.album.clone());
        }
        if let Some(length) = track.length {
            metadata = metadata.length(micros(length));
        }
        if let Some(url) = &track.art_url {
            metadata = metadata.art_url(url.clone());
        }
        let _ = self.tx.try_send(Update::Metadata(metadata.build()));
    }

    /// Whether it plays, and where it is when that is known.
    pub fn set_status(&self, status: Status, position: Option<Duration>) {
        let status = match status {
            Status::Playing => PlaybackStatus::Playing,
            Status::Paused => PlaybackStatus::Paused,
            Status::Stopped => PlaybackStatus::Stopped,
        };
        let _ = self
            .tx
            .try_send(Update::Status(status, position.map(micros)));
    }

    /// The volume, 0.0 to 1.0.
    pub fn set_volume(&self, volume: f64) {
        let _ = self.tx.try_send(Update::Volume(volume.clamp(0.0, 1.0)));
    }

    /// A jump in the track (a seek): clients stop counting on from where they were.
    pub fn seeked(&self, position: Duration) {
        let _ = self.tx.try_send(Update::Seeked(micros(position)));
    }
}

struct Mpris {
    identity: Identity,
    on_command: Arc<dyn Fn(Command) + Send + Sync>,
    state: Arc<Mutex<State>>,
}

impl Mpris {
    fn tell(&self, command: Command) {
        (self.on_command)(command);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl RootInterface for Mpris {
    async fn raise(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn quit(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn set_fullscreen(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn identity(&self) -> fdo::Result<String> {
        Ok(self.identity.identity.clone())
    }
    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok(self.identity.desktop_entry.clone())
    }
    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![])
    }
    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![])
    }
}

impl PlayerInterface for Mpris {
    async fn next(&self) -> fdo::Result<()> {
        self.tell(Command::Next);
        Ok(())
    }
    async fn previous(&self) -> fdo::Result<()> {
        self.tell(Command::Previous);
        Ok(())
    }
    async fn pause(&self) -> fdo::Result<()> {
        self.tell(Command::Pause);
        Ok(())
    }
    async fn play_pause(&self) -> fdo::Result<()> {
        self.tell(Command::PlayPause);
        Ok(())
    }
    async fn stop(&self) -> fdo::Result<()> {
        self.tell(Command::Stop);
        Ok(())
    }
    async fn play(&self) -> fdo::Result<()> {
        self.tell(Command::Play);
        Ok(())
    }
    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        self.tell(Command::SeekBy(offset.as_micros()));
        Ok(())
    }
    async fn set_position(&self, _: TrackId, position: Time) -> fdo::Result<()> {
        self.tell(Command::SetPosition(position.as_micros()));
        Ok(())
    }
    async fn open_uri(&self, _: String) -> fdo::Result<()> {
        Ok(())
    }
    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(self.state().status)
    }
    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(LoopStatus::None)
    }
    async fn set_loop_status(&self, _: LoopStatus) -> zbus::Result<()> {
        Ok(())
    }
    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn set_rate(&self, _: PlaybackRate) -> zbus::Result<()> {
        Ok(())
    }
    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn set_shuffle(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(self.state().metadata.clone())
    }
    async fn volume(&self) -> fdo::Result<Volume> {
        Ok(self.state().volume)
    }
    async fn set_volume(&self, volume: Volume) -> zbus::Result<()> {
        self.tell(Command::SetVolume(volume.clamp(0.0, 1.0)));
        Ok(())
    }
    async fn position(&self) -> fdo::Result<Time> {
        let state = self.state();
        let elapsed = if state.status == PlaybackStatus::Playing {
            i64::try_from(state.stamped.elapsed().as_micros()).unwrap_or(0)
        } else {
            0
        };
        Ok(Time::from_micros(
            state.position.as_micros().saturating_add(elapsed),
        ))
    }
    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

async fn apply(server: &Server<Mpris>, state: &Mutex<State>, update: Update) {
    // The state is changed in a block of its own: the lock is never held across an await.
    let property = {
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match update {
            Update::Metadata(metadata) => {
                state.metadata = metadata.clone();
                Ok(Property::Metadata(metadata))
            }
            Update::Status(status, position) => {
                // A status change with no position still re-anchors, so a pause does not keep counting.
                let elapsed = i64::try_from(state.stamped.elapsed().as_micros()).unwrap_or(0);
                let was_playing = state.status == PlaybackStatus::Playing;
                state.position = position.unwrap_or_else(|| {
                    Time::from_micros(state.position.as_micros().saturating_add(if was_playing {
                        elapsed
                    } else {
                        0
                    }))
                });
                state.stamped = Instant::now();
                state.status = status;
                Ok(Property::PlaybackStatus(status))
            }
            Update::Volume(volume) => {
                state.volume = volume;
                Ok(Property::Volume(volume))
            }
            Update::Seeked(position) => {
                state.position = position;
                state.stamped = Instant::now();
                Err(position)
            }
        }
    };
    match property {
        Ok(property) => {
            let _ = server.properties_changed([property]).await;
        }
        Err(position) => {
            let _ = server.emit(Signal::Seeked { position }).await;
        }
    }
}

/// Starts the server on a thread of its own, under `org.mpris.MediaPlayer2.<name>`. `None` when
/// the thread cannot start; a name that cannot be registered is written to stderr and the program
/// goes on without media controls.
pub fn start(
    identity: Identity,
    on_command: impl Fn(Command) + Send + Sync + 'static,
) -> Option<Handle> {
    let (tx, rx) = async_channel::unbounded::<Update>();
    let on_command: Arc<dyn Fn(Command) + Send + Sync> = Arc::new(on_command);
    let name = identity.name.clone();
    std::thread::Builder::new()
        .name("chilpa-media".into())
        .spawn(move || {
            pollster::block_on(async move {
                let state = Arc::new(Mutex::new(State {
                    metadata: Metadata::new(),
                    status: PlaybackStatus::Stopped,
                    volume: 1.0,
                    position: Time::ZERO,
                    stamped: Instant::now(),
                }));
                let imp = Mpris { identity, on_command, state: state.clone() };
                let server = match Server::new(&name, imp).await {
                    Ok(server) => server,
                    Err(why) => {
                        eprintln!("chilpa-media: org.mpris.MediaPlayer2.{name} could not be registered: {why}");
                        return;
                    }
                };
                while let Ok(update) = rx.recv().await {
                    apply(&server, &state, update).await;
                }
            });
        })
        .ok()?;
    Some(Handle { tx })
}
