//! The built-in station that is the source of the music (#340): which one, its stream and relay,
//! stop and start, the step to the next or previous saved station, and joining again after a break.
//!
//! It lives where the music is made: in a window that plays by itself, or in the player process,
//! which `:detach` hands it to. A window of a player only shows what the player says.
//!
//! Nothing here makes a sound: [`Order`] tells the caller what to do with its facade. Network work
//! runs on a background thread, so no call waits.

use crate::radio::{self, RadioError, Reconnect, Resolved, Station, Stations, MAX_RETRIES};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

enum Job {
    Resolved { gen: u64, request_url: String, result: Result<Resolved, RadioError> },
}

/// What the caller does with the sound.
#[derive(Debug, PartialEq, Eq)]
pub enum Order {
    /// Open this address (the loopback relay).
    Open(String),
    Stop,
}

/// What one look did.
#[derive(Debug, Default)]
pub struct Turn {
    pub changed: bool,
    pub order: Option<Order>,
    pub said: Option<String>,
}

/// The station that is the source.
pub(crate) struct ActiveRadio {
    pub(crate) station: Station,
    pub(crate) playing_url: String,
    pub(crate) stopped: bool,
    pub(crate) was_playing: bool,
    pub(crate) reconnect: Reconnect,
    pub(crate) last_error: String,
    /// True once `playing_url` is the resolved stream, not the playlist address.
    pub(crate) resolved: bool,
    /// The station's own address was a private one when it was last resolved.
    pub(crate) private: bool,
    /// Path of whatever played before this station started, until playback leaves it.
    pub(crate) previous_path: String,
    /// Address handed to the facade: the loopback relay.
    pub(crate) wire_url: String,
    /// When the facade was last asked to open the stream.
    pub(crate) connect_started: Option<Instant>,
}

/// The station, its relay and the background resolving.
pub struct RadioState {
    tell: Sender<Job>,
    told: Receiver<Job>,
    pub(crate) active: Option<ActiveRadio>,
    pub(crate) resolving: bool,
    resolve_gen: u64,
    pub(crate) relay: Option<radio::PlayRelay>,
}

impl Default for RadioState {
    fn default() -> Self {
        let (tell, told) = channel();
        RadioState { tell, told, active: None, resolving: false, resolve_gen: 0, relay: None }
    }
}

impl RadioState {
    /// Makes `station` the source and starts to resolve it. `previous_path` is what plays now.
    pub fn play(&mut self, station: Station, previous_path: String) {
        let url = station.url.clone();
        let name = station.name.clone();
        self.active = Some(ActiveRadio {
            station,
            playing_url: url.clone(),
            stopped: false,
            was_playing: false,
            reconnect: Reconnect::default(),
            last_error: String::new(),
            resolved: false,
            private: false,
            previous_path,
            wire_url: String::new(),
            connect_started: None,
        });
        self.spawn_resolve(url, name);
    }

    fn spawn_resolve(&mut self, url: String, hint: String) {
        self.resolve_gen = self.resolve_gen.wrapping_add(1);
        let gen = self.resolve_gen;
        self.resolving = true;
        let tell = self.tell.clone();
        let _ = std::thread::Builder::new().name("chiltuipa-radio".into()).spawn(move || {
            let result = radio::resolve_address(&url, &hint);
            let _ = tell.send(Job::Resolved { gen, request_url: url, result });
        });
    }

    fn drop_resolve(&mut self) {
        self.resolve_gen = self.resolve_gen.wrapping_add(1);
        self.resolving = false;
        self.relay = None;
    }

    /// Something else is the source now.
    pub fn clear(&mut self) {
        self.drop_resolve();
        self.active = None;
    }

