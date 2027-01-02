//! Where the music is made: by the window's own facade, or by a player process the window is a
//! client of. Every call in `app/` that plays, queues, steers the transport or reads the queue
//! goes through the methods of `App` in this file and nowhere else.
//!
//! Invariants: with `Own` each method is exactly the facade call it replaces; the guard in
//! `tests/playback_guard.rs` fails when another file of `app/` or `ui.rs` calls one of those
//! facade methods itself.

use super::state::{Item, Page, Rows};
use super::App;
use chilpa_api::{Chilpa, Leads, Repeat, TrackEntry};
use super::remote::Remote;
use crate::player::client::RemotePlayer;
use chilpa_chiltuipa_remote::Cmd;
use chilpa_chiltuipa_timers::{Seen, SpeakerStop, Told};
use serde_json::Value;
use std::time::Instant;

/// Who makes the sound.
pub enum Playback {
    /// This window's own facade, as before the player existed.
    Own,
    /// A player process makes the sound; the window's own facade never plays.
    Remote(Box<Remote>),
}

impl Playback {
    pub fn remote(player: RemotePlayer) -> Playback {
        Playback::Remote(Box::new(Remote::new(player)))
    }
}

/// The facade's own stop went to this speaker, or none is chosen. From here on its answer is watched for; an error of
/// before does not count.
pub(crate) fn speaker_told(api: &mut Chilpa, stop: &mut SpeakerStop, now: Instant) -> Option<String> {
    let name = chilpa_chiltuipa_open::plain(&api.cast_destination()?, MAX_SPEAKER_NAME);
    stop.tell(name.clone(), now);
    forget_cast_error(api);
    Some(name)
}

/// A stopped speaker has no place to jump to: nothing is sent, and the facade lets its last error go.
fn forget_cast_error(api: &mut Chilpa) {
    if api.cast_destination().is_some() && !api.now_playing().playing {
        api.seek(0.0);
    }
}

/// Looks whether the speaker took the stop at the end of the timer, and tells it again when it refused. The sentence
/// for the listener when it never took it.
pub(crate) fn look_at_speaker(api: &mut Chilpa, stop: &mut SpeakerStop, now: Instant) -> Option<String> {
    if !stop.is_waiting() {
        return None;
    }
    let (playing, failed) = { let now = api.now_playing(); (now.playing, !now.error.is_empty()) };
    // Chilpa forgets what a Chromecast plays with the first stop, whatever it answered: a second one is not sent.
    let deaf = failed && (api.cast_destination().is_none() || cast_is_chromecast(api));
    match stop.look(now, Seen { playing, failed, deaf }) {
        Told::Rest => None,
        Told::Again => {
            api.stop();
            forget_cast_error(api);
            None
        }
        Told::Refused(name) => {
            forget_cast_error(api);
            Some(chilpa_i18n::t_args("The speaker \"{}\" did not confirm the stop. It may still play.", &[&name]))
        }
    }
}

fn cast_is_chromecast(api: &Chilpa) -> bool {
    serde_json::from_str::<serde_json::Value>(&api.cast_json()).is_ok_and(|cast| cast["icon"] == "cast")
}

/// The longest name of a speaker in a notice.
const MAX_SPEAKER_NAME: usize = 80;

impl App {
    /// Plays a station's loopback relay with this window's own facade. A window of a player never
    /// comes here: the player resolves and plays its stations itself.
    pub fn play_radio_url(&mut self, url: &str) {
        if self.is_remote() {
            return;
        }
        let (device, exact) = self.api.chosen_output();
        self.api.play_url(url, &device, exact);
    }

    /// Stops this window's own facade without clearing `RadioState`.
    pub(super) fn stop_facade_for_radio(&mut self) {
        if !self.is_remote() {
            self.api.stop();
            if self.radio.cast_active() {
                crate::player::engine::forget_relay(&mut self.api);
            }
        }
    }

    /// Hands Chilpa's active speaker session over to `RadioState` before starting radio on it.
    pub(super) fn take_chilpa_speaker_for_radio(&mut self) -> Result<(), String> {
        if self.is_remote() || self.radio.cast_active() {
            return Ok(());
        }
        if self.radio.reclaim_speaker() {
            self.api.stop();
            return Ok(());
        }
        let Some(dest_name) = self.api.cast_destination() else {
            return Ok(());
        };
        let status = self.cast_status();
        let target = crate::station_cast::lookup_target(&status.chosen_id, &dest_name, &status.protocol)?;
        let initial_volume = Some(f64::from(self.volume.percent) / 100.0);
        self.api.stop();
        self.api.cast_disconnect();
        self.cast_pending = false;
        self.radio.switch_to_speaker(target, true, initial_volume)
    }

