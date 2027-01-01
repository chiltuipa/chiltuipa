//! The built-in station that is the source of the music (#340): which one, its stream and relay,
//! stop and start, the step to the next or previous saved station, and joining again after a break.
//!
//! It lives where the music is made: in a window that plays by itself, or in the player process,
//! which `:detach` hands it to. A window of a player only shows what the player says.
//!
//! Nothing here makes a sound: [`Order`] tells the caller what to do with its facade. Network work
//! runs on a background thread, so no call waits.

use crate::radio::{self, RadioError, Reconnect, Resolved, Station, Stations, MAX_RETRIES};
use crate::station_cast::{CastEvent, CastPhase, CastSnapshot, CastTarget, SpeakerRadio, StartSpec};
use chilpa_chiltuipa_outputs::CastStatus;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

enum Job {
    Resolved { gen: u64, request_url: String, public: bool, result: Result<Resolved, RadioError> },
}

/// Seconds of a station's sound after which the next break is a new one with all its tries.
const STEADY: f64 = 10.0;

/// How long a speaker that was given to other music goes on with the station when none is on its way.
const HANDED_FOR: Duration = Duration::from_secs(1);

/// How long the end of the program waits for the speakers to be stopped.
const GOODBYE: Duration = Duration::from_secs(2);

/// What the facade says at one look.
#[derive(Clone, Copy, Debug, Default)]
pub struct Heard<'a> {
    pub playing: bool,
    /// How much of the stream has sounded; the facade says "playing" from the launch on, before any sound.
    pub seconds: f64,
    pub error: &'a str,
    pub path: &'a str,
    /// "Stop after this track" was set on what played (as it was before the facade was polled, which takes it away).
    pub last: bool,
    /// The speaker Chilpa plays on, by its name.
    pub speaker: Option<&'a str>,
    /// That speaker has not taken the song yet: the facade says "playing" from the moment it was asked for.
    pub loading: bool,
}

/// Whether what plays is marked as the last one.
pub fn is_last(api: &chilpa_api::Chilpa) -> bool {
    api.stop_after() == Some(api.now_playing().index)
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
    /// The stream may be on the listener's own network, as it was resolved last.
    pub(crate) private: bool,
    /// The station was public once: it stays so until the listener starts it again. One from a public directory
    /// ([`Station::public`]) is public from the start and always.
    pub(crate) public: bool,
    /// Path of whatever played before this station started, until playback leaves it.
    pub(crate) previous_path: String,
    /// Address handed to the facade: the loopback relay.
    pub(crate) wire_url: String,
    /// When the facade was last asked to open the stream.
    pub(crate) connect_started: Option<Instant>,
    /// HLS segments already delivered for this station across reconnects.
    pub(crate) hls_cursor: std::sync::Arc<std::sync::Mutex<radio::HlsCursor>>,
    /// Last resolved stream details (reused when moving between computer and speaker).
    pub(crate) last_resolved: Option<Resolved>,
}

impl ActiveRadio {
    /// It was asked for and has not played yet.
    fn is_new(&self) -> bool {
        !self.resolved && self.reconnect.attempts == 0
    }
}

/// The station, its relay and the background resolving.
pub struct RadioState {
    tell: Sender<Job>,
    told: Receiver<Job>,
    pub(crate) active: Option<ActiveRadio>,
    pub(crate) resolving: bool,
    resolve_gen: u64,
    resolve_cancel: Option<radio::ResolveCancel>,
    pub(crate) relay: Option<radio::PlayRelay>,
    /// The station that plays until a new one is there, and whether it was being joined again. It is the source
    /// again when the new one fails.
    before: Option<(ActiveRadio, bool)>,
    /// The station that failed last: next and previous go on from it, or they would never get past it.
    failed: Option<String>,
    /// A relay's address was handed to the facade, so it may be in the queue.
    pub(crate) opened: bool,
    /// Remember stations, and which one is on, in `chiltuipa/last-radio.json`.
    persist: bool,
    /// The station that was on in the last run was looked for; that happens once.
    left_seen: bool,
    /// `last-radio.json` may still name a station that was on.
    noted: bool,
    /// Network speaker chosen while a radio station is active (`chiltuipa` owns the session).
    pub(crate) cast_target: Option<CastTarget>,
    pub(crate) cast_session: Option<SpeakerRadio>,
    cast_connect_delay: Duration,
    cast_initial_volume: Option<f64>,
    cast_last_title: String,
    cast_last_vol_rev: u64,
    cast_last_error: String,
    pub(crate) cast_switching: bool,
    /// The address of the station the speaker was told to play last: the title and the format it reports are that one's.
    cast_station: String,
    /// Sessions that still stop their speaker, by its output id. That can take seconds, so nothing here waits for them:
    /// the next session on the same speaker does, on its own thread.
    cast_leaving: Vec<(String, JoinHandle<()>)>,
    /// The session of a speaker that was given to Chilpa for other music, until that music plays.
    cast_handed: Option<(SpeakerRadio, Instant)>,
    /// A speaker that is for Chilpa as soon as the last session on it has ended.
    cast_parked: Option<CastTarget>,
    /// The path of the music that was started for that speaker and is paused until it is there; empty when other music
    /// was asked for since.
    pub music_waits: Option<String>,
}


