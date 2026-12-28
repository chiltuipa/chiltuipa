//! The desktop's media controls under this program's own name.
//!
//! The facade starts Chilpa's own MPRIS server inside `start_services`, and that one is called
//! "Chilpa" on the lock screen. This program starts the rest of the services itself (see `main`) and
//! puts `chilpa-chiltuipa-media` on the bus as `chiltuipa`. Everything that ties it to the app lives here.

use crate::app::{App, Playing};
use chilpa_chiltuipa_media::{Command, Handle, Identity, Status, Track};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// The last part of the bus name: `org.mpris.MediaPlayer2.chiltuipa`.
pub const BUS_NAME: &str = "chiltuipa";
/// What the lock screen and the media widget call the program.
pub const IDENTITY: &str = "Chiltuipa";
/// The desktop file the shell reads the icon from, without `.desktop`.
pub const DESKTOP_ENTRY: &str = "io.github.chiltuipa.Chiltuipa";

/// The longest title, artist or album told to the desktop, in characters.
const TEXT_MAX: usize = 256;
/// The longest cover address told to the desktop, in bytes.
const URL_MAX: usize = 2048;
/// How far the position may be from where playback would have put it before it counts as a seek.
const JUMP: f64 = 2.0;

/// What the desktop is told. `Handle` is the one that matters; tests put a recorder in its place.
pub trait Desk {
    fn set_track(&self, track: &Track);
    fn set_status(&self, status: Status, position: Option<Duration>);
    fn set_volume(&self, volume: f64);
    fn seeked(&self, position: Duration);
}

impl Desk for Handle {
    fn set_track(&self, track: &Track) {
        Handle::set_track(self, track);
    }
    fn set_status(&self, status: Status, position: Option<Duration>) {
        Handle::set_status(self, status, position);
    }
    fn set_volume(&self, volume: f64) {
        Handle::set_volume(self, volume);
    }
    fn seeked(&self, position: Duration) {
        Handle::seeked(self, position);
    }
}

/// The server, what it was last told and what the desktop asked for since.
pub struct Media<D: Desk = Handle> {
    desk: D,
    asked: Receiver<Command>,
    told: Option<Told>,
}

struct Told {
    track: Track,
    status: Status,
    volume: f64,
    seconds: f64,
    at: Instant,
}

/// Who this program is to the desktop.
pub fn identity() -> Identity {
    Identity { name: BUS_NAME.into(), identity: IDENTITY.into(), desktop_entry: DESKTOP_ENTRY.into() }
}

/// Puts the program on the desktop's media controls. `None` where there are none.
pub fn start() -> Option<Media> {
    let (tell, asked) = channel();
    let desk = chilpa_chiltuipa_media::start(identity(), move |command| {
        let _ = tell.send(command);
    })?;
    Some(Media { desk, asked, told: None })
}

/// The key action a command of the desktop stands for, with its arguments. The same ones the keys run.
/// `None` for a volume that is not a number.
pub fn action(command: &Command) -> Option<(&'static str, Value)> {
    Some(match command {
        Command::Play => ("playback.play", json!({})),
        Command::Pause | Command::Stop => ("playback.pause", json!({})),
        Command::PlayPause => ("playback.toggle", json!({})),
        Command::Next => ("playback.next", json!({})),
        Command::Previous => ("playback.prev", json!({})),
        Command::SeekBy(us) => ("playback.seek", json!({"relative": true, "value": *us as f64 / 1e6})),
        Command::SetPosition(us) => ("playback.seek", json!({"value": *us as f64 / 1e6})),
        Command::SetVolume(v) if v.is_finite() => ("playback.volume", json!({"value": (v.clamp(0.0, 1.0) * 100.0).round()})),
        Command::SetVolume(_) => return None,
    })
}

/// Text from a tag, safe to put on the session bus: no control characters, cut at `TEXT_MAX`.
fn text(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_control()).take(TEXT_MAX).collect()
}

/// The address of a cover that is a file here. Anything else (a web address, a relative path, a
/// path too long) is no cover: only an absolute local path is told, percent-encoded.
fn cover(path: &str) -> Option<String> {
    if path.is_empty() || path.chars().any(char::is_control) || !std::path::Path::new(path).is_absolute() {
        return None;
    }
    let url = url::Url::from_file_path(path).ok()?.to_string();
    (url.len() <= URL_MAX).then_some(url)
}

/// What plays, as the desktop shows it.
pub fn track(now: &Playing) -> Track {
    Track {
        title: text(&now.title),
        artist: text(&now.artist),
        album: text(&now.album),
        length: (now.total.is_finite() && now.total > 0.0 && now.total < 1e9).then(|| Duration::from_secs_f64(now.total)),
        art_url: cover(&now.artwork),
    }
}

/// Whether it plays.
pub fn status(now: &Playing) -> Status {
    match (now.playing, now.paused) {
        (true, false) => Status::Playing,
        (true, true) => Status::Paused,
        _ if !now.path.is_empty() => Status::Paused,
        _ => Status::Stopped,
    }
}

impl<D: Desk> Media<D> {
    /// A server that is told through `desk` and asked through `asked`.
    pub fn with(desk: D, asked: Receiver<Command>) -> Self {
        Media { desk, asked, told: None }
    }

    /// Does what the desktop asked, through `run`, and tells it what changed. Called on each tick.
    pub fn sync_with(&mut self, now: &Playing, volume: f64, at: Instant, run: &mut dyn FnMut(&str, &Value)) {
        while let Ok(command) = self.asked.try_recv() {
            if let Some((name, args)) = action(&command) {
                run(name, &args);
            }
        }
        let (track, status) = (track(now), status(now));
        let seconds = if now.seconds.is_finite() { now.seconds.max(0.0) } else { 0.0 };
        let position = Duration::from_secs_f64(seconds);
        let Some(before) = &self.told else {
            self.desk.set_track(&track);
            self.desk.set_status(status, Some(position));
            self.desk.set_volume(volume);
            self.told = Some(Told { track, status, volume, seconds, at });
            return;
        };
        let moved = before.track != track;
        if moved {
            self.desk.set_track(&track);
        }
        if moved || before.status != status {
            self.desk.set_status(status, Some(position));
        } else if before.status == Status::Playing {
            let expected = before.seconds + at.saturating_duration_since(before.at).as_secs_f64();
            if (seconds - expected).abs() > JUMP {
                self.desk.seeked(position);
            }
        } else if (seconds - before.seconds).abs() > JUMP {
            self.desk.seeked(position);
        }
        if before.volume != volume {
            self.desk.set_volume(volume);
        }
        self.told = Some(Told { track, status, volume, seconds, at });
    }
}

impl Media {
    /// The same on the app: its transport and volume, its actions.
    pub fn sync(&mut self, app: &mut App) {
        let now = app.now.clone();
        let volume = f64::from(app.volume.percent) / 100.0;
        let mut asked = Vec::new();
        self.sync_with(&now, volume, Instant::now(), &mut |name, args| asked.push((name.to_string(), args.clone())));
        for (name, args) in asked {
            app.run(&name, &args);
        }
    }
}