    /// Hands an active speaker radio session back to Chilpa before starting non-radio playback.
    pub(super) fn handoff_speaker_to_chilpa(&mut self) {
        if self.is_remote() {
            return;
        }
        if let Some(target) = self.radio.take_speaker_for_chilpa() {
            self.cast_pending = true;
            self.api.cast_connect_device(target.device);
        }
    }

    /// Connects Chilpa to the speaker it waited for, once the station has left it.
    pub(super) fn parked_speaker_tick(&mut self) -> bool {
        let connected = crate::player::engine::connect_waiting_speaker(&mut self.api, &mut self.radio);
        self.cast_pending |= connected;
        connected
    }

    /// Whether playback is currently directed to a network speaker (casting).
    pub fn casting_active(&self) -> bool {
        if self.is_remote() {
            self.remote_sound().is_some_and(|s| s.cast.active)
        } else {
            self.api.cast_destination().is_some() || self.radio.cast_active() || self.radio.speaker_waits()
        }
    }

    /// The id of the active local output (from the background player when remote, else this window's facade).
    pub(crate) fn active_output_id(&self) -> String {
        if self.is_remote() {
            self.remote_sound().map(|s| s.output_id).unwrap_or_default()
        } else {
            self.api.chosen_output().0
        }
    }

    /// Connects to a network speaker `(protocol, id)`, returning the remote request id when sent to a background player.
    pub(super) fn connect_speaker(&mut self, protocol: &str, id: &str) -> Result<Option<u64>, String> {
        if self.is_remote() {
            let req = self.tell_tracked(vec![chilpa_chiltuipa_remote::Cmd::CastConnect { protocol: protocol.to_string(), id: id.to_string() }])?;
            Ok(Some(req))
        } else if !id.is_empty() && self.radio.active.is_some() {
            // Also for the station of the last run, which has not been joined yet: it starts on this speaker.
            let full_id = chilpa_chiltuipa_outputs::speaker_id(protocol, id);
            let device = crate::station_cast::lookup_device(&full_id)?;
            let had_chilpa = self.api.cast_destination().is_some();
            if had_chilpa {
                self.api.cast_disconnect();
            }
            self.cast_pending = false;
            self.radio.switch_to_speaker(
                crate::station_cast::CastTarget { output_id: full_id, device },
                had_chilpa,
                Some(f64::from(self.volume.percent) / 100.0),
            )?;
            Ok(None)
        } else {
            self.radio.unpark_speaker();
            self.cast_pending = !id.is_empty();
            self.api.cast_connect(protocol, id);
            Ok(None)
        }
    }

    /// Starts or stops network speaker discovery while `:outputs` or `:output NAME` is active.
    pub(super) fn set_cast_watch(&mut self, open: bool) {
        if self.is_remote() {
            self.tell(vec![chilpa_chiltuipa_remote::Cmd::CastWatch { open }]);
        } else if open && !self.api.offline() {
            self.api.cast_picker(true);
            self.api.cast_discover();
        } else {
            self.api.cast_picker(false);
        }
    }

    pub fn play_from(&mut self, paths: &[String], start: usize) {
        if self.is_remote() {
            self.remote_play(paths, start);
            return;
        }
        self.handoff_speaker_to_chilpa();
        self.api.play_from(paths, start);
    }

    /// Plays these songs from the first as a list of their own; what the blacklist hides is left out (a theme of `--play`).
    pub fn play_paths(&mut self, paths: &[String]) {
        if self.is_remote() {
            self.remote_play(paths, 0);
            return;
        }
        self.handoff_speaker_to_chilpa();
        self.api.play_list(paths, false);
    }

    pub fn enqueue_here(&mut self, paths: &[String]) {
        if self.is_remote() {
            self.remote_add(paths, chilpa_chiltuipa_remote::At::Later);
            return;
        }
        self.api.enqueue_here(paths);
    }

    pub fn play_next_here(&mut self, paths: &[String]) {
        if self.is_remote() {
            self.remote_add(paths, chilpa_chiltuipa_remote::At::Next);
            return;
        }
        self.api.play_next_here(paths);
    }

    pub fn play_later_here(&mut self, paths: &[String]) {
        if self.is_remote() {
            self.remote_add(paths, chilpa_chiltuipa_remote::At::Later);
            return;
        }
        self.api.play_later_here(paths, "");
    }

    /// An action of a queue row (by its key), as `play` or the listen menu's own.
    pub fn row_action(&mut self, key: &str, act: &str) -> bool {
        if self.is_remote() {
            self.remote_row(key, act);
            return true;
        }
        if act == "play" {
            return self.play_row(key);
        }
        self.api.listen_row_action(key, act, "")
    }