impl Default for RadioState {
    fn default() -> Self {
        let (tell, told) = channel();
        RadioState {
            tell,
            told,
            active: None,
            resolving: false,
            resolve_gen: 0,
            resolve_cancel: None,
            relay: None,
            before: None,
            failed: None,
            opened: false,
            persist: false,
            left_seen: false,
            noted: false,
            cast_target: None,
            cast_session: None,
            cast_connect_delay: Duration::ZERO,
            cast_initial_volume: None,
            cast_last_title: String::new(),
            cast_last_vol_rev: 0,
            cast_last_error: String::new(),
            cast_switching: false,
            cast_station: String::new(),
            cast_leaving: Vec::new(),
            cast_handed: None,
            cast_parked: None,
            music_waits: None,
        }
    }
}

impl RadioState {
    /// A [`RadioState`] that remembers stations, and which one is on, in `chiltuipa/last-radio.json`.
    pub fn persisting() -> Self {
        RadioState { persist: true, noted: true, ..Default::default() }
    }

    /// True when the active station was restored from the kept queue and has not been joined live yet.
    pub fn is_restored_stopped(&self) -> bool {
        self.active.as_ref().is_some_and(|a| a.stopped && !a.was_playing && !a.resolved)
    }

    /// The first look after the start brings the station of the last run back, as a stopped one and without connecting
    /// to it; every later call does nothing. `path` is what Chilpa's queue stands on, `live` whether Chilpa knows that
    /// as a station of its own (its radio plugin), which stays Chilpa's. `kept` is whether the listener lets Chilpa keep
    /// the queue: without that no station comes back either.
    ///
    /// Returns an address that must leave Chilpa's queue now: an earlier version left the station's own there, which
    /// Chilpa takes for a paused file and would play itself, without the lookup and the relay.
    #[must_use]
    pub fn restore_left(&mut self, path: &str, live: bool, quiet: bool, kept: bool, saved: impl FnOnce() -> Stations) -> Option<String> {
        if !self.persist || std::mem::replace(&mut self.left_seen, true) || self.active.is_some() || !quiet || live {
            return None;
        }
        let mut last = radio::load_last();
        let bare = radio::is_station_url(path).then(|| path.to_string());
        // Chilpa stands on other music: another program put that there after the station, and it is what was on last.
        if bare.is_none() && !path.is_empty() {
            return None;
        }
        let url = bare.clone().or_else(|| last.on.clone().filter(|_| kept))?;
        if bare.is_some() {
            last.on = bare.clone();
            let _ = radio::save_last(&last);
        }
        let station = radio::station_for(&url, &saved(), &last);
        let mut reconnect = Reconnect::default();
        reconnect.on_user_stop();
        let public = station.public;
        self.active = Some(ActiveRadio {
            playing_url: station.url.clone(),
            station,
            stopped: true,
            was_playing: false,
            reconnect,
            last_error: String::new(),
            resolved: false,
            private: false,
            public,
            previous_path: String::new(),
            wire_url: String::new(),
            connect_started: None,
            hls_cursor: std::sync::Arc::new(std::sync::Mutex::new(radio::HlsCursor::default())),
            last_resolved: None,
        });
        bare
    }

    /// Makes `station` the source and starts to resolve it. `previous_path` is what plays now.
    pub fn play(&mut self, station: Station, previous_path: String) {
        let url = station.url.clone();
        let name = station.name.clone();
        let public = station.public;
        if self.persist {
            let remembered = station.clone();
            let _ = radio::update_last(|last| last.remember_station(&remembered));
        }
        self.failed = None;
        match self.active.take() {
            // Another one was on its way: what plays is still what played before that.
            Some(old) if old.is_new() && !old.stopped => {}
            Some(old) if !old.stopped => self.before = Some((old, self.resolving)),
            _ => self.before = None,
        }
        self.active = Some(ActiveRadio {
            station,
            playing_url: url.clone(),
            stopped: false,
            was_playing: false,
            reconnect: Reconnect::default(),
            last_error: String::new(),
            resolved: false,
            private: false,
            public,
            previous_path,
            wire_url: String::new(),
            connect_started: None,
            hls_cursor: std::sync::Arc::new(std::sync::Mutex::new(radio::HlsCursor::default())),
            last_resolved: None,
        });
        self.spawn_resolve(url, name, public);
    }

    fn spawn_resolve(&mut self, url: String, hint: String, mut public: bool) {
        if let Some(prev) = self.resolve_cancel.take() {
            prev.cancel();
        }
        let cancel = radio::ResolveCancel::new();
        self.resolve_cancel = Some(cancel.clone());
        self.resolve_gen = self.resolve_gen.wrapping_add(1);
        let gen = self.resolve_gen;
        self.resolving = true;
        let tell = self.tell.clone();
        let _ = std::thread::Builder::new().name("chiltuipa-radio".into()).spawn(move || {
            let result = radio::resolve_address_stoppable(&url, &hint, &mut public, &cancel);
            let _ = tell.send(Job::Resolved { gen, request_url: url, public, result });
        });
    }

    fn drop_resolve(&mut self) {
        if let Some(cancel) = self.resolve_cancel.take() {
            cancel.cancel();
        }
        self.resolve_gen = self.resolve_gen.wrapping_add(1);
        self.resolving = false;
        self.relay = None;
        self.before = None;
        self.failed = None;
    }