    /// The station's own address while a built-in station is the source.
    pub fn url(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.station.url.as_str())
    }

    pub fn name(&self) -> Option<String> {
        self.active.as_ref().map(|a| a.station.display_name())
    }

    /// True while the station sounds or is on its way to: a stop is what the user means then.
    pub fn busy(&self, playing: bool) -> bool {
        self.active.as_ref().is_some_and(|a| {
            !a.stopped && (playing || self.resolving || a.connect_started.is_some() || a.reconnect.next_at.is_some())
        })
    }

    /// The listener's stop: no joining again.
    pub fn stop(&mut self) {
        if let Some(active) = &mut self.active {
            active.stopped = true;
            active.connect_started = None;
            active.reconnect.on_user_stop();
            self.drop_resolve();
        }
    }

    /// Joins the station anew after a stop or a failure.
    pub fn start(&mut self) {
        let Some(active) = &mut self.active else { return };
        let url = active.station.url.clone();
        let name = active.station.display_name();
        active.stopped = false;
        active.was_playing = false;
        active.last_error.clear();
        active.reconnect.reset();
        active.resolved = false;
        self.spawn_resolve(url, name);
    }

    /// Stop or start, with the line that says which.
    pub fn toggle(&mut self, playing: bool) -> (Option<Order>, String) {
        let Some(name) = self.name() else { return (None, String::new()) };
        if self.busy(playing) {
            let connecting = !playing;
            self.stop();
            if connecting {
                (Some(Order::Stop), chilpa_i18n::t("Stopped connecting to radio station."))
            } else {
                (Some(Order::Stop), chilpa_i18n::t_args("Stopped {}.", &[&name]))
            }
        } else {
            self.start();
            (None, chilpa_i18n::t_args("Connecting to {}.", &[&name]))
        }
    }

    /// The saved station `dir` places from the one that is the source.
    pub fn neighbour(&self, saved: &Stations, dir: isize) -> Option<Station> {
        let url = self.url()?;
        let len = saved.items.len();
        if len == 0 {
            return None;
        }
        let next = match saved.items.iter().position(|s| s.url == url) {
            Some(i) => (i as isize + dir).rem_euclid(len as isize) as usize,
            None if dir >= 0 => 0,
            None => len - 1,
        };
        saved.items.get(next).cloned()
    }

    /// The loopback relay for the resolved stream; a failure stops the station and says why.
    fn open(&mut self, url: &str) -> Result<String, String> {
        let Some(active) = &mut self.active else { return Err(String::new()) };
        self.relay = None;
        match radio::PlayRelay::start(&active.station.url, url, active.private) {
            Ok(relay) => {
                let wire = relay.local_url().to_string();
                self.relay = Some(relay);
                active.was_playing = false;
                active.connect_started = Some(Instant::now());
                active.playing_url = url.to_string();
                active.wire_url = wire.clone();
                Ok(wire)
            }
            Err(err) => {
                let msg = err.to_string();
                active.stopped = true;
                active.last_error = msg.clone();
                Err(msg)
            }
        }
    }

    /// Whether `path` is the station's own stream, and not what played before it.
    pub fn on_stream(&self, path: &str) -> bool {
        self.active.as_ref().is_some_and(|a| {
            path == a.playing_url || path == a.station.url || (!a.wire_url.is_empty() && path == a.wire_url)
        })
    }

    /// Lets the station go when something else plays (queue advance, media key, another client). The track
    /// that played when the station started does not count.
    pub fn follow(&mut self, path: &str) {
        if self.resolving || path.is_empty() || path.starts_with("player:") {
            return;
        }
        let on_stream = self.on_stream(path);
        let Some(active) = &mut self.active else { return };
        let kept = on_stream
            || (!active.previous_path.is_empty() && path == active.previous_path)
            || (active.resolved && path.starts_with("http://127.0.0.1:"));
        if !kept {
            self.active = None;
            self.relay = None;
        } else if path == active.playing_url || path == active.station.url {
            active.previous_path.clear();
        }
    }

    /// Takes up what was resolved, lets go of a station something else replaced, and joins a broken one
    /// again. `playing`, `error` and `path` are what the facade says now.
    pub fn tick(&mut self, playing: bool, error: &str, path: &str) -> Turn {
        let mut turn = Turn::default();
        while let Ok(Job::Resolved { gen, request_url, result }) = self.told.try_recv() {
            turn.changed = true;
            if gen != self.resolve_gen || !self.resolving {
                continue;
            }
            self.resolving = false;
            let same = self.active.as_ref().is_some_and(|a| !a.stopped && (a.station.url == request_url || a.playing_url == request_url));
            if same {
                self.resolved(result, &mut turn);
            }
        }
        self.follow(path);
        let Some(active) = &mut self.active else { return turn };
        if playing {
            active.was_playing = true;
            active.connect_started = None;
            active.reconnect.attempts = 0;
            active.reconnect.next_at = None;
            active.reconnect.exhausted = false;
            return turn;
        }
        if active.stopped || self.resolving {
            return turn;
        }
        let connecting = active.connect_started.is_some_and(|at| at.elapsed() < radio::PROBE_TIMEOUT) && error.is_empty();
        let broke = !error.is_empty() || active.was_playing || active.connect_started.is_some() || active.reconnect.next_at.is_some();
        if connecting || !broke {
            return turn;
        }
        if !error.is_empty() && !radio::classify_error(error).is_retryable() {
            active.stopped = true;
            let msg = radio::classify_error(error).to_string();
            active.last_error = msg.clone();
            turn.said = Some(msg);
            turn.changed = true;
            return turn;
        }
        let now = Instant::now();
        if let Some(attempt) = active.reconnect.on_drop(now) {
            active.connect_started = None;
            turn.said = Some(chilpa_i18n::t_args("Connection lost; trying again ({} of {}).", &[&attempt.to_string(), &MAX_RETRIES.to_string()]));
            turn.changed = true;
        } else if active.reconnect.take_due(now) {
            active.resolved = false;
            active.was_playing = false;
            let (url, name) = (active.station.url.clone(), active.station.display_name());
            turn.said = Some(chilpa_i18n::t_args("Reconnecting to {}.", &[&name]));
            self.spawn_resolve(url, name);
            turn.changed = true;
        } else if active.reconnect.exhausted {
            active.stopped = true;
            let name = active.station.display_name();
            let msg = chilpa_i18n::t_args("Could not reconnect to {} after {} tries.", &[&name, &MAX_RETRIES.to_string()]);
            active.last_error = msg.clone();
            turn.said = Some(msg);
            turn.order = Some(Order::Stop);
            turn.changed = true;
        }
        turn
    }

    fn resolved(&mut self, result: Result<Resolved, RadioError>, turn: &mut Turn) {
        let Some(active) = &mut self.active else { return };
        match result {
            Ok(resolved) => {
                if active.station.name.is_empty() {
                    active.station.name = resolved.name.clone();
                }
                active.last_error.clear();
                active.resolved = true;
                active.private = resolved.private;
                match self.open(&resolved.url) {
                    Ok(wire) => {
                        turn.order = Some(Order::Open(wire));
                        turn.said = Some(chilpa_i18n::t_args("Playing radio: {}.", &[&resolved.name]));
                    }
                    Err(msg) => turn.said = Some(msg),
                }
            }
            Err(err) => {
                if active.reconnect.attempts > 0 && err.is_retryable() {
                    if let Some(attempt) = active.reconnect.on_drop(Instant::now()) {
                        active.last_error = err.to_string();
                        turn.said = Some(chilpa_i18n::t_args("Connection lost; trying again ({} of {}).", &[&attempt.to_string(), &MAX_RETRIES.to_string()]));
                    } else {
                        active.stopped = true;
                        let name = active.station.display_name();
                        let msg = chilpa_i18n::t_args("Could not reconnect to {} after {} tries.", &[&name, &MAX_RETRIES.to_string()]);
                        active.last_error = msg.clone();
                        turn.said = Some(msg);
                        turn.order = Some(Order::Stop);
                    }
                } else {
                    let msg = err.to_string();
                    active.stopped = true;
                    active.last_error = msg.clone();
                    turn.said = Some(msg);
                }
            }
        }
    }
}

#[cfg(test)]
impl RadioState {
    /// Stands in for the resolving thread: the answer for the request that is open.
    pub(crate) fn answer(&self, request_url: &str, stale: u64, result: Result<Resolved, RadioError>) {
        let _ = self.tell.send(Job::Resolved { gen: self.resolve_gen - stale, request_url: request_url.into(), result });
    }
}