    /// The queue page's commands: `next`, `previous`, `clear`, `saveNamed`, `play`.
    pub fn queue_order(&mut self, action: &str, target: &str, text: &str) {
        if self.is_remote() {
            let (cmd, from) = (action, self.current_item());
            match (cmd, from) {
                ("play", _) => self.tell(vec![Cmd::Play]),
                ("next", Some(from)) => self.tell(vec![Cmd::Next { from }]),
                ("previous", Some(from)) => self.tell(vec![Cmd::Previous { from }]),
                ("next", None) if self.radio_active_url().is_some() => self.tell(vec![Cmd::Next { from: 0 }]),
                ("previous", None) if self.radio_active_url().is_some() => self.tell(vec![Cmd::Previous { from: 0 }]),
                ("clear", _) if target.is_empty() => self.tell(vec![Cmd::Clear]),
                ("saveNamed", _) if !text.trim().is_empty() => self.tell(vec![Cmd::SaveQueue { name: text.trim().to_string() }]),
                ("next" | "previous", None) => {}
                _ => self.not_yet(),
            }
            return;
        }
        if let Some(why) = self.dj.holds_saving().filter(|_| action == "saveNamed") {
            self.notice = why;
            return;
        }
        if action == "next" {
            self.dj.before_next(&mut self.api);
        }
        self.api.listen_command(action, target, text);
        // The queue that was emptied may be another one than the station's.
        if action == "clear" && self.api.now_playing().path.is_empty() {
            self.radio.clear();
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.is_remote() {
            self.tell(vec![if paused { Cmd::Pause } else { Cmd::Play }]);
            return;
        }
        if self.radio.cast_active() {
            if paused {
                self.pending_tune = None;
                self.radio.stop();
            } else if !self.radio.busy(false) {
                self.radio.start();
            }
            return;
        }
        self.api.set_paused(paused);
    }

    /// Pause or play. The player decides which: this window's picture of it may be a moment old, and
    /// two quick presses must not both mean the same.
    pub fn toggle(&mut self) {
        if self.is_remote() {
            self.tell(vec![Cmd::Toggle]);
            return;
        }
        if self.radio.cast_active() {
            let _ = self.radio_toggle();
            return;
        }
        if self.server_watch.is_waiting() {
            // The music only waits for its server: the pause key ends that, the next press plays.
            self.server_watch.cancel();
            self.notice = chilpa_i18n::t("Stopped");
            return;
        }
        self.api.set_paused(self.now.playing && !self.now.paused);
    }

    /// The place and the length of what plays, in seconds.
    pub fn place(&self) -> (f64, f64) {
        if let Playback::Remote(r) = &self.playback {
            return (r.player.position() as f64 / 1000.0, self.now.total);
        }
        if let Some(heard) = self.dj_heard() {
            return (heard.seconds, heard.total);
        }
        let now = self.api.now_playing();
        (now.seconds, now.total_seconds)
    }

    pub fn seek(&mut self, seconds: f64) {
        if self.radio_active() || self.now.live {
            self.notice = chilpa_i18n::t("Cannot seek in live radio.");
            return;
        }
        if self.is_remote() {
            if let Some(item) = self.current_item() {
                self.tell(vec![Cmd::Seek { item, to_ms: (seconds.max(0.0) * 1000.0) as u64 }]);
            }
            return;
        }
        let second = self.dj.second(self.api.now_playing().index, seconds).unwrap_or(seconds);
        self.api.seek(second);
    }

    pub fn next(&mut self) {
        if self.is_remote() {
            if let Some(from) = self.current_item().or_else(|| self.remote_station_on().then_some(0)) {
                self.tell(vec![Cmd::Next { from }]);
            } else if self.radio_active_url().is_some() {
                self.tell(vec![Cmd::Next { from: 0 }]);
            }
            return;
        }
        self.dj.before_next(&mut self.api);
        self.api.next_track();
    }

    pub fn previous(&mut self) {
        if self.is_remote() {
            if let Some(from) = self.current_item().or_else(|| self.remote_station_on().then_some(0)) {
                self.tell(vec![Cmd::Previous { from }]);
            } else if self.radio_active_url().is_some() {
                self.tell(vec![Cmd::Previous { from: 0 }]);
            }
            return;
        }
        let (device, exact) = self.api.chosen_output();
        let played = self.api.now_playing().index;
        self.api.back_pressed(&device, exact);
        self.dj.after_back(&mut self.api, played);
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if self.is_remote() {
            self.tell(vec![Cmd::Shuffle { on }]);
            return;
        }
        if let Some(why) = self.dj.holds_order() {
            self.notice = why;
            return;
        }
        self.api.set_shuffle(on);
        self.shuffle = self.api.shuffle();
    }

    pub fn set_repeat(&mut self, mode: Repeat) {
        if self.is_remote() {
            self.tell(vec![Cmd::Repeat { mode: App::remote_repeat(mode) }]);
            return;
        }
        if let Some(why) = self.dj.holds_order().filter(|_| mode == Repeat::One) {
            self.notice = why;
            return;
        }
        self.api.set_repeat(mode);
        self.repeat = self.api.repeat();
    }

    pub fn set_volume_to(&mut self, percent: u8) {
        if self.is_remote() {
            self.tell(vec![Cmd::SetVolume { volume: chilpa_chiltuipa_remote::convert::volume_to_wire(percent) }]);
            return;
        }
        if self.radio.cast_active() {
            self.radio.cast_set_volume(f64::from(percent) / 100.0);
            self.volume.percent = percent;
            return;
        }
        self.api.set_player_volume(percent);
        self.volume = self.api.player_volume();
    }

    pub fn set_muted(&mut self, muted: bool) {
        if self.is_remote() {
            self.tell(vec![Cmd::Mute { on: muted }]);
            return;
        }
        if self.radio.cast_active() {
            self.radio.cast_set_muted(muted);
            self.volume.muted = muted;
            return;
        }
        self.api.set_player_muted(muted);
        self.volume = self.api.player_volume();
    }

    pub fn sleep_in(&mut self, minutes: i32) {
        if self.is_remote() {
            self.tell(vec![Cmd::Sleep { minutes: u32::try_from(minutes).unwrap_or(0) }]);
            return;
        }
        self.api.sleep_in_minutes(minutes);
        self.notice = self.api.sleep_left();
    }

    /// The facade's own sleep timer. A player's timer is set with `sleep_in`, never here.
    pub fn set_sleep_timer(&mut self, left: Option<std::time::Duration>) {
        if !self.is_remote() {
            self.api.set_sleep_timer(left);
        }
    }

    /// Stops the music, as the stop key does.
    pub fn stop_playing(&mut self) {
        if self.is_remote() {
            self.tell(vec![Cmd::Stop]);
            return;
        }
        // Or the station would be joined again as a broken one.
        self.pending_tune = None;
        self.server_watch.cancel();
        self.last_remote_path.clear();
        self.radio.stop();
        self.api.stop();
    }

    /// Whether music is actively playing in this window (or a radio station is connecting/playing).
    pub fn playing_for_leave(&self) -> bool {
        let now = self.api.now_playing();
        (now.playing && !now.paused)
            || self.radio.active.as_ref().is_some_and(|a| !a.stopped)
            || self.pending_tune.is_some()
    }

    /// Starts any debounced station step before handing playback over to the player process.
    pub fn start_pending_tune(&mut self) -> bool {
        if let Some(tune) = self.pending_tune.take() {
            let _ = self.radio_play_station(tune.station);
            true
        } else {
            false
        }
    }

    /// Before the window ends: a station's relay and speaker session end with it, so its address goes out of the queue that is saved.
    pub fn leave_station(&mut self) {
        if !self.is_remote() && (self.radio.opened || self.radio.speakers_to_stop()) {
            self.radio.leave();
            crate::player::engine::forget_relay(&mut self.api);
        }
    }


    /// The A-B loop: a mark. Not in a player yet.
    pub fn loop_mark(&mut self) {
        if !self.is_remote() {
            self.api.ab_mark();
        }
    }

    /// The A-B loop: take it away.
    pub fn loop_clear(&mut self) {
        if !self.is_remote() {
            self.api.ab_clear();
        }
    }

    /// A hit of the search page by its place.
    pub fn play_hit(&mut self, at: usize) {
        if self.is_remote() {
            match self.remote_found(at) {
                Some(path) => self.remote_play(&[path], 0),
                None => match self.api.found().get(at).filter(|hit| hit.source != "local").map(super::remote::card_of_hit) {
                    Some(card) => self.send_found("play", vec![card]),
                    None => self.not_yet(),
                },
            }
            return;
        }
        self.handoff_speaker_to_chilpa();
        let (device, exact) = self.api.chosen_output();
        self.api.play_hit(at, &device, exact);
    }

    /// What a result of a source leads to; `play` plays a song.
    pub fn act_on_found(&mut self, row: chilpa_api::FoundRow, act: &str) -> Leads {
        // Opening a record or a playlist of a source makes no sound: its page is the window's own, and a song of it
        // goes to the player when it is chosen there. Only a song played from here is the player's to start.
        if self.is_remote() {
            let collection = matches!(&row, chilpa_api::FoundRow::Remote(r) if r.collection);
            if act == "open" && collection {
                return self.api.act_on_found(&[row], 0, act);
            }
            // Songs of a record or playlist are known only once it is loaded: while there are bans it opens on its page,
            // where each song is asked before it goes.
            if collection && act != "open" && self.listed_now() {
                self.notice = chilpa_i18n::t("A banned artist is never played, not as a guest either");
                return self.api.act_on_found(&[row], 0, "open");
            }
            // A song, a record, a playlist or a station of a service: the player's to start.
            let wanted = match act {
                "open" | "play" => Some("play"),
                "queue" | "later" => Some("queue"),
                "next" => Some("next"),
                _ => None,
            };
            match (wanted, super::remote::card_of_row(&row)) {
                (Some(wanted), Some(card)) => self.send_found(wanted, vec![card]),
                _ => self.not_yet(),
            }
            return Leads::Nowhere;
        }
        if act == "play" {
            self.handoff_speaker_to_chilpa();
        }
        self.api.act_on_found(&[row], 0, act)
    }

    /// The menu of a queue row.
    pub fn row_menu(&mut self, key: &str) -> Vec<Value> {
        if self.is_remote() {
            let _ = key;
            return self.remote_menu();
        }
        self.api.listen_menu(key)
    }

    /// Rates a library or catalog item (routed to the player when remote so server ratings sync).
    pub fn rate_track(&mut self, kind: &str, id: i64, stars: i32) -> bool {
        if self.is_remote() {
            let sent = self.ask_player(vec![Cmd::Rate { kind: kind.into(), id, stars }]);
            if sent {
                if let Playback::Remote(r) = &mut self.playback {
                    r.marks_pending = true;
                }
            }
            return sent;
        }
        self.api.rate_as(kind, id, stars)
    }

    /// Marks or unmarks a track as favorite (routed to the player when remote so server favorites sync).
    pub fn favorite_track(&mut self, id: i64, on: bool) -> bool {
        if self.is_remote() {
            let sent = self.ask_player(vec![Cmd::SetFavorite { kind: "track".into(), key: id.to_string(), on }]);
            if sent {
                if let Playback::Remote(r) = &mut self.playback {
                    r.marks_pending = true;
                    r.pending_favorites.insert(id, on);
                }
            }
            return sent;
        }
        self.api.set_favorite("track", &id.to_string(), on)
    }

    /// The favorite key for what plays: whether the mark was kept, and whether the song was a favorite before.
    /// In a window of a player the song is the player's, found by its library id: the window's own facade plays nothing.
    pub fn like_playing_now(&mut self) -> (bool, bool) {
        if self.is_remote() {
            let Some(id) = self.playing_id("") else { return (false, false) };
            let was = match &self.playback {
                Playback::Remote(r) if r.pending_favorites.contains_key(&id) => r.pending_favorites[&id],
                _ => self.api.marks().is_some_and(|marks| marks.favorite("track", &id.to_string())),
            };
            return (self.favorite_track(id, !was), was);
        }
        if let Some(heard) = self.dj_heard() {
            let id = heard.row.id;
            let was = id > 0 && self.api.marks().is_some_and(|marks| marks.favorite("track", &id.to_string()));
            return (id > 0 && self.favorite_track(id, !was), was);
        }
        let id = self.api.playing_track_id();
        let was = id != 0 && self.api.marks().is_some_and(|marks| marks.favorite("track", &id.to_string()));
        (self.api.like_playing(), was)
    }

    /// Chilpa's infinite play: more songs like the last one come in when the queue runs out. Chilpa chooses
    /// them, keeps the switch in its settings and leaves out what its blacklist hides. The player has no command for
    /// it yet: a window says so and changes nothing, not even its own facade's setting.
    pub fn set_infinite(&mut self, on: bool) -> bool {
        if self.is_remote() {
            self.not_yet();
            return false;
        }
        self.api.set_infinite(on);
        true
    }

    /// Whether infinite play is on here (never in a window of a player: that switch is not its own).
    pub fn infinite_on(&self) -> bool {
        !self.is_remote() && self.api.infinite()
    }

    /// The library id of the track that plays, when the library has it.
    pub fn playing_id(&mut self, path: &str) -> Option<i64> {
        if self.is_remote() {
            let _ = path;
            let super::Playback::Remote(r) = &self.playback else { return None };
            let model = r.player.model();
            return model.current.and_then(|id| model.queue.iter().find(|q| q.id == id)).map(|q| q.track).filter(|t| *t < chilpa_chiltuipa_remote::state::INTERNED_FROM && *t > 0).map(|t| t as i64);
        }
        if !path.is_empty() && self.api.now_playing().path == path {
            let id = self.api.playing_track_id();
            if id != 0 {
                return Some(id);
            }
        }
        self.api.reader()?.catalog_facts(&[path.to_string()])?.into_keys().find(|id| *id != 0)
    }

    /// The record of the track that plays (0: none).
    pub fn playing_album(&self) -> i64 {
        if let Playback::Remote(r) = &self.playback {
            return r.current_album();
        }
        self.dj_heard().map_or_else(|| self.api.now_playing().album_id, |heard| heard.row.album_id)
    }

    /// Plays a playlist of the library from its start; how many songs went (0: it has nothing to play).
    pub fn play_saved(&mut self, id: i64, paths: &[String]) -> usize {
        if self.is_remote() {
            self.remote_play(paths, 0);
            return paths.len();
        }
        let (device, exact) = self.api.chosen_output();
        self.api.play_saved_playlist(id, &device, exact).len()
    }

    /// Moves a queue row to where the row `target` stands. False when the queue would not have it.
    pub fn move_row(&mut self, key: &str, target: &str) -> bool {
        if self.is_remote() {
            return self.remote_move(key, target);
        }
        self.api.listen_row_action(key, "move", target)
    }

    /// Takes a row out of the queue. False when the queue would not let it go.
    pub fn remove_row(&mut self, key: &str) -> bool {
        if self.is_remote() {
            return key.parse().is_ok_and(|id| self.ask_player(vec![Cmd::Remove { ids: vec![id] }]));
        }
        self.api.listen_row_action(key, "remove", "")
    }

    /// Puts one track in the open queue without starting it: at the end, or in a window of a player right after the
    /// entry `after` (its key). False when it could not be sent.
    pub fn add_row(&mut self, row: &chilpa_api::TrackRow, after: Option<&str>) -> bool {
        let path = row.path.as_str();
        if self.is_remote() {
            // A library song goes by its number; a song the library does not have is only the player's to name.
            let reference = if row.id > 0 {
                row.id.to_string()
            } else if path.starts_with("player:") {
                return false;
            } else {
                format!("path:{path}")
            };
            let at = match after.and_then(|id| id.parse().ok()) {
                Some(id) => chilpa_chiltuipa_remote::At::After { id },
                None => chilpa_chiltuipa_remote::At::Next,
            };
            return self.ask_player(vec![Cmd::Enqueue { tracks: vec![reference], at }]);
        }

        let id = self.api.listen_selected();
        self.api.listen_add(id, &[path.to_string()]);
        true
    }

    /// Files and folders opened with `:open`: a window that plays by itself takes them as its own queue (true: show
    /// them); a window of a player has them played by the player, as files outside its library, and shows nothing.
    pub(super) fn play_opened(&mut self, media: chilpa_api::open_media::OpenedMedia) -> bool {
        if self.is_remote() {
            let paths: Vec<String> = media.tracks.iter().map(|t| t.path.clone()).collect();
            self.remote_play(&paths, 0);
            return false;
        }
        self.api.open_media(media);
        true
    }

    /// The output chosen on the outputs page: in remote mode, wait for the player's confirmation rather than flipping local state prematurely.
    pub(super) fn choose_output(&mut self, id: &str) -> Result<(), String> {
        if self.is_remote() {
            self.tell_tracked(vec![Cmd::SetOutput { id: id.to_string() }])?;
            return Ok(());
        }
        let order = self.radio.leave_speaker_to_local();
        let cast_pending = std::mem::take(&mut self.cast_pending);
        crate::player::engine::use_local_output(&mut self.api, id, cast_pending);
        if let Some(crate::station::Order::Open(wire)) = order {
            let (device, exact) = self.api.chosen_output();
            self.api.play_url(&wire, &device, exact);
        }
        Ok(())
    }

    /// The output the player says it uses becomes the one this window's own facade has chosen, so that the outputs page and
    /// the settings page show the player's and not the window's own (the facade of a window plays nothing).
    pub(super) fn follow_player_output(&mut self, id: &str) {
        if chilpa_chiltuipa_outputs::parse_speaker_id(id).is_some() {
            return;
        }
        let Playback::Remote(r) = &mut self.playback else { return };
        if r.output_followed == id {
            return;
        }
        r.output_followed = id.to_string();
        if self.api.chosen_output().0 != id {
            self.api.use_output_as_chosen(id);
            self.outputs_seen = u64::MAX;
        }
    }

    /// A setting of the player and its output; false when it is not one.
    pub fn player_setting(&mut self, key: &str, value: &str) -> bool {
        if self.is_remote() {
            // The player's settings go to the player, and to this window's own facade too so that the settings page
            // shows them; never `keepQueue` here: switching it off deletes the session files the player keeps.
            if crate::player::engine::is_player_setting(key) {
                self.tell(vec![Cmd::Set { key: key.to_string(), value: value.to_string() }]);
                if key != "playback.keepQueue" {
                    crate::player::engine::apply_setting(&mut self.api, key, value);
                }
                if crate::player::engine::mirrored_by_adjust(key) {
                    self.api.adjust(key, value);
                }
                return true;
            }
        }
        crate::player::engine::apply_setting(&mut self.api, key, value)
    }

    /// Reads the queue page.
    pub(super) fn read_queue(&mut self) {
        if self.is_remote() {
            return self.remote_read_queue();
        }
        let (rows, keys) = self.api.listen_rows(self.api.listen_selected(), "", true);
        let station_name = self.radio.name();
        let playing = self.api.now_playing().index;
        let items: Vec<Item> = rows
            .into_iter()
            .zip(keys)
            .filter_map(|(entry, key)| Some((self.dj_listed(entry, &key, playing)?, key)))
            .map(|(entry, key)| {
                let mut item = item(entry, key);
                if let Item::Track { ref mut row, .. } = item {
                    if crate::radio::is_relay_address(&row.path) {
                        row.title = if self.radio.on_stream(&row.path) {
                            station_name.clone().unwrap_or_else(|| chilpa_i18n::t("Radio"))
                        } else {
                            chilpa_i18n::t("Radio")
                        };
                        row.artist = chilpa_i18n::t("Live radio");
                    }
                }
                item
            })
            .collect();
        let playing = self.api.listen_playing_key();
        self.show_queue(items, &playing);
    }

    /// A row of the queue with the song DJ mode made its file from; `None` for a row that is not shown.
    fn dj_listed(&self, entry: TrackEntry, key: &str, playing: usize) -> Option<TrackEntry> {
        let (TrackEntry::Track(row), Some(place)) = (&entry, crate::dj::place_of(key)) else { return Some(entry) };
        match self.dj.listed(place, playing, &row.path) {
            crate::dj::Listed::AsItIs => Some(entry),
            crate::dj::Listed::Song(song) => Some(TrackEntry::Track(song.clone())),
            crate::dj::Listed::Hidden => None,
        }
    }

    pub(super) fn show_queue(&mut self, items: Vec<Item>, playing: &str) {
        let first = self.queue.is_none();
        let page = self.queue.get_or_insert_with(Page::default);
        if first {
            page.cursor = items.iter().position(|i| matches!(i, Item::Track { key, .. } if key == playing)).unwrap_or(0);
        }
        page.cursor = page.cursor.min(items.len().saturating_sub(1));
        page.rows = Rows::Mixed(items);
        page.settle(1);
    }
}

pub(super) fn item(entry: TrackEntry, key: String) -> Item {
    match entry {
        TrackEntry::Header(header) => {
            let label = if header.work || header.record { header.label } else { crate::lang::translate(&header.label) };
            let meta = crate::lang::translate_parts(&header.meta);
            Item::Heading([label, meta].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "))
        }
        TrackEntry::Track(row) => Item::Track { row, key },
    }
}

/// A queue as the ban looks at it: its songs with their keys, and the key of the one that plays.
pub(super) struct QueueLook {
    pub songs: Vec<(String, chilpa_api::TrackRow)>,
    pub playing: String,
}

/// How long taking rows out one by one may keep the window waiting.
const LONGEST: std::time::Duration = std::time::Duration::from_millis(1_000);
/// Items taken out of a player's queue by one command.
const REMOVE_AT_ONCE: usize = 1_000;

impl App {
    /// The queue that plays, or the one that waits (0 in a window of a player: it has one queue).
    pub(super) fn ban_queue(&self) -> u64 {
        if self.is_remote() {
            return 0;
        }
        self.api.listen_playing_key().split(':').next().and_then(|id| id.parse().ok()).unwrap_or_else(|| self.api.listen_selected())
    }

    /// The songs of the queue `id` and the key of the one that plays.
    pub(super) fn queue_look(&mut self, id: u64) -> QueueLook {
        if self.is_remote() {
            return self.remote_look();
        }
        let (entries, keys) = self.api.listen_rows(id, "", true);
        let playing = self.api.now_playing().index;
        let songs = entries
            .into_iter()
            .zip(keys)
            .filter_map(|(entry, key)| match self.dj_listed(entry, &key, playing)? {
                TrackEntry::Track(row) => Some((key, row)),
                TrackEntry::Header(_) => None,
            })
            .collect();
        QueueLook { songs, playing: self.api.listen_playing_key() }
    }

    /// How many places the queue that plays has (taken out rows keep theirs in a window's own queue).
    pub(super) fn queue_length(&self) -> usize {
        if let Playback::Remote(r) = &self.playback {
            return r.player.model().queue.len();
        }
        self.api.queue_paths().len()
    }

    /// The place of the song that plays among the songs of its queue, from 1, and how many they are: as the queue
    /// page lists them, in the order they play and without the rows taken out. The facade's own numbers count those
    /// too, because its player never moves a position. (0, 0) for an empty queue.
    pub fn queue_place(&self) -> (usize, usize) {
        if self.is_remote() {
            // A player's queue holds no row that was taken out.
            return if self.now.count == 0 { (0, 0) } else { (self.now.index + 1, self.now.count) };
        }
        let places = self.api.queue_paths().len();
        // A song DJ mode mixed has two rows, and is one song.
        let (hidden, hidden_ahead) = self.dj.hidden(&self.api);
        let songs = places - self.api.queue_removed().iter().take(places).filter(|gone| **gone).count() - hidden;
        // From the song that plays on, itself with them.
        let ahead = self.api.queue_order().len() - hidden_ahead;
        ((songs + 1).saturating_sub(ahead).min(songs), songs)
    }

    /// Whether the next song may be any of the queue.
    pub(super) fn shuffling(&self) -> bool {
        if self.is_remote() { self.shuffle } else { self.api.shuffle() }
    }

    /// Plays a row of a queue by its key.
    pub(super) fn play_row(&mut self, key: &str) -> bool {
        if self.is_remote() {
            return key.parse().is_ok_and(|id| self.ask_player(vec![Cmd::PlayFrom { id }]));
        }
        let key = self.dj.before_play(&mut self.api, key);
        self.api.listen_row_action(&key, "play", "")
    }

    /// Takes rows out of a queue by their keys: those still to come of the queue that plays at once, the rest by
    /// the row's menu while the time lasts. A player is told once.
    pub(super) fn drop_many(&mut self, keys: &[&str]) {
        if self.is_remote() {
            let ids: Vec<u64> = keys.iter().filter_map(|key| key.parse().ok()).collect();
            let cmds: Vec<Cmd> = ids.chunks(REMOVE_AT_ONCE).map(|ids| Cmd::Remove { ids: ids.to_vec() }).collect();
            if !cmds.is_empty() {
                self.ask_player(cmds);
            }
            return;
        }
        let began = std::time::Instant::now();
        for key in keys {
            if !self.drop_ahead(key) && began.elapsed() < LONGEST {
                self.api.listen_row_action(key, "remove", "");
            }
        }
    }

    /// Takes one row out of a queue by the row's own menu: the one that plays too.
    pub(super) fn drop_row(&mut self, key: &str) {
        if self.is_remote() {
            if let Ok(id) = key.parse() {
                self.ask_player(vec![Cmd::Remove { ids: vec![id] }]);
            }
            return;
        }
        self.api.listen_row_action(key, "remove", "");
    }

    /// Takes a row that is still to come out of the playing queue, at once. False when it is no such row.
    fn drop_ahead(&mut self, key: &str) -> bool {
        let mut parts = key.split(':');
        let (id, index) = (parts.next(), parts.nth(1).and_then(|index| index.parse().ok()));
        let playing = self.api.listen_playing_key();
        // Only the queue that plays is meant by a bare position, and only by the same reading of it.
        if playing.is_empty() || id != playing.split(':').next() || key.rsplit_once(':').map(|k| k.0) != playing.rsplit_once(':').map(|k| k.0) {
            return false;
        }
        index.is_some_and(|index| self.api.remove_from_queue(index))
    }

    /// Takes the banned rows of a piece of a queue that was started from ids out: each with its place at the
    /// start. How many went; none when the queue is no longer what it was started as. A player's rows are found by
    /// the library number, and what plays stays.
    pub(super) fn drop_swept(&mut self, gone: &[(usize, &chilpa_api::TrackRow)]) -> Option<usize> {
        if let Playback::Remote(r) = &self.playback {
            let model = r.player.model();
            let bad: std::collections::HashSet<u64> = gone.iter().filter(|(_, row)| row.id > 0).map(|(_, row)| row.id as u64).collect();
            let ids: Vec<u64> = model.queue.iter().filter(|q| bad.contains(&q.track) && Some(q.id) != model.current).map(|q| q.id.0).collect();
            let out = ids.len();
            let cmds: Vec<Cmd> = ids.chunks(REMOVE_AT_ONCE).map(|ids| Cmd::Remove { ids: ids.to_vec() }).collect();
            if !cmds.is_empty() {
                self.ask_player(cmds);
            }
            return Some(out);
        }
        let mut out = 0;
        for (place, row) in gone {
            if self.api.queue_paths().get(*place) != Some(&row.path) {
                return None;
            }
            out += usize::from(self.api.remove_from_queue(*place));
        }
        Some(out)
    }
}

/// Returns the catalog format string for the first queue row matching `path`, if non-empty.
pub(super) fn queue_row_format(api: &mut chilpa_api::Chilpa, path: &str) -> Option<String> {
    api.queue_rows()
        .into_iter()
        .find(|row| row.path == path)
        .map(|row| row.quality.format)
        .filter(|fmt| !fmt.is_empty())
}