    /// Something else is the source now.
    pub fn clear(&mut self) {
        self.none_on();
        self.drop_resolve();
        self.drop_cast();
        self.active = None;
    }

    /// Remembers that no station is on, whichever was the last one.
    fn none_on(&mut self) {
        if std::mem::take(&mut self.noted) && self.persist {
            let _ = radio::update_last(|last| last.on = None);
        }
    }

    /// The program ends: the relay and speaker session go, and the station is remembered as the one that was on.
    /// The one place that waits for a speaker, and not for long: after this nobody is left to stop it.
    pub fn leave(&mut self) {
        self.drop_resolve();
        self.drop_cast();
        self.active = None;
        self.cast_parked = None;
        if let Some((session, _)) = self.cast_handed.take() {
            self.say_goodbye(session);
        }
        let end = Instant::now() + GOODBYE;
        while self.cast_leaving.iter().any(|(_, worker)| !worker.is_finished()) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.cast_leaving.clear();
    }

    /// Whether a speaker is still to be stopped before the program may end.
    pub fn speakers_to_stop(&self) -> bool {
        self.cast_active() || self.cast_handed.is_some() || self.cast_leaving.iter().any(|(_, worker)| !worker.is_finished())
    }

    /// Ends a session without waiting for its speaker.
    fn say_goodbye(&mut self, session: SpeakerRadio) {
        let id = session.target().output_id;
        self.cast_leaving.retain(|(_, worker)| !worker.is_finished());
        if let Some(worker) = session.let_go() {
            self.cast_leaving.push((id, worker));
        }
    }

    /// The session that still says goodbye to this speaker.
    fn leaving(&mut self, output_id: &str) -> Option<JoinHandle<()>> {
        self.cast_leaving.retain(|(_, worker)| !worker.is_finished());
        let at = self.cast_leaving.iter().rposition(|(id, _)| id == output_id)?;
        Some(self.cast_leaving.remove(at).1)
    }

    fn drop_cast(&mut self) {
        if let Some(session) = self.cast_session.take() {
            self.say_goodbye(session);
        }
        self.cast_target = None;
        self.cast_connect_delay = Duration::ZERO;
        self.cast_initial_volume = None;
        self.cast_last_title.clear();
        self.cast_last_vol_rev = 0;
        self.cast_last_error.clear();
        self.cast_switching = false;
    }

    pub fn cast_active(&self) -> bool {
        self.cast_target.is_some()
    }

    pub fn cast_last_error(&self) -> &str {
        &self.cast_last_error
    }

    pub fn clear_cast_error(&mut self) {
        self.cast_last_error.clear();
    }

    pub fn cast_connecting(&self) -> bool {
        self.cast_session
            .as_ref()
            .is_some_and(|s| matches!(s.snapshot().phase, CastPhase::Connecting))
    }

    /// What the speaker says. While the next station is looked for it still plays the one before, whose song title and
    /// format are not the next one's.
    pub fn cast_snapshot(&self) -> Option<CastSnapshot> {
        let mut snap = self.cast_session.as_ref().map(SpeakerRadio::snapshot)?;
        if self.url() != Some(self.cast_station.as_str()) {
            snap.stream_title.clear();
            snap.mime.clear();
        }
        Some(snap)
    }

    pub fn cast_playing(&self) -> bool {
        self.cast_session
            .as_ref()
            .is_some_and(|s| matches!(s.snapshot().phase, CastPhase::Playing))
    }

    pub fn cast_paused(&self) -> bool {
        self.cast_target.is_some()
            && !self.resolving
            && self.cast_session.as_ref().map_or(
                self.active.as_ref().is_some_and(|a| a.stopped),
                |s| matches!(s.snapshot().phase, CastPhase::Paused | CastPhase::Stopped),
            )
    }

    pub fn cast_status(&self) -> Option<CastStatus> {
        if let Some(session) = &self.cast_session {
            return Some(session.snapshot().to_cast_status());
        }
        // A speaker Chilpa waits for stays the chosen one all the time.
        let target = self.cast_target.as_ref().or(self.cast_parked.as_ref())?;
        Some(CastStatus {
            active: true,
            searching: false,
            offline: chilpa_stream::network::current().offline,
            chosen_id: target.output_id.clone(),
            name: target.device.name.clone(),
            protocol: target.device.kind.title(),
            state: if self.resolving || self.cast_parked.is_some() { chilpa_i18n::t("Connecting…") } else { chilpa_i18n::t("Paused") },
            connecting: self.resolving || self.cast_parked.is_some(),
            ..Default::default()
        })
    }

    pub fn cast_set_volume(&self, level: f64) {
        if let Some(session) = &self.cast_session {
            session.set_volume(level);
        }
    }

    pub fn cast_set_muted(&self, muted: bool) {
        if let Some(session) = &self.cast_session {
            session.set_muted(muted);
        }
    }

    /// Switches radio playback onto `target` without leaving a gap in the speaker choice.
    /// If already playing locally on `PlayRelay`, keeps local audio running until the speaker connects.
    pub fn switch_to_speaker(
        &mut self,
        target: CastTarget,
        wait_for_chilpa_disconnect: bool,
        initial_volume: Option<f64>,
    ) -> Result<(), String> {
        if self
            .cast_target
            .as_ref()
            .is_some_and(|t| t.output_id == target.output_id)
            && self.cast_session.is_some()
        {
            return Ok(());
        }
        self.cast_parked = None;
        if let Some(prev) = self.cast_session.take() {
            self.say_goodbye(prev);
        }
        self.cast_target = Some(target);
        self.cast_connect_delay = if wait_for_chilpa_disconnect {
            Duration::from_millis(120)
        } else {
            Duration::ZERO
        };
        self.cast_initial_volume = initial_volume;
        self.cast_last_error.clear();
        self.cast_switching = true;
        if let Some((raw_url, resolved)) = self
            .active
            .as_ref()
            .filter(|a| !a.stopped)
            .and_then(|a| a.last_resolved.clone().map(|r| (a.station.url.clone(), r)))
        {
            self.start_or_reload_cast(raw_url, resolved, true);
        }
        Ok(())
    }

    /// Gives the station's speaker to Chilpa, which is about to play other music there; the caller connects it. The
    /// speaker is not stopped here, because that stop could come after the other music has begun: the session is held
    /// until the speaker has taken the music, and stops the station when it does not (see [`RadioState::tick`]). When
    /// the speaker is still busy with the station, `None`: it is Chilpa's once that has ended
    /// ([`RadioState::speaker_free`]), and until then the music waits.
    pub fn take_speaker_for_chilpa(&mut self) -> Option<CastTarget> {
        self.cast_connect_delay = Duration::ZERO;
        self.cast_initial_volume = None;
        self.cast_last_title.clear();
        self.cast_last_vol_rev = 0;
        self.cast_switching = false;
        // Also the same song again waits again. What waits now still goes on when nothing else starts.
        if let Some(song) = &mut self.music_waits {
            song.clear();
        }
        let target = self.cast_target.take()?;
        match self.cast_session.take() {
            Some(session) if session.is_calm() => {
                session.hold();
                self.cast_handed = Some((session, Instant::now()));
                return Some(target);
            }
            Some(session) => self.say_goodbye(session),
            None => {}
        }
        if self.cast_leaving.iter().any(|(id, worker)| *id == target.output_id && !worker.is_finished()) {
            self.cast_parked = Some(target);
            return None;
        }
        Some(target)
    }

    /// Whether Chilpa still waits for a speaker the station leaves.
    pub fn speaker_waits(&self) -> bool {
        self.cast_parked.is_some()
    }

    /// The speaker Chilpa waits for, once the last session on it has ended.
    pub fn speaker_free(&mut self) -> Option<CastTarget> {
        let id = &self.cast_parked.as_ref()?.output_id;
        if self.cast_leaving.iter().any(|(leaving, worker)| leaving == id && !worker.is_finished()) {
            return None;
        }
        self.cast_parked.take()
    }

    /// A station is asked for again before Chilpa got its speaker: the speaker is still the station's. True when it was
    /// so; other music that began on this computer meanwhile is the caller's to stop.
    pub fn reclaim_speaker(&mut self) -> bool {
        let Some(target) = self.cast_parked.take() else { return false };
        self.cast_target = Some(target);
        self.cast_switching = true;
        true
    }

    /// Another output was chosen: Chilpa waits for no speaker any more.
    pub fn unpark_speaker(&mut self) {
        self.cast_parked = None;
    }

    /// Stops a speaker that was given to other music which will not come.
    pub fn stop_handed(&mut self) {
        if let Some((session, _)) = self.cast_handed.take() {
            self.say_goodbye(session);
        }
    }

    /// A song that was only asked for does not end the station: Chilpa may refuse its format or fail to read it, and
    /// says nothing to a Chromecast or a BluOS player then.
    fn look_after_handed(&mut self, playing: bool, speaker: Option<&str>, loading: bool) {
        let Some((session, since)) = &self.cast_handed else { return };
        let there = speaker.is_some_and(|name| name == session.target().device.name);
        if there && loading {
            return;
        }
        if there && playing {
            if let Some((session, _)) = self.cast_handed.take() {
                session.release();
            }
        } else if since.elapsed() >= HANDED_FOR {
            self.stop_handed();
        }
    }

    /// Disconnects any active speaker session and resumes the station locally when moving back
    /// to a computer audio output.
    pub fn leave_speaker_to_local(&mut self) -> Option<Order> {
        self.cast_parked = None;
        if let Some(session) = self.cast_session.take() {
            self.say_goodbye(session);
        }
        self.cast_target = None;
        self.cast_connect_delay = Duration::ZERO;
        self.cast_initial_volume = None;
        self.cast_last_title.clear();
        self.cast_last_vol_rev = 0;
        self.cast_switching = false;
        let should_play = self.active.as_ref().is_some_and(|a| !a.stopped);
        if should_play && self.relay.is_none() {
            if let Some(resolved) = self.active.as_ref().and_then(|a| a.last_resolved.clone()) {
                if let Ok(wire) = self.open(&resolved.url) {
                    return Some(Order::Open(wire));
                }
            }
            if let Some(active) = &self.active {
                let (url, name, public) = (active.station.url.clone(), active.station.display_name(), active.public);
                self.spawn_resolve(url, name, public);
            }
        }
        None
    }

    fn note_persisted_on(&mut self) {
        if self.persist {
            if let Some(active) = &self.active {
                let remembered = active.station.clone();
                let _ = radio::update_last(|last| {
                    last.remember_station(&remembered);
                    last.on = Some(remembered.url.clone());
                });
                self.noted = true;
            }
        }
    }

    fn start_or_reload_cast(&mut self, raw_url: String, resolved: Resolved, is_switch: bool) {
        let Some(target) = self.cast_target.clone() else { return };
        let artwork = self
            .active
            .as_ref()
            .and_then(|a| radio::check_logo_url(a.station.url.trim(), a.station.logo.trim()))
            .unwrap_or_default();
        self.note_persisted_on();
        self.cast_station.clone_from(&raw_url);
        let spec = StartSpec {
            raw_url,
            resolved: resolved.clone(),
            artwork,
            initial_volume: self.cast_initial_volume.take(),
            connect_delay: std::mem::take(&mut self.cast_connect_delay),
            is_switch,
        };
        if let Some(active) = &mut self.active {
            active.resolved = true;
            active.was_playing = false;
            active.connect_started = Some(Instant::now());
            active.playing_url = resolved.url.clone();
            active.last_resolved = Some(resolved);
        }
        self.before = None;
        if let Some(session) = &mut self.cast_session {
            if !matches!(session.snapshot().phase, CastPhase::Failed) {
                session.load_station(spec);
                return;
            }
        }
        if let Some(prev) = self.cast_session.take() {
            self.say_goodbye(prev);
        }
        self.stop_handed();
        let before = self.leaving(&target.output_id);
        self.cast_session = Some(SpeakerRadio::start(target, spec, before));
    }

    fn poll_cast(&mut self, turn: &mut Turn) -> bool {
        let Some(session) = &self.cast_session else { return false };
        let ev = session.take_event();
        let snap = session.snapshot();
        if snap.stream_title != self.cast_last_title || snap.speaker_volume_rev != self.cast_last_vol_rev {
            self.cast_last_title = snap.stream_title;
            self.cast_last_vol_rev = snap.speaker_volume_rev;
            turn.changed = true;
        }
        if matches!(snap.phase, CastPhase::Playing) && self.relay.is_some() {
            self.relay = None;
            self.cast_switching = false;
            self.cast_last_error.clear();
            turn.order = Some(Order::Stop);
            turn.changed = true;
        } else if matches!(snap.phase, CastPhase::Playing) {
            self.cast_switching = false;
            self.cast_last_error.clear();
        }
        match ev {
            Some(CastEvent::Refused(msg)) => {
                if let Some(session) = self.cast_session.take() {
                    self.say_goodbye(session);
                }
                self.cast_target = None;
                self.cast_switching = false;
                self.cast_last_error = msg.clone();
                if self.relay.is_some() {
                    turn.said = Some(msg);
                    turn.changed = true;
                } else if let Some(url) = self.active.as_ref().and_then(|a| a.last_resolved.as_ref().map(|r| r.url.clone())) {
                    match self.open(&url) {
                        Ok(wire) => {
                            turn.order = Some(Order::Open(wire));
                            turn.said = Some(msg);
                        }
                        Err(err) => {
                            if let Some(active) = &mut self.active {
                                active.stopped = true;
                                active.last_error = err.to_string();
                            }
                            turn.said = Some(format!("{msg} {err}"));
                        }
                    }
                    turn.changed = true;
                } else if let Some(active) = &self.active {
                    let (url, name, public) = (active.station.url.clone(), active.station.display_name(), active.public);
                    self.spawn_resolve(url, name, public);
                    turn.said = Some(msg);
                    turn.changed = true;
                }
                true
            }
            Some(CastEvent::ConnectFailed(msg)) => {
                if let Some(session) = self.cast_session.take() {
                    self.say_goodbye(session);
                }
                self.cast_target = None;
                self.cast_switching = false;
                self.cast_last_error = msg.clone();
                if self.relay.is_none() {
                    if let Some(active) = &mut self.active {
                        active.stopped = true;
                        active.last_error = msg.clone();
                    }
                }
                turn.said = Some(msg);
                turn.changed = true;
                true
            }
            Some(CastEvent::Gone(msg)) => {
                if let Some(session) = self.cast_session.take() {
                    self.say_goodbye(session);
                }
                self.cast_target = None;
                self.cast_switching = false;
                self.cast_last_error = msg.clone();
                if let Some(active) = &mut self.active {
                    active.stopped = true;
                    active.last_error = msg.clone();
                }
                turn.said = Some(msg);
                turn.changed = true;
                true
            }
            Some(CastEvent::VolumeError(msg)) => {
                turn.said = Some(msg);
                turn.changed = true;
                false
            }
            None => false,
        }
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
        let cast_busy = self
            .cast_session
            .as_ref()
            .is_some_and(|s| matches!(s.snapshot().phase, CastPhase::Connecting | CastPhase::Playing));
        self.active.as_ref().is_some_and(|a| {
            !a.stopped
                && (playing
                    || cast_busy
                    || self.resolving
                    // On a speaker its session says so: paused at the speaker is not on its way.
                    || (self.cast_session.is_none() && a.connect_started.is_some())
                    || a.reconnect.next_at.is_some())
        })
    }

    /// The listener's stop: no joining again.
    pub fn stop(&mut self) {
        self.cast_switching = false;
        if let Some(session) = &mut self.cast_session {
            session.pause();
        }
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
        let public = active.station.public;
        active.public = public;
        active.hls_cursor = std::sync::Arc::new(std::sync::Mutex::new(radio::HlsCursor::default()));
        self.before = None;
        self.failed = None;
        self.spawn_resolve(url, name, public);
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
        let url = self.failed.as_deref().or(self.url())?;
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

    /// The loopback relay for the resolved stream. The one that plays goes only when the new one is there.
    fn open(&mut self, url: &str) -> Result<String, RadioError> {
        let Some(active) = &mut self.active else { return Err(RadioError::BadUrl) };
        let relay = radio::PlayRelay::start_with_cursor(&active.station.url, url, active.private, active.hls_cursor.clone())?;
        let wire = relay.local_url().to_string();
        if self.persist {
            let remembered = active.station.clone();
            let _ = radio::update_last(|last| {
                last.remember_station(&remembered);
                last.on = Some(remembered.url.clone());
            });
            self.noted = true;
        }
        self.relay = Some(relay);
        self.before = None;
        self.opened = true;
        active.resolved = true;
        active.was_playing = false;
        active.connect_started = Some(Instant::now());
        active.playing_url = url.to_string();
        active.wire_url = wire.clone();
        Ok(wire)
    }

    /// Whether `path` is the station's own stream, and not what played before it.
    pub fn on_stream(&self, path: &str) -> bool {
        self.active.as_ref().is_some_and(|a| {
            path == a.playing_url || path == a.station.url || (!a.wire_url.is_empty() && path == a.wire_url)
        })
    }

    /// The listener chose other music while this station plays (`path` is what sounds): from now on also the track
    /// that played before the station ends it, should that be the one that comes.
    pub fn other_music_asked(&mut self, path: &str) {
        if self.on_stream(path) {
            if let Some(active) = &mut self.active {
                active.previous_path.clear();
            }
        }
    }

    /// Lets the station go when something else plays (queue advance, media key, another client). The track
    /// that played when the station started does not count.
    pub fn follow(&mut self, path: &str) {
        if self.resolving || path.is_empty() || path.starts_with("player:") {
            return;
        }
        let on_stream = self.on_stream(path);
        let Some(active) = &mut self.active else { return self.none_on() };
        let kept = on_stream
            || (!active.previous_path.is_empty() && path == active.previous_path)
            || (active.resolved && path.starts_with("http://127.0.0.1:"));
        if !kept {
            self.clear();
        } else if path == active.playing_url || path == active.station.url {
            active.previous_path.clear();
        }
    }

    /// Takes up what was resolved, lets go of a station something else replaced, and joins a broken one
    /// again. A stop that was asked for is no break: the caller says those with [`RadioState::stop`].
    pub fn tick(&mut self, heard: Heard) -> Turn {
        let Heard { playing, seconds, error, path, last, speaker, loading } = heard;
        let mut turn = Turn::default();
        self.look_after_handed(playing, speaker, loading);
        if self.poll_cast(&mut turn) {
            return turn;
        }
        while let Ok(Job::Resolved { gen, request_url, public, result }) = self.told.try_recv() {
            turn.changed = true;
            if gen != self.resolve_gen || !self.resolving {
                continue;
            }
            self.resolving = false;
            let same = self.active.as_ref().is_some_and(|a| !a.stopped && (a.station.url == request_url || a.playing_url == request_url));
            // The queue may have gone on to its next track while the station was looked for: that one plays before it now.
            let before = !path.is_empty() && !self.on_stream(path);
            if let (true, Some(active)) = (same, &mut self.active) {
                if before && !active.resolved {
                    active.previous_path = path.to_string();
                }
                active.public |= public;
                self.resolved(result, playing, &mut turn);
            }
        }
        // The stream is only being opened: what was heard until now, an old error too, is not about it.
        if matches!(turn.order, Some(Order::Open(_))) {
            return turn;
        }
        self.follow(path);
        if self.cast_session.is_some() {
            return turn;
        }
        let Some(active) = &mut self.active else { return turn };
        if playing {
            // While a new station is on its way this is what played before it.
            if !self.resolving {
                active.was_playing = true;
                active.connect_started = None;
                active.reconnect.next_at = None;
                active.reconnect.exhausted = false;
                if seconds >= STEADY {
                    active.reconnect.attempts = 0;
                }
            }
            return turn;
        }
        if active.stopped || self.resolving {
            return turn;
        }
        if last && active.was_playing {
            self.stop();
            turn.changed = true;
            return turn;
        }
        let relay_err = self.relay.as_ref().and_then(radio::PlayRelay::last_error);
        let connecting = active.connect_started.is_some_and(|at| at.elapsed() < radio::PROBE_TIMEOUT)
            && error.is_empty()
            && relay_err.is_none();
        let broke = !error.is_empty()
            || relay_err.is_some()
            || active.was_playing
            || active.connect_started.is_some()
            || active.reconnect.next_at.is_some();
        if connecting || !broke {
            return turn;
        }
        let classified = relay_err.or_else(|| (!error.is_empty()).then(|| radio::classify_error(error)));
        if let Some(fatal) = classified.filter(|e| !e.is_retryable()) {
            active.stopped = true;
            let msg = fatal.to_string();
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
            let public = active.public;
            turn.said = Some(chilpa_i18n::t_args("Reconnecting to {}.", &[&name]));
            self.spawn_resolve(url, name, public);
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

    fn resolved(&mut self, result: Result<Resolved, RadioError>, playing: bool, turn: &mut Turn) {
        let Some(active) = &mut self.active else { return };
        match result {
            Ok(resolved) => {
                if active.station.name.is_empty() {
                    let origin_host = radio::station_host(&active.station.url);
                    let final_host = radio::station_host(&resolved.url);
                    if !resolved.name.is_empty() && resolved.name != origin_host && resolved.name != final_host {
                        active.station.name = resolved.name.clone();
                        if self.persist {
                            let remembered = active.station.clone();
                            let _ = radio::update_last(|last| last.remember_station(&remembered));
                        }
                    }
                }
                active.last_error.clear();
                active.private = resolved.private;
                active.last_resolved = Some(resolved.clone());
                let raw_url = active.station.url.clone();
                if self.cast_target.is_some() {
                    let is_switch = self.cast_switching;
                    self.start_or_reload_cast(raw_url, resolved.clone(), is_switch);
                    turn.said = Some(chilpa_i18n::t_args("Playing radio: {}.", &[&resolved.name]));
                } else {
                    match self.open(&resolved.url) {
                        Ok(wire) => {
                            turn.order = Some(Order::Open(wire));
                            turn.said = Some(chilpa_i18n::t_args("Playing radio: {}.", &[&resolved.name]));
                        }
                        Err(err) => self.fail(err, playing, turn),
                    }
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
                    self.fail(err, playing, turn);
                }
            }
        }
    }

    /// A station that cannot be opened. One that never played leaves what plays alone: the station before it, or
    /// the other music, is the source as it was. With nothing else to hear it stays, so that Space tries it again.
    fn fail(&mut self, err: RadioError, playing: bool, turn: &mut Turn) {
        let msg = err.to_string();
        turn.said = Some(msg.clone());
        let Some(active) = &mut self.active else { return };
        if active.reconnect.attempts == 0 && (playing || self.before.is_some()) {
            self.failed = Some(active.station.url.clone());
            let before = self.before.take();
            self.active = before.map(|(station, joining)| {
                if joining {
                    self.spawn_resolve(station.station.url.clone(), station.station.display_name(), station.public);
                }
                station
            });
            return;
        }
        active.stopped = true;
        active.last_error = msg;
    }
}

#[cfg(test)]
impl RadioState {
    /// Stands in for the resolving thread: the answer for the request that is open.
    pub(crate) fn answer(&self, request_url: &str, stale: u64, result: Result<Resolved, RadioError>) {
        let _ = self.tell.send(Job::Resolved { gen: self.resolve_gen - stale, request_url: request_url.into(), public: matches!(&result, Ok(r) if !r.private), result });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    fn settled(radio: &mut RadioState) -> Turn {
        let end = Instant::now() + Duration::from_secs(10);
        while radio.resolving {
            let turn = radio.tick(Heard::default());
            if turn.said.is_some() {
                return turn;
            }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(10));
        }
        Turn::default()
    }

    #[test]
    fn a_track_that_ends_while_a_station_is_looked_for_does_not_take_its_place() {
        let mut radio = RadioState::default();
        // An address on this machine where nothing listens: only the answer below counts.
        let url = "http://127.0.0.1:9/live";
        radio.play(Station::new("New", url, "", "").unwrap(), "/music/1 Dew.wav".into());
        radio.resolve_gen += 1;
        let heard = |path| Heard { playing: true, path, ..Default::default() };
        // The queue goes on to its next track before the answer is in.
        radio.tick(heard("/music/2 Fern.wav"));
        radio.answer(url, 0, Ok(Resolved { url: "https://radio.example/live".into(), name: "New".into(), content_type: "audio/mpeg".into(), private: false }));
        assert!(matches!(radio.tick(heard("/music/2 Fern.wav")).order, Some(Order::Open(_))));
        assert_eq!(radio.url(), Some(url), "the station is still the source");
        // What is chosen after that is the source.
        radio.tick(heard("/music/3 Lark.wav"));
        assert_eq!(radio.url(), None);
    }

    #[test]
    fn an_error_from_before_the_station_is_not_taken_for_its_own() {
        for error in ["none of that can be played: the blacklist hides it", "HTTP 404 Not Found"] {
            let mut radio = RadioState::default();
            let url = "http://127.0.0.1:9/live";
            radio.play(Station::new("New", url, "", "").unwrap(), String::new());
            radio.resolve_gen += 1;
            radio.answer(url, 0, Ok(Resolved { url: "https://radio.example/live".into(), name: "New".into(), content_type: "audio/mpeg".into(), private: false }));
            let turn = radio.tick(Heard { error, ..Default::default() });
            assert!(matches!(turn.order, Some(Order::Open(_))), "{error}");
            assert!(turn.said.as_ref().is_some_and(|said| said.contains("Playing radio")), "{error}: {:?}", turn.said);
            let active = radio.active.as_ref().unwrap();
            assert!(!active.stopped && active.reconnect.attempts == 0 && active.reconnect.next_at.is_none(), "{error}");
        }
    }

    /// A stream on this machine, and how often it was asked.
    fn home_server() -> (String, Arc<AtomicUsize>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/live", listener.local_addr().unwrap().port());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                let _ = stream.read(&mut [0u8; 1024]);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        (url, asked)
    }

    #[test]
    fn a_station_from_the_search_is_held_to_the_same_address_rule_each_time_it_is_played() {
        let (url, asked) = home_server();
        let found = Station { public: true, ..Station::new("Found", &url, "", "").unwrap() };
        let mut radio = RadioState::default();
        radio.play(found.clone(), String::new());
        assert_eq!(settled(&mut radio).said, Some(RadioError::Refused.to_string()));
        radio.start();
        assert_eq!(settled(&mut radio).said, Some(RadioError::Refused.to_string()), "after a stop");
        // Next and previous, and the station of the last run.
        let mut saved = Stations::default();
        saved.add(found.clone()).unwrap();
        let next = radio.neighbour(&Stations::parse(&saved.to_json()), 1).unwrap();
        radio.play(next, String::new());
        assert_eq!(settled(&mut radio).said, Some(RadioError::Refused.to_string()), "next");
        let mut last = radio::LastRadio::default();
        last.remember_station(&found);
        let back = radio::station_for(&url, &Stations::default(), &radio::LastRadio::parse(&last.to_json()));
        radio.play(back, String::new());
        assert_eq!(settled(&mut radio).said, Some(RadioError::Refused.to_string()), "the last run");
        assert_eq!(asked.load(Ordering::SeqCst), 0, "no request is made");
        // The same address from the listener is their own.
        radio.play(Station::new("Mine", &url, "", "").unwrap(), String::new());
        assert!(matches!(settled(&mut radio).order, Some(Order::Open(_))));
        assert!(asked.load(Ordering::SeqCst) > 0);
    }

    #[test]
    fn a_station_that_was_public_is_not_joined_again_at_a_private_address_until_it_is_started_again() {
        let (url, asked) = home_server();
        let mut radio = RadioState::default();
        radio.play(Station::new("Moved", &url, "", "").unwrap(), String::new());
        // The first answer said: public (its own lookup, at that time, gave an address outside).
        radio.resolve_gen += 1;
        radio.answer(&url, 0, Ok(Resolved { url: "https://radio.example/live".into(), name: "Moved".into(), content_type: "audio/mpeg".into(), private: false }));
        assert!(matches!(radio.tick(Heard::default()).order, Some(Order::Open(_))));
        std::thread::sleep(Duration::from_millis(300));
        let before = asked.load(Ordering::SeqCst);
        // It breaks, and its name now leads inside.
        let active = radio.active.as_mut().unwrap();
        (active.was_playing, active.connect_started) = (true, None);
        assert!(radio.tick(Heard::default()).said.unwrap().contains("1 of 3"));
        radio.active.as_mut().unwrap().reconnect.next_at = Some(Instant::now());
        assert!(radio.tick(Heard::default()).said.unwrap().contains("Reconnecting"));
        assert_eq!(settled(&mut radio).said, Some(RadioError::Refused.to_string()));
        assert_eq!(asked.load(Ordering::SeqCst), before, "a private address was asked");
        // The listener starts it: their own station at home.
        radio.start();
        assert!(matches!(settled(&mut radio).order, Some(Order::Open(_))));
        assert!(asked.load(Ordering::SeqCst) > before);
    }

    #[test]
    fn stopping_during_resolve_aborts_in_flight_playlist_body_read_promptly() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/slow.m3u8", listener.local_addr().unwrap().port());
        let (accepted_tx, accepted_rx) = std::sync::mpsc::channel::<()>();
        let (closed_tx, closed_rx) = std::sync::mpsc::channel::<()>();
        let srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.read(&mut [0u8; 512]);
                // Send playlist headers with no Content-Length and hold the body open.
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\n\r\n#EXTM3U\n");
                let _ = s.flush();
                let _ = accepted_tx.send(());
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = s.read(&mut [0u8; 16]);
                let _ = closed_tx.send(());
            }
        });

        let mut radio = RadioState::default();
        radio.play(Station::new("Stuck HLS", &url, "", "").unwrap(), String::new());
        accepted_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let t0 = Instant::now();
        radio.stop();
        closed_rx.recv_timeout(Duration::from_millis(600)).expect("stop did not abort in-flight resolve");
        assert!(t0.elapsed() < Duration::from_millis(600), "stop took {:?}", t0.elapsed());
        srv.join().unwrap();
    }

    #[test]
    fn radio_stream_paused_when_output_vanishes_reconnects_live_on_one_toggle() {
        let mut radio = RadioState::default();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/live.mp3", listener.local_addr().unwrap().port());
        let srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.set_nonblocking(false);
                let _ = s.read(&mut [0u8; 512]);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n");
                let _ = s.flush();
            }
        });
        radio.play(Station::new("Example Radio", &url, "", "").unwrap(), String::new());
        let _ = settled(&mut radio);
        // Simulate external pause after output disappears: playback is no longer advancing, and `active.stopped` is still false.
        if let Some(active) = &mut radio.active {
            active.connect_started = None;
            active.reconnect.next_at = None;
            active.was_playing = true;
        }
        assert!(!radio.busy(false));
        let (order, said) = radio.toggle(false);
        assert_eq!(order, None, "toggle after pause should reconnect live, not stop");
        assert_eq!(said, "Connecting to Example Radio.");
        radio.stop();
        let _ = srv.join();
    }
}
