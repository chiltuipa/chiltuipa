//! The engine of the player host on Chilpa's facade: it plays, and tells the host what the queue
//! and the sound look like now.
//!
//! # What the queue is
//!
//! Only the active queue buffer of the facade is the queue. Its rows come from `listen_rows`, and
//! each has a key `buffer:epoch:index` that stays with the entry when the queue is moved, shuffled
//! or has things taken out. A key is given a number from a counter (never reused), so the host
//! pairs the same entry with itself, also when the same song stands twice. A library track is its
//! library id; anything else (a loose file, a server song) is given a number from
//! [`INTERNED_FROM`] up by path, with its text kept here.
//!
//! # What it costs
//!
//! The rows are read again only when `listen_json`'s revision changed, or the library changed
//! (`library_changed`, read in [`Engine::tick`]); an ordinary observation is that one call, the
//! playing numbers and a copy of the list. The reading of the revision is the only part that grows
//! with the queue: the facade hashes the queue to make it.
//!
//! # What the facade refuses
//!
//! Moving or removing the entry that plays is refused by the facade; the answer is
//! `EngineError::Failed`, nothing is pretended. `Enqueue ... After` has no facade call and is
//! `Unsupported`. With nothing playing, `Next` and `Later` put the tracks in the queue without
//! starting it (the facade's own `play_next` and `enqueue` would replace the queue and start).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use chilpa_api::{Chilpa, Repeat as FacadeRepeat, TrackEntry};
use chilpa_chiltuipa_remote::observe::{Observed, ObservedItem, ObservedText};
use chilpa_chiltuipa_remote::state::{CastGroup, CastSpeaker, CastState, Mode, Repeat, Sound, INTERNED_FROM, MAX_TEXT};
use chilpa_chiltuipa_remote::RepeatMode;

/// Connects Chilpa to the speaker it waits for, once the station has left it; true when it did. Music that was started
/// meanwhile is meant for that speaker: it waits without a sound and begins there, not on this computer. Each song that
/// is started is paused once, so the listener's own "play" on the song that waits still counts.
pub fn connect_waiting_speaker(api: &mut Chilpa, station: &mut crate::station::RadioState) -> bool {
    let free = station.speaker_free();
    let now = api.now_playing();
    let (sounds, paused) = (now.playing && !now.paused, now.playing && now.paused);
    if free.is_none() && station.speaker_waits() {
        if sounds && station.music_waits.as_deref() != Some(now.path.as_str()) {
            station.music_waits = Some(now.path.clone());
            api.set_paused(true);
        }
        return false;
    }
    if station.music_waits.take().is_some() && paused {
        api.set_paused(false);
    }
    let Some(target) = free else { return false };
    api.cast_connect_device(target.device);
    true
}

/// Switches back to a local computer output, disconnecting any active cast session (or withdrawing a pending speaker choice) and resuming playback if casting was active.
pub fn use_local_output(api: &mut Chilpa, id: &str, cast_pending: bool) {
    let was_casting = api.cast_destination().is_some();
    let (was_playing, was_paused) = {
        let now = api.now_playing();
        (now.playing, now.paused)
    };
    let still_waiting = !was_casting
        && cast_pending
        && !api.offline()
        && chilpa_chiltuipa_outputs::read_cast_json(&api.cast_json(), false).error.is_empty();
    let withdrawing_only = still_waiting && api.chosen_output().0 == id;
    if was_casting {
        api.cast_disconnect();
    } else if !api.offline() {
        // Withdraw any pending speaker selection without disrupting local playback.
        api.cast_connect("upnp", "");
    }
    if withdrawing_only {
        api.remember(id, false);
    } else {
        api.use_output_as_chosen(id);
    }
    if was_casting && was_playing && !was_paused {
        api.set_paused(false);
    }
}

/// Reads the facade's cast picker JSON into `(CastStatus, CastState)`.
pub fn read_cast_state(api: &Chilpa) -> (chilpa_chiltuipa_outputs::CastStatus, CastState) {
    let offline = api.offline();
    let status = chilpa_chiltuipa_outputs::read_cast_json(&api.cast_json(), offline);
    let cast = CastState {
        active: status.active,
        searching: status.searching,
        offline: status.offline,
        name: status.name.clone(),
        protocol: status.protocol.clone(),
        state: status.state.clone(),
        error: status.error.clone(),
        chosen_id: status.chosen_id.clone(),
        groups: status
            .groups
            .iter()
            .map(|g| CastGroup {
                label: g.label.clone(),
                caveat: g.caveat.clone(),
                speakers: g
                    .outputs
                    .iter()
                    .filter_map(|item| {
                        let (protocol, raw_id) = chilpa_chiltuipa_outputs::parse_speaker_id(&item.id)?;
                        Some(CastSpeaker {
                            protocol: protocol.to_string(),
                            id: raw_id.to_string(),
                            name: item.label.clone(),
                            detail: item.detail.clone(),
                        })
                    })
                    .collect(),
            })
            .collect(),
    };
    (status, cast)
}
use super::output_watch::{Look, OutputWatch, ASKED};
use crate::app::Playing;
use crate::station::{Heard, Order};
use chilpa_chiltuipa_timers::Act;
use chilpa_chiltuipa_tui_player::{Engine, EngineError, EnqueueAt, PlayerCmd, QueueCmd};

/// The sound texts are read again at most this often while playing (the host asks every 250 ms).
const SOUND_EVERY: Duration = Duration::from_millis(250);
/// The facade is run (`poll`) at most this often, however often the loop turns.
const POLL_EVERY: Duration = Duration::from_millis(100);
/// How long a line of the station is news to a window.
const SAID_FOR: Duration = Duration::from_secs(10);
/// How long the revision of the facade's queue is trusted without looking, when nothing cheap moved.
const REVISION_EVERY: Duration = Duration::from_secs(2);
/// Longest path kept for an entry (bytes), as the host allows.
const MAX_PATH: usize = 4096;

/// A text within [`MAX_TEXT`], cut at a character.
fn cut(s: &str) -> String {
    let mut end = s.len().min(MAX_TEXT);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

/// A setting of the player and its output, by its key; false when the key is not one of those. The one place
/// that knows which key is which, for a window of its own (`:set`) and for the player process.
pub fn apply_setting(api: &mut Chilpa, key: &str, value: &str) -> bool {
    let on = value == "true";
    match key {
        "audio.backend" => {
            if let Some(first) = api.stack_outputs(value).into_iter().next() {
                api.use_output_as_chosen(&first.id);
            }
        }
        "audio.device" => api.use_output_as_chosen(value),
        "audio.alsaPlugin" => api.set_alsa_plugin(value),
        "audio.dsdMode" => api.set_dsd_mode(value),
        "audio.exclusive" => api.set_exclusive(on),
        "audio.reserve" => api.set_reserving(on),
        "audio.forceRate" => api.set_forcing_rate(on),
        "playback.gapless" => api.set_gapless(on),
        "playback.normalize" => api.set_normalize(on),
        "playback.keepQueue" => api.set_keep_queue(on),
        _ => return false,
    }
    true
}

/// The keys of the facade's `adjust` that belong to the sound path and so to the player. A window sends these and
/// the keys of `apply_setting`; the player takes no other (a peer of the socket must not reach scrobbling, proxies,
/// folders or the beets program through `Set`).
const AUDIO_KEYS: &[&str] = &["audio.hwVolume", "audio.hwVolumeControl", "audio.channelMode", "audio.channelFallback", "audio.lockDevice"];

/// The keys the settings schema puts in the sections "audio" and "playback" (what the music is played with), without the
/// buttons: what the player does with its sound is set there. Read from Chilpa's own schema, so that a key it adds in
/// those sections is the player's with no list of ours to forget.
fn in_sound_sections(key: &str) -> bool {
    use chilpa_api::settings_schema::{Control, SECTIONS};
    SECTIONS
        .iter()
        .filter(|section| matches!(section.id, "audio" | "playback"))
        .flat_map(|section| section.groups)
        .flat_map(|group| group.settings)
        .any(|setting| setting.key == key && !matches!(setting.control, Control::Button | Control::Link | Control::Status))
}

/// The keys `apply_setting` knows.
fn applied(key: &str) -> bool {
    matches!(
        key,
        "audio.backend" | "audio.device" | "audio.alsaPlugin" | "audio.dsdMode" | "audio.exclusive" | "audio.reserve" | "audio.forceRate"
            | "playback.gapless" | "playback.normalize" | "playback.keepQueue"
    )
}

/// Keys of the sound sections that only set a preference on the facade (the loudness target, the back button, shuffle):
/// a window sets them on its own facade too, so that its settings page shows what it sent. Not the keys of the sound
/// path, which a window's facade must not act on, and not the ones `apply_setting` knows.
pub fn mirrored_by_adjust(key: &str) -> bool {
    in_sound_sections(key) && !AUDIO_KEYS.contains(&key) && !applied(key)
}

/// Whether `Set` takes this key: the window sends it, the player applies it.
pub fn is_player_setting(key: &str) -> bool {
    AUDIO_KEYS.contains(&key)
        || in_sound_sections(key)
        || matches!(
            key,
            "audio.backend" | "audio.device" | "audio.alsaPlugin" | "audio.dsdMode" | "audio.exclusive" | "audio.reserve" | "audio.forceRate"
                | "playback.gapless" | "playback.normalize" | "playback.keepQueue"
        )
}

/// One row of the queue as last read.
struct Row {
    /// The facade's key.
    key: String,
    /// The entry's place in the facade's own list, as the last field of the key.
    index: usize,
}

/// A path the engine gave a number to, and what it says about it.
struct Interned {
    path: String,
    /// The command round it was last asked for in.
    used: u64,
    text: ObservedText,
}

/// The player's engine: Chilpa's facade behind the host's trait.
pub struct FacadeEngine {
    api: Chilpa,
    /// An error of the start that is over, which Chilpa keeps until the next song (#469).
    over: String,
    rows: Vec<Row>,
    /// The id of the active queue buffer; 0 when there is none.
    active: u64,
    items: Vec<ObservedItem>,
    /// Row key to the number the host sees; only keys that are in the queue are kept.
    keys: HashMap<String, u64>,
    next_key: u64,
    /// The revision of `listen_json` the rows were read at, and when it was last looked at.
    seen: Option<String>,
    checked: Option<Instant>,
    /// What the cheap calls said then: place in the list, its length, shuffle.
    signature: (usize, usize, bool),
    dirty: bool,
    reads: u64,
    library_rev: u64,
    interned: HashMap<u64, Interned>,
    by_path: HashMap<String, u64>,
    next_interned: u64,
    /// Counts the commands on the queue; a number not in the queue is let go two rounds after it was last used.
    round: u64,
    /// Text of the entry the cursor is on, by its index in the facade's list.
    cursor_text: Option<(usize, ObservedText)>,
    volume: (u64, u8),
    last_poll: Option<Instant>,
    /// The built-in station that is the source, if one is: the player steps it and joins it again.
    station: crate::station::RadioState,
    /// DJ mode, as in a window that plays by itself.
    dj: crate::dj::Dj,
    /// The last line the station said, for the windows.
    station_said: String,
    /// When it said it: a window that attaches later is not told old news.
    station_said_at: Option<Instant>,
    /// The listener's sleep timer: the facade lets its own go when a stream ends, a station is then joined again.
    sleep: chilpa_chiltuipa_timers::Sleep,
    /// The speaker that was told to stop at the end of it.
    speaker_stop: chilpa_chiltuipa_timers::SpeakerStop,
    /// The sound as last read, when, and the volume and outputs revisions it was read at: the output,
    /// volume and signal-path calls are not made on every look.
    sound: Sound,
    sound_at: Option<Instant>,
    sound_seen: (u64, u64),
    sound_reads: u64,
    /// Why the music stopped when the output went away, and the last command of ours (a pause it caused is not blamed on the output).
    watch: OutputWatch,
    said: String,
    asked: Option<Instant>,
    outputs_seen: (u64, Vec<(String, String)>),
    /// Per-server runtime sync and auth states as last read from `api.servers()`.
    servers: Vec<chilpa_chiltuipa_remote::state::ServerState>,
    servers_at: Option<Instant>,
    servers_dirty: bool,
    /// Whether any server was syncing on the last check, so `trim_heap` runs once per finished sync.
    was_syncing: bool,
    /// Since when a server is read without a break.
    reading_since: Option<Instant>,
    /// Whether any attached client currently wants speaker discovery open.
    cast_open: bool,
    /// Whether a speaker connection was started and has not yet resolved or been withdrawn.
    cast_pending: bool,
    /// Waits for a music server that went away under the last songs of the queue, and plays on (#294).
    server_watch: crate::server_watch::ServerWatch,
    /// The last remote track path seen playing or stopped (for naming skipped tracks, #206).
    last_remote_path: String,
}

/// A player with nothing else to do stays at most this long to read music servers. Chilpa shows a sync whose thread is
/// stuck as running until it is asked for again, and a player nobody sees would never end.
const READS_AT_MOST: Duration = Duration::from_secs(6 * 60 * 60);

/// Whether servers that are read since `since` keep the player from ending.
fn reading_holds(since: Option<Instant>, now: Instant) -> bool {
    since.is_some_and(|since| now.saturating_duration_since(since) < READS_AT_MOST)
}

/// Returns true once when a server sync finishes (`true -> false`).
fn sync_finished(was: &mut bool, now: bool) -> bool {
    let finished = *was && !now;
    *was = now;
    finished
}

impl FacadeEngine {
    /// The windows are not told `why`, which the library said before it opened.
    pub fn error_is_over(mut self, why: String) -> FacadeEngine {
        self.over = why;
        self
    }

    /// Takes a facade that has had `start_services` and an output chosen.
    pub fn new(mut api: Chilpa) -> FacadeEngine {
        crate::services::keep();
        // A window handing its facade over may have left `:outputs` or `:output NAME` open;
        // `cast_open` starts `false`, so close the picker here without dropping a running or waiting speaker.
        api.cast_picker(false);
        crate::dj::Dj::mend(&mut api);
        FacadeEngine {
            api,
            over: String::new(),
            rows: Vec::new(),
            active: 0,
            items: Vec::new(),
            keys: HashMap::new(),
            next_key: 1,
            seen: None,
            checked: None,
            signature: (usize::MAX, 0, false),
            dirty: true,
            reads: 0,
            library_rev: 1,
            interned: HashMap::new(),
            by_path: HashMap::new(),
            next_interned: INTERNED_FROM,
            round: 0,
            cursor_text: None,
            volume: (u64::MAX, 100),
            last_poll: None,
            station: crate::station::RadioState::persisting(),
            dj: Default::default(),
            station_said: String::new(),
            station_said_at: None,
            sleep: Default::default(),
            speaker_stop: Default::default(),
            sound: Sound::default(),
            sound_at: None,
            sound_seen: (u64::MAX, u64::MAX),
            sound_reads: 0,
            watch: OutputWatch::default(),
            said: String::new(),
            asked: None,
            outputs_seen: (u64::MAX, Vec::new()),
            servers: Vec::new(),
            servers_at: None,
            servers_dirty: true,
            was_syncing: false,
            reading_since: None,
            cast_open: false,
            cast_pending: false,
            server_watch: Default::default(),
            last_remote_path: String::new(),
        }
    }

    fn read_servers(&mut self) -> Vec<chilpa_chiltuipa_remote::state::ServerState> {
        let active = self.servers.iter().any(|s| s.syncing);
        let interval = if active { Duration::from_secs(1) } else { Duration::from_secs(5) };
        if !self.servers_dirty && self.servers_at.is_some_and(|t| t.elapsed() < interval) {
            return self.servers.clone();
        }
        self.servers_dirty = false;
        self.servers_at = Some(Instant::now());
        self.servers = self
            .api
            .servers()
            .into_iter()
            .take(chilpa_chiltuipa_remote::state::MAX_SERVER_STATES)
            .map(|s| chilpa_chiltuipa_remote::state::ServerState {
                id: s.id,
                syncing: s.syncing,
                reachable: s.reachable,
                state: crate::radio::hide_addresses(&s.state),
            })
            .collect();
        let reading = self.servers.iter().any(|s| s.syncing);
        self.reading_since = if reading { self.reading_since.or_else(|| Some(Instant::now())) } else { None };
        if sync_finished(&mut self.was_syncing, reading) {
            super::process::trim_heap();
        }
        self.servers.clone()
    }

    /// Takes over the station of a window that was detached.
    pub fn with_radio(mut self, station: crate::station::RadioState) -> Self {
        self.station = station;
        self
    }

    /// Takes over DJ mode of a window that was detached.
    pub fn with_dj(mut self, dj: crate::dj::Dj) -> Self {
        self.dj = dj;
        self
    }

    /// The facade, for what the engine does not cover (and for tests).
    pub fn api(&mut self) -> &mut Chilpa {
        crate::services::keep();
        &mut self.api
    }

    /// What the desktop's media controls are told: the song that is heard, also when DJ mode made a file of it.
    pub fn shown(&self) -> Playing {
        let now = self.api.now_playing();
        let mut shown = Playing {
            path: now.path.clone(), title: now.title.clone(), artist: now.artist.clone(), album: now.album.clone(),
            artwork: now.artwork_path.clone(), playing: now.playing, paused: now.paused, live: now.live,
            seconds: now.seconds.floor(), total: now.total_seconds.floor(),
            ..Playing::default()
        };
        if let Some(heard) = self.dj.heard(now.index, now.seconds) { heard.show(&mut shown); }
        shown
    }

    /// What a window shows about the sound, as `app/tick.rs` collects it for a window of its own: the
    /// source, the device and its route, the verdict on the signal path, whether the volume is muted or
    /// fixed, and the trouble the player reports. Read at most every 250 ms, and at once when the volume
    /// or the outputs changed.
    fn read_sound(&mut self) -> Sound {
        let seen = (self.api.volume_revision(), self.api.outputs_revision());
        let (mut cast_status, mut cast) = read_cast_state(&self.api);
        if cast_status.active || !cast_status.error.is_empty() {
            self.cast_pending = false;
        }
        let radio_snap = self.station.cast_snapshot();
        if let Some(radio_cast) = self.station.cast_status() {
            cast_status = radio_cast;
            if let Some(snap) = &radio_snap {
                snap.merge_cast_state(&mut cast);
            } else {
                crate::station_cast::overlay_cast_state(&mut cast, &cast_status);
            }
        } else if !self.station.cast_last_error().is_empty() && cast_status.error.is_empty() {
            let err = self.station.cast_last_error().to_string();
            cast_status.error = err.clone();
            cast.error = err;
        }
        if seen == self.sound_seen
            && cast == *self.sound.cast
            && !cast.active
            && self.sound_at.is_some_and(|t| t.elapsed() < SOUND_EVERY)
        {
            return self.sound.clone();
        }
        let (source, error, path, is_load) = {
            let now = self.api.now_playing();
            if now.error != self.over {
                self.over.clear();
            }
            if now.path.starts_with("remote:") {
                self.last_remote_path = now.path.clone();
            }
            let (source, raw_err, path, is_load) = (
                now.quality.long(),
                if self.over.is_empty() { now.error.clone() } else { String::new() },
                now.path.clone(),
                !now.playing && !now.paused,
            );
            let err = if crate::server_watch::parse_skipped_unavailable(&raw_err).is_some() {
                let servers = self.api.servers();
                self.server_watch.name_skipped(&mut self.api, &raw_err, &self.last_remote_path, servers)
            } else {
                raw_err
            };
            (source, err, path, is_load)
        };
        self.sound_reads += 1;
        let view = self.api.player_volume();
        let (output, route) = if cast_status.active {
            chilpa_chiltuipa_outputs::cast_route(&cast_status)
        } else {
            self.api.output_route()
        };
        let path_json: serde_json::Value = serde_json::from_str(&self.api.audio_signal_path()).unwrap_or_default();
        let text = |v: &serde_json::Value| cut(v.as_str().unwrap_or_default());
        let err_text = if !error.is_empty() {
            &error
        } else if cast_status.active {
            &cast_status.error
        } else {
            ""
        };
        let err_explained = crate::app::explain_cast_load_error(
            &mut self.api,
            &cast_status.protocol,
            &source,
            &path,
            is_load,
            err_text,
        );
        let (muted, locked, source_text, station_title) = if let Some(snap) = &radio_snap {
            let src = if snap.mime.is_empty() { chilpa_i18n::t("Live radio") } else { snap.mime.clone() };
            (
                if snap.volume_known { snap.muted } else { view.muted },
                String::new(),
                src,
                snap.stream_title.clone(),
            )
        } else {
            (
                view.muted,
                if view.locked { cut(&if view.why.is_empty() { "fixed".to_string() } else { view.why }) } else { String::new() },
                source,
                String::new(),
            )
        };
        let sound = Sound {
            muted,
            locked,
            source: cut(&source_text),
            output: cut(&output),
            route: cut(&route),
            status: text(&path_json["status"]),
            summary: text(&path_json["summary"]),
            processing: cut(&crate::app::processing_words_of(&self.api, &path_json)),
            trouble: cut(&crate::radio::hide_addresses(&err_explained)),
            output_id: cut(&self.api.chosen_output().0),
            live: self.station.url().is_some(),
            station: Default::default(),
            station_name: Default::default(),
            station_public: false,
            station_title: cut(&station_title).into(),
            station_said: Default::default(),
            cast: Box::new(cast),
            dj: Default::default(),
        };
        if !sound.trouble.is_empty() && sound.trouble != self.sound.trouble {
            // The log gets the text a window gets: addresses cut to their host.
            eprintln!("{}", chilpa_i18n::t_args("chiltuipa player: trouble with the sound: {}", &[&sound.trouble]));
        }
        (self.sound, self.sound_at, self.sound_seen) = (sound.clone(), Some(Instant::now()), seen);
        sound
    }

    /// The sentence for an output that went away while the music played, or none; it also goes to the log once.
    fn output_gone(&mut self, mode: Mode, seconds: f64) -> String {
        if mode != Mode::Stopped {
            // A card that came or went makes the list again at once, not on its timer. Asked at every look: the first
            // answer only takes a note of the stacks, so a call that starts after the card went would see nothing.
            self.api.outputs_changed();
        }
        let revision = self.api.outputs_revision();
        if self.outputs_seen.0 != revision {
            self.outputs_seen = (revision, self.api.outputs().into_iter().map(|o| (o.id, o.label)).collect());
        }
        let look = Look {
            now: Instant::now(),
            mode,
            seconds: seconds.max(0.0) as u64,
            chosen: &self.api.chosen_output().0,
            listed: self.api.outputs_listed() && self.api.outputs_failure().is_none(),
            outputs: &self.outputs_seen.1,
            asked: self.asked.is_some_and(|t| t.elapsed() < ASKED),
        };
        let said = self.watch.look(&look).unwrap_or_default();
        // The list of outputs looks again by itself only while somebody watches it: the watch is on while this needs it.
        self.api.watch_outputs(self.watch.watching());
        if said != self.said && !said.is_empty() {
            eprintln!("chiltuipa player: {}", cut(&said));
        }
        self.said = said;
        self.said.clone()
    }

    /// Notes that a window asked for something just now: a pause or stop it causes is not blamed on the
    /// output. Commands of the desktop's media keys do not count: such a pause says nothing about why.
    pub fn asked_now(&mut self) {
        self.asked = Some(Instant::now());
    }

    /// How many times the sound was read from the facade: at most one in 250 ms while nothing changes.
    pub fn sound_reads(&self) -> u64 {
        self.sound_reads
    }

    /// How many paths the engine holds numbers for.
    pub fn interned_len(&self) -> usize {
        self.interned.len()
    }

    /// How many times the whole list of rows was read. It must not go up while nothing changes.
    pub fn row_reads(&self) -> u64 {
        self.reads
    }

    /// Reads the rows again if the facade's revision, or the library, says they changed. The revision
    /// is made by hashing the whole queue (25 ms at 10,000 entries in a debug build), so it is looked
    /// at only when something cheap moved (the place, the length, shuffle), after a command of ours,
    /// when the library changed, and at least every [`REVISION_EVERY`] otherwise.
    fn refresh(&mut self) {
        let now = self.api.now_playing();
        let signature = (now.index, now.queue_len, self.api.shuffle());
        let due = self.checked.is_none_or(|t| t.elapsed() >= REVISION_EVERY);
        if !(self.dirty || due || signature != self.signature) {
            return;
        }
        self.checked = Some(Instant::now());
        self.signature = signature;
        let json: serde_json::Value = serde_json::from_str(&self.api.listen_json()).unwrap_or_default();
        let revision = json["revision"].as_str().map(str::to_owned);
        if !self.dirty && revision.is_some() && revision == self.seen {
            return;
        }
        let active = json["active"].as_str().and_then(|a| a.parse::<u64>().ok()).unwrap_or(0);
        self.active = active;
        self.read_rows(active);
        self.seen = revision;
        self.dirty = false;
    }

    fn read_rows(&mut self, active: u64) {
        self.reads += 1;
        let (entries, keys) = if active == 0 { Default::default() } else { self.api.listen_rows(active, "", true) };
        let cursor = self.api.now_playing().index;
        let mut old = std::mem::take(&mut self.keys);
        self.rows.clear();
        self.items.clear();
        self.cursor_text = None;
        for (entry, key) in entries.into_iter().zip(keys) {
            let TrackEntry::Track(mut t) = entry else { continue };
            let Some(index) = crate::dj::place_of(&key) else { continue };
            match self.dj.listed(index, cursor, &t.path) {
                crate::dj::Listed::AsItIs => {}
                crate::dj::Listed::Song(song) => t = song.clone(),
                crate::dj::Listed::Hidden => continue,
            }
            let is_cursor = index == cursor;
            let is_library = matches!(u64::try_from(t.id), Ok(id) if id > 0);
            // Only the playing/cursor entry and non-library (interned) entries need text kept in memory.
            let (track, text) = if is_library {
                let text = is_cursor.then_some(ObservedText { title: t.title, artist: t.artist, album: t.album, duration_ms: t.duration_ms });
                (t.id as u64, text)
            } else {
                let mut text = ObservedText { title: t.title, artist: t.artist, album: t.album, duration_ms: t.duration_ms };
                if crate::radio::is_relay_address(&t.path) {
                    text.title = if self.station.on_stream(&t.path) {
                        self.station.name().unwrap_or_else(|| chilpa_i18n::t("Radio"))
                    } else {
                        chilpa_i18n::t("Radio")
                    };
                    text.artist = chilpa_i18n::t("Live radio");
                }
                let id = self.intern_with(&t.path, Some(text.clone()));
                (id, is_cursor.then_some(text))
            };
            // The second part of a song DJ mode mixed is the same song to a window.
            let named = key.rsplit_once(':').map_or_else(|| key.clone(), |(queue, _)| format!("{queue}:{}", self.dj.first_row(index)));
            let number = old.remove(&named).unwrap_or_else(|| {
                self.next_key += 1;
                self.next_key - 1
            });
            self.keys.insert(named, number);
            if let Some(text) = text {
                self.cursor_text = Some((index, text));
            }
            self.items.push(ObservedItem { track, key: Some(number) });
            self.rows.push(Row { key, index });
        }
    }

    fn intern_with(&mut self, path: &str, text: Option<ObservedText>) -> u64 {
        let number = *self.by_path.entry(path.to_owned()).or_insert_with(|| {
            self.next_interned += 1;
            self.next_interned - 1
        });
        let name = if crate::radio::is_relay_address(path) {
            chilpa_i18n::t("Radio")
        } else {
            path.rsplit('/').next().unwrap_or(path).to_owned()
        };
        let round = self.round;
        let entry = self.interned.entry(number).or_insert_with(|| Interned {
            path: path.to_owned(),
            used: round,
            text: ObservedText { title: name, artist: String::new(), album: String::new(), duration_ms: 0 },
        });
        entry.used = round;
        if let Some(text) = text {
            entry.text = text;
        }
        number
    }

    /// Lets go of the numbers of paths that are not in the queue, unless a command asked for them in this round or
    /// the one before (the host gives the numbers before the command that uses them). Without it a long-lived player
    /// would keep every path a window ever named.
    fn let_go(&mut self) {
        self.round += 1;
        if self.interned.is_empty() && self.by_path.is_empty() {
            return;
        }
        let (round, queued): (u64, std::collections::HashSet<u64>) = (self.round, self.items.iter().map(|i| i.track).collect());
        self.interned.retain(|number, i| queued.contains(number) || i.used + 1 >= round);
        let interned = &self.interned;
        self.by_path.retain(|_, number| interned.contains_key(number));
    }

    /// The files behind these track numbers, in order. `None` if one cannot be found.
    fn paths_of(&mut self, tracks: &[u64]) -> Option<Vec<String>> {
        let ids: Vec<i64> = tracks.iter().filter(|t| **t < INTERNED_FROM).filter_map(|t| i64::try_from(*t).ok()).collect();
        let mut library = if ids.is_empty() {
            Vec::new()
        } else {
            let found = self.api.reader()?.paths(&ids);
            if found.len() != ids.len() {
                return None;
            }
            found
        }
        .into_iter();
        tracks.iter().map(|t| if *t < INTERNED_FROM { library.next() } else { self.interned.get(t).map(|i| i.path.clone()) }).collect()
    }

    fn enqueue(&mut self, tracks: &[u64], at: EnqueueAt) -> Result<(), EngineError> {
        let paths = self.paths_of(tracks).ok_or(EngineError::Failed)?;
        let (playing, active) = (self.api.now_playing().playing, self.active);
        match (at, playing || active == 0) {
            (EnqueueAt::After(_), _) => return Err(EngineError::Unsupported),
            (EnqueueAt::Next, true) => self.api.play_next_here(&paths),
            (EnqueueAt::Later, true) => self.api.enqueue_here(&paths),
            (_, false) => {
                self.refresh();
                let (before, target) = (self.rows.len(), self.rows.iter().position(|r| r.index == self.api.now_playing().index).and_then(|c| self.rows.get(c + 1)).map(|r| r.key.clone()));
                self.api.listen_add(active, &paths);
                if let (EnqueueAt::Next, Some(target)) = (at, target) {
                    self.dirty = true;
                    self.refresh();
                    let added: Vec<String> = self.rows[before.min(self.rows.len())..].iter().map(|r| r.key.clone()).collect();
                    for key in added {
                        self.api.listen_row_action(&key, "move", &target);
                    }
                }
            }
        }
        Ok(())
    }

    fn order(&mut self, order: Option<Order>) {
        match order {
            Some(Order::Open(wire)) => {
                let (device, exact) = self.api.chosen_output();
                self.api.play_url(&wire, &device, exact);
            }
            Some(Order::Stop) => self.api.stop(),
            None => {}
        }
    }

    /// Goes to this place in the song that is heard.
    fn seek_to(&mut self, seconds: f64) {
        self.dj.seek(&mut self.api, seconds);
    }

    fn say(&mut self, line: String) {
        (self.station_said, self.station_said_at) = (line, Some(Instant::now()));
    }

    /// The station of the last run, at the first look after the start.
    fn look_for_the_station(&mut self) {
        let now = self.api.now_playing();
        let left = self.station.restore_left(&now.path, now.live, !now.playing || now.paused, self.api.keep_queue(), crate::radio::load_stations);
        if let Some(left) = left {
            take_out(&mut self.api, |path| path == left);
            self.dirty = true;
        }
    }

    /// Other music, or none, is the source now. Hands any active speaker back to Chilpa before starting a song.
    fn let_station_go(&mut self) {
        if let Some(target) = self.station.take_speaker_for_chilpa() {
            self.cast_pending = true;
            self.api.cast_connect_device(target.device);
        }
        self.station.clear();
        self.station_said.clear();
    }

    /// Starts other music. While the station's stream stands in the queue it stays the source until that queue was
    /// replaced: the facade starts nothing when none of the songs can be played, and the station then plays on.
    fn start_other(&mut self, start: impl FnOnce(&mut Chilpa)) {
        let in_queue = self.station_in_queue();
        if !in_queue {
            self.let_station_go();
        }
        start(&mut self.api);
        if in_queue && !self.station_in_queue() {
            self.let_station_go();
        }
    }

    fn station_in_queue(&self) -> bool {
        self.api.queue_paths().iter().any(|path| self.station.on_stream(path))
    }

    /// The sleep timer, after the facade was polled. While a station is the source the listener's time holds through
    /// its breaks; at that time the station ends for good and is not joined again. `played`: something played before the poll.
    fn sleep_look(&mut self, now: Instant, played: bool) {
        let on_station = self.station.url().is_some();
        match self.sleep.look(now, self.api.sleep_timer_remaining()) {
            Act::Rest => {}
            // The facade's timer ran out in this very poll, a moment before the note of it here.
            Act::Again(left) if on_station && left > POLL_EVERY => self.api.set_sleep_timer(Some(left)),
            act => {
                self.sleep.off();
                if on_station {
                    self.station.stop();
                    self.api.stop();
                    self.station_said.clear();
                } else if played && !matches!(act, Act::Again(left) if left > POLL_EVERY) {
                    // The facade stopped in its poll. With time left the queue ended or was stopped, and nothing is due.
                    // A speaker that played nothing may refuse a stop; nothing is said of it.
                    crate::app::speaker_told(&mut self.api, &mut self.speaker_stop, now);
                }
            }
        }
        if let Some(refused) = crate::app::look_at_speaker(&mut self.api, &mut self.speaker_stop, now) {
            self.say(refused);
        }
    }

    /// Makes this station the source, with what the saved list knows about it.
    fn play_station(&mut self, url: &str, name: &str, public: bool) -> Result<(), EngineError> {
        let url = crate::radio::check_station_url(url).map_err(|_| EngineError::Failed)?;
        if !self.station.cast_active() {
            if self.station.reclaim_speaker() {
                self.api.stop();
            } else if let Some(dest_name) = self.api.cast_destination() {
                let status = read_cast_state(&self.api).0;
                let target = match crate::station_cast::lookup_target(&status.chosen_id, &dest_name, &status.protocol) {
                    Ok(t) => t,
                    Err(msg) => {
                        self.say(msg);
                        return Err(EngineError::Failed);
                    }
                };
                self.api.stop();
                self.api.cast_disconnect();
                self.cast_pending = false;
                if let Err(msg) = self.station.switch_to_speaker(
                    target,
                    true,
                    Some(f64::from(self.volume.1) / 100.0),
                ) {
                    self.say(msg);
                    return Err(EngineError::Failed);
                }
            }
        }
        let saved = crate::radio::load_stations().items.into_iter().find(|s| s.url == url);
        let station = match saved {
            Some(station) => station,
            None => crate::radio::Station { public, ..crate::radio::Station::new(name, &url, "", "").map_err(|_| EngineError::Failed)? },
        };
        let path = self.api.now_playing().path.clone();
        self.say(chilpa_i18n::t_args("Connecting to {}.", &[&station.display_name()]));
        self.station.play(station, path);
        Ok(())
    }

    /// Next or previous while a station is the source; false when none is.
    fn step_station(&mut self, dir: isize) -> bool {
        if self.station.url().is_none() {
            return false;
        }
        match self.station.neighbour(&crate::radio::load_stations(), dir) {
            Some(station) => {
                let _ = self.play_station(&station.url, &station.name, station.public);
            }
            None => self.say(chilpa_i18n::t("No saved stations to switch to.")),
        }
        true
    }

    fn run_queue(&mut self, cmd: QueueCmd) -> Result<(), EngineError> {
        match cmd {
            QueueCmd::Enqueue { tracks, at } => self.enqueue(&tracks, at),
            QueueCmd::PlayTracks { tracks, start } => {
                let paths = self.paths_of(&tracks).ok_or(EngineError::Failed)?;
                self.start_other(|api| api.play_from(&paths, start));
                Ok(())
            }
            QueueCmd::PlayIndex(i) => {
                let key = self.rows.get(i).ok_or(EngineError::Failed)?.key.clone();
                let key = self.dj.before_play(&mut self.api, &key);
                if self.api.listen_row_action(&key, "play", "") {
                    self.let_station_go();
                    Ok(())
                } else {
                    Err(EngineError::Failed)
                }
            }
            QueueCmd::Remove(at) => {
                // All that can go go; the entry that plays is refused by the facade and that is `Failed`.
                let keys: Vec<String> = at.iter().filter_map(|i| self.rows.get(*i).map(|r| r.key.clone())).collect();
                let all = keys.len() == at.len();
                let refused = keys.iter().map(|key| self.api.listen_row_action(key, "remove", "")).filter(|done| !done).count();
                if all && refused == 0 { Ok(()) } else { Err(EngineError::Failed) }
            }
            QueueCmd::Move { from, after } => self.move_row(from, after),
            QueueCmd::Clear => {
                self.let_station_go();
                self.station.stop_handed();
                self.api.clear_queue();
                Ok(())
            }
            QueueCmd::SaveAs(_) if self.dj.is_in_queue() => {
                self.say(self.dj.holds_saving().unwrap_or_default());
                Ok(())
            }
            QueueCmd::SaveAs(name) => {
                self.api.listen_command("saveNamed", "", &name);
                Ok(())
            }
        }
    }

    /// Moves a row to just after another (`None`: to the front). The facade's `move` puts the entry
    /// where the target stands: after it when it moves forward, before it when it moves back. So
    /// "after A" is A itself going forward, and the entry that follows A going back.
    fn move_row(&mut self, from: usize, after: Option<usize>) -> Result<(), EngineError> {
        let key = self.rows.get(from).ok_or(EngineError::Failed)?.key.clone();
        let target = match after {
            Some(a) if a >= self.rows.len() => return Err(EngineError::Failed),
            Some(a) if from < a => self.rows[a].key.clone(),
            Some(a) => match self.rows.get(a + 1) {
                Some(next) if a + 1 != from => next.key.clone(),
                _ => return Ok(()),
            },
            None if from == 0 => return Ok(()),
            None => self.rows[0].key.clone(),
        };
        if self.api.listen_row_action(&key, "move", &target) { Ok(()) } else { Err(EngineError::Failed) }
    }
}

/// Plays or queues what was found.
fn act_on(api: &mut Chilpa, found: &[chilpa_api::FoundRow], act: &str) {
    // Songs go to the facade together so a play launches with the whole list in its queue
    // rather than launching the first track alone and appending the rest behind it.
    if !found.is_empty() && found.iter().all(|r| r.kind() == 4) {
        let what = match act {
            "play" => "play",
            "next" => "next",
            _ => "queue",
        };
        api.act_on_found_songs(found, what, "");
    } else {
        // The first row of a play starts and replaces the queue; the rest of the list follows it. Songs for "next" go last to
        // first, so that they stand in the order they were given.
        let order: Vec<(usize, &str)> = match act {
            "play" => found.iter().enumerate().map(|(i, _)| (i, if i == 0 { "play" } else { "queue" })).collect(),
            "next" => (0..found.len()).rev().map(|i| (i, "next")).collect(),
            "later" => (0..found.len()).map(|i| (i, "queue")).collect(),
            _ => (0..found.len()).map(|i| (i, "queue")).collect(),
        };
        for (i, what) in order {
            api.act_on_found(found, i, what);
        }
    }
}

fn depth(v: &serde_json::Value) -> usize {
    match v {
        serde_json::Value::Array(a) => 1 + a.iter().map(depth).max().unwrap_or(0),
        serde_json::Value::Object(o) => 1 + o.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// Every string of what a service said, without control characters.
fn clean_json(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::String(s) => Value::String(s.chars().filter(|c| !c.is_control()).collect()),
        Value::Array(a) => Value::Array(a.into_iter().map(clean_json).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k.chars().filter(|c| !c.is_control()).collect(), clean_json(v))).collect()),
        other => other,
    }
}

/// A hit of a service as the window sent it, in the form Chilpa's facade takes. The type of the hit is not exported
/// by chilpa-api, so the row is made empty and filled.
fn found_of(card: chilpa_chiltuipa_remote::FoundCard) -> chilpa_api::FoundRow {
    let mut row = chilpa_api::FoundRow::Remote(Default::default());
    if let chilpa_api::FoundRow::Remote(f) = &mut row {
        f.name = card.source.clone();
        f.source = card.source;
        f.id = card.id;
        // What a service says is untrusted: no control characters, and a picture only from http(s).
        let plain = |t: String| t.chars().filter(|c| !c.is_control()).collect::<String>();
        f.title = plain(card.title);
        f.detail = plain(card.detail);
        f.art = if card.art.starts_with("https://") { card.art } else { String::new() };
        f.duration_ms = card.duration_ms;
        f.collection = card.collection;
        f.entity = card.entity;
        f.item = serde_json::from_str(&card.item).ok().filter(|v: &serde_json::Value| v.is_object() && depth(v) <= 8).map(clean_json);
    }
    row
}

impl Engine for FacadeEngine {
    fn observe(&mut self) -> Observed {
        let _keep = crate::services::Keeping::new();
        self.look_for_the_station();
        self.refresh();
        let now = self.api.now_playing();
        let (playing, paused, now_live, seconds, total) = (now.playing, now.paused, now.live, now.seconds, now.total_seconds);
        let (path, index, mut title, mut artist, mut album) = (now.path.clone(), now.index, now.title.clone(), now.artist.clone(), now.album.clone());
        let heard = self.dj.heard(index, seconds);
        let mixed = heard.is_some();
        let (seconds, total) = heard.as_ref().map_or((seconds, total), |heard| (heard.seconds, heard.total));
        if let Some(heard) = heard {
            (title, artist, album) = (heard.row.title, heard.row.artist, heard.row.album);
        }
        let raw_error = now.error.clone();
        if !path.is_empty() {
            self.last_remote_path = if path.starts_with("remote:") { path.clone() } else { String::new() };
        }
        let still = crate::server_watch::stands_still(&self.api) && self.station.url().is_none();
        let api = &mut self.api;
        match self.server_watch.observe(Instant::now(), still, &raw_error, || crate::server_watch::look_at_end(api)) {
            crate::server_watch::Action::None => {}
            crate::server_watch::Action::Wait { notice } => eprintln!("chiltuipa player: {}", chilpa_chiltuipa_open::plain(&notice, 240)),
            crate::server_watch::Action::Resume { path, notice } => {
                let row = crate::server_watch::passed_over(&mut self.api, &path);
                if row.is_some_and(|key| self.api.listen_row_action(&key, "play", "")) {
                    eprintln!("chiltuipa player: {}", chilpa_chiltuipa_open::plain(&notice, 240));
                }
            }
        }
        let current = self.rows.iter().position(|r| r.index == index);
        let restored = self.station.is_restored_stopped();
        let is_live = self.station.url().is_some()
            || ((playing || current.is_some()) && (now_live || path.starts_with("http://") || path.starts_with("https://")));
        if self.cast_open && self.api.offline() {
            self.api.cast_picker(false);
        }
        let revision = self.api.volume_revision();
        let radio_snap = self.station.cast_snapshot();
        if let Some(snap) = &radio_snap {
            if snap.volume_known {
                self.volume.1 = snap.volume;
            }
        } else if self.volume.0 != revision || self.api.cast_destination().is_some() {
            self.volume = (revision, self.api.player_volume().percent);
        }
        let repeat = match self.api.repeat() {
            FacadeRepeat::Off => Repeat::Off,
            FacadeRepeat::All => Repeat::All,
            FacadeRepeat::One => Repeat::One,
        };
        let mode = if restored {
            Mode::Stopped
        } else if let Some(snap) = radio_snap.as_ref().filter(|s| !self.station.cast_switching || matches!(s.phase, crate::station_cast::CastPhase::Playing)) {
            match snap.phase {
                crate::station_cast::CastPhase::Playing => Mode::Playing,
                crate::station_cast::CastPhase::Paused | crate::station_cast::CastPhase::Stopped => Mode::Paused,
                crate::station_cast::CastPhase::Connecting | crate::station_cast::CastPhase::Failed => Mode::Stopped,
            }
        } else {
            match (playing, paused) {
                (true, false) => Mode::Playing,
                (true, true) => Mode::Paused,
                _ => Mode::Stopped,
            }
        };
        let gone = if self.api.cast_destination().is_some() || self.station.cast_active() {
            self.api.watch_outputs(false);
            String::new()
        } else {
            self.output_gone(mode, seconds)
        };
        let live = if is_live {
            let station_name = self.station.name().unwrap_or_default();
            // Until the station's stream is what plays (or while restored stopped), the title is not an announced song.
            let title = if let Some(snap) = &radio_snap {
                if restored { "" } else { snap.stream_title.as_str() }
            } else if self.station.url().is_none() || (!restored && self.station.on_stream(&path)) {
                title.as_str()
            } else {
                ""
            };
            let (shown_title, shown_artist) = crate::radio::format_now_playing(&station_name, title, &path);
            Some(ObservedText { title: shown_title, artist: shown_artist, album: String::new(), duration_ms: 0 })
        } else {
            (playing && !title.is_empty()).then(|| ObservedText { title, artist, album, duration_ms: (total.max(0.0) * 1000.0) as u64 })
        };
        Observed {
            queue: self.items.clone(),
            current,
            mode,
            position_ms: if restored || radio_snap.is_some() { 0 } else { (seconds.max(0.0) * 1000.0) as u64 },
            rate_milli: 1000,
            volume: self.volume.1,
            shuffle: self.api.shuffle(),
            stop_after: self.dj.is_last(&self.api),
            repeat,
            now_playing: current.and_then(|_| live.or_else(|| self.cursor_text.as_ref().map(|(_, t)| t.clone()))),
            texts: HashMap::new(),
            sound: {
                let mut sound = self.read_sound();
                sound.live = is_live;
                if mixed {
                    crate::dj::mark_sound(&mut sound.status, &mut sound.summary, &mut sound.processing);
                }
                sound.dj = Box::new(self.dj.coming(&self.api).into());
                sound.station = self.station.url().unwrap_or_default().into();
                sound.station_name = cut(&self.station.name().unwrap_or_default()).into();
                sound.station_public = self.station.active.as_ref().is_some_and(|a| a.station.public);
                sound.station_said = cut(&self.station_said).into();
                if let Some(active) = &self.station.active {
                    // While the station sounds an error is about something else, such as music that could not start.
                    if !playing && radio_snap.is_none() {
                        sound.trouble = if sound.trouble.is_empty() { cut(&active.last_error) } else { crate::radio::classify_error(&sound.trouble).to_string() };
                    }
                }
                // Ours says which output and where playback stands; Chilpa's, when it said something, follows.
                if let Some(waiting) = self.server_watch.notice() {
                    sound.trouble = cut(&waiting);
                } else if !gone.is_empty() {
                    sound.trouble = if sound.trouble.is_empty() { cut(&gone) } else { cut(&format!("{gone} {}", sound.trouble)) };
                }
                sound
            },
            server_setup: {
                let s = self.api.server_setup();
                chilpa_chiltuipa_remote::state::ServerSetup {
                    step: s.step.clone(),
                    error: s.error.clone(),
                    busy: s.busy,
                    product: s.product.clone(),
                    code: s.code.clone(),
                    link: s.link.clone(),
                    api_key: s.api_key,
                    choices: s.choices.clone(),
                }
            },
            servers: self.read_servers(),
        }
    }

    fn player(&mut self, cmd: PlayerCmd) -> Result<(), EngineError> {
        let _keep = crate::services::Keeping::new();
        self.look_for_the_station();
        let now = self.api.now_playing();
        let (playing, paused, live, seconds, total, path) = (now.playing, now.paused, now.live, now.seconds, now.total_seconds, now.path.clone());
        let on_a_station = self.station.url().is_some() || live || crate::radio::is_relay_address(&path);
        match cmd {
            // The music only waits for its server: the pause key ends that, the next press plays.
            PlayerCmd::Pause | PlayerCmd::Toggle if self.server_watch.is_waiting() => self.server_watch.cancel(),
            // As the window does it (app/actions.rs): resume what is paused, else play the chosen queue.
            PlayerCmd::Play if self.station.url().is_some() && (!playing || paused || self.station.is_restored_stopped() || self.station.cast_paused()) => {
                if !self.station.busy(playing && !paused) {
                    self.station.start();
                }
            }
            PlayerCmd::Play if crate::radio::is_relay_address(&path) => {}
            PlayerCmd::Play if paused => self.api.set_paused(false),
            PlayerCmd::Play if !playing => {
                self.api.listen_command("play", "", "");
            }
            PlayerCmd::Play => {}
            PlayerCmd::Pause if self.station.cast_active() => {
                if self.station.cast_playing() || self.station.busy(false) {
                    self.station.stop();
                    let said = self.station.name().map_or_else(
                        || chilpa_i18n::t("Stopped connecting to radio station."),
                        |n| chilpa_i18n::t_args("Stopped {}.", &[&n]),
                    );
                    self.say(said);
                }
            }
            PlayerCmd::Pause if playing && !paused => self.api.set_paused(true),
            PlayerCmd::Pause => {}
            PlayerCmd::Toggle if self.station.url().is_some() => {
                if self.station.cast_active() {
                    let (order, said) = self.station.toggle(self.station.cast_playing() || self.station.cast_connecting());
                    self.order(order);
                    self.say(said);
                } else if paused && !self.station.is_restored_stopped() {
                    self.api.set_paused(false);
                } else {
                    let (order, said) = self.station.toggle(playing && !paused);
                    self.order(order);
                    self.say(said);
                }
            }
            PlayerCmd::Toggle if crate::radio::is_relay_address(&path) => {}
            PlayerCmd::Toggle => {
                if live {
                    if playing && !paused {
                        self.server_watch.cancel();
                        self.last_remote_path.clear();
                        self.api.stop();
                    } else if !playing {
                        self.api.listen_command("play", "", "");
                    } else {
                        self.api.set_paused(false);
                    }
                } else {
                    self.api.set_paused(playing && !paused);
                }
            }
            PlayerCmd::Stop => {
                self.server_watch.cancel();
                self.last_remote_path.clear();
                self.station.stop();
                self.api.stop();
            }
            PlayerCmd::Next => {
                if !self.step_station(1) && !self.dj.before_next(&mut self.api) {
                    self.api.next_track();
                }
            }
            // The same key as a window of its own (`App::previous`): it restarts the track or goes back, as the setting says.
            PlayerCmd::Previous => {
                if !self.step_station(-1) {
                    let (device, exact) = self.api.chosen_output();
                    let pressed = self.dj.before_back(&self.api);
                    self.api.back_pressed(&device, exact);
                    self.dj.after_back(&mut self.api, pressed);
                }
            }
            PlayerCmd::Station { url, name, public } => {
                self.server_watch.cancel();
                self.last_remote_path.clear();
                self.play_station(&url, &name, public)?;
            }
            PlayerCmd::Seek { .. } | PlayerCmd::SeekBy { .. } if on_a_station => {
                self.say(chilpa_i18n::t("Cannot seek in live radio."));
            }
            PlayerCmd::Seek { to_ms } => self.seek_to(to_ms as f64 / 1000.0),
            PlayerCmd::SeekBy { by_ms } => {
                let (seconds, total) = self.dj.heard(self.api.now_playing().index, seconds).map_or((seconds, total), |heard| (heard.seconds, heard.total));
                let to = (seconds + by_ms as f64 / 1000.0).max(0.0);
                self.seek_to(if total > 0.0 { to.min(total) } else { to });
            }
            PlayerCmd::SetVolume(v) => {
                if self.station.cast_active() {
                    self.station.cast_set_volume(f64::from(v) / 100.0);
                    self.volume.1 = v;
                } else {
                    if self.api.player_volume().locked {
                        return Err(EngineError::Failed);
                    }
                    self.api.set_player_volume(v);
                }
            }
            PlayerCmd::Mute(on) => {
                if self.station.cast_active() {
                    self.station.cast_set_muted(on);
                } else {
                    self.api.set_player_muted(on);
                }
            }
            PlayerCmd::Sleep(0) => {
                self.sleep.off();
                self.api.set_sleep_timer(None);
            }
            PlayerCmd::Sleep(minutes) => self.api.sleep_in_minutes(i32::try_from(minutes).unwrap_or(i32::MAX)),
            PlayerCmd::StopAfter(on) => {
                if on {
                    let now = self.api.now_playing();
                    if !now.playing {
                        return Err(EngineError::Failed);
                    }
                    self.api.set_stop_after(Some(now.index));
                } else {
                    self.api.set_stop_after(None);
                }
            }
            PlayerCmd::Set { key, value } if key == crate::dj::KEY => {
                let said = self.dj.switch(&mut self.api, &value).unwrap_or_else(|why| why);
                self.say(said);
            }
            PlayerCmd::Set { key, value } => {
                // What `:set` does in a window, for the keys of the sound path only.
                if !is_player_setting(&key) || !apply_setting(&mut self.api, &key, &value) && !self.api.adjust(&key, &value) {
                    return Err(EngineError::NotFound);
                }
            }
            PlayerCmd::SetOutput(id) => {
                // An id nobody lists is an error for the window, not a silent "done".
                if !chilpa_chiltuipa_outputs::read(&self.api).iter().any(|group| group.outputs.iter().any(|item| item.id == id)) {
                    return Err(EngineError::NotFound);
                }
                let order = self.station.leave_speaker_to_local();
                let cast_pending = std::mem::take(&mut self.cast_pending);
                use_local_output(&mut self.api, &id, cast_pending);
                self.order(order);
            }
            PlayerCmd::CastWatch(open) => {
                self.cast_open = open;
                if open && !self.api.offline() {
                    self.api.cast_picker(true);
                    self.api.cast_discover();
                } else {
                    self.api.cast_picker(false);
                }
            }
            PlayerCmd::CastConnect { protocol, id } => {
                if !id.is_empty() && self.station.active.is_some() {
                    // Also for the station of the last run, which has not been joined yet: it starts on this speaker.
                    let full_id = chilpa_chiltuipa_outputs::speaker_id(&protocol, &id);
                    let device = match crate::station_cast::lookup_device(&full_id) {
                        Ok(d) => d,
                        Err(msg) => {
                            self.say(msg);
                            return Err(EngineError::Failed);
                        }
                    };
                    let had_chilpa = self.api.cast_destination().is_some();
                    if had_chilpa {
                        self.api.cast_disconnect();
                    }
                    self.cast_pending = false;
                    if let Err(msg) = self.station.switch_to_speaker(
                        crate::station_cast::CastTarget { output_id: full_id, device },
                        had_chilpa,
                        Some(f64::from(self.volume.1) / 100.0),
                    ) {
                        self.say(msg);
                        return Err(EngineError::Failed);
                    }
                } else {
                    self.station.unpark_speaker();
                    self.cast_pending = !id.is_empty();
                    self.api.cast_connect(&protocol, &id);
                }
            }
            PlayerCmd::Shuffle(_) | PlayerCmd::Repeat(RepeatMode::One) if self.dj.holds_order().is_some() => {
                self.say(self.dj.holds_order().unwrap_or_default());
            }
            PlayerCmd::Shuffle(on) => self.api.set_shuffle(on),
            PlayerCmd::Repeat(mode) => self.api.set_repeat(match mode {
                RepeatMode::All => FacadeRepeat::All,
                RepeatMode::One => FacadeRepeat::One,
                _ => FacadeRepeat::Off,
            }),
            PlayerCmd::SyncServer(id) => {
                self.api.sync_server(id);
                self.servers_dirty = true;
            }
            PlayerCmd::SetServerEnabled(id, on) => {
                if !self.api.set_server_enabled(id, on) {
                    return Err(EngineError::Failed);
                }
                self.servers_dirty = true;
                self.library_rev += 1;
            }
            PlayerCmd::RemoveServer(id) => {
                if !self.api.remove_server(id) {
                    return Err(EngineError::Failed);
                }
                self.servers_dirty = true;
                self.library_rev += 1;
            }
            PlayerCmd::Rate { kind, id, stars } => {
                if !self.api.rate_as(&kind, id, stars) {
                    return Err(EngineError::Failed);
                }
            }
            PlayerCmd::SetFavorite { kind, key, on } => {
                if !self.api.set_favorite(&kind, &key, on) {
                    return Err(EngineError::Failed);
                }
            }
            PlayerCmd::AddToPlaylist { playlist, tracks } => {
                let res = self.api.add_track_ids_to_playlist(playlist, &tracks);
                if res.rejected {
                    return Err(EngineError::Failed);
                }
            }
            PlayerCmd::DeletePlaylist(playlist) => {
                // Only a server's: one of the library's own is the window's to delete, after its question.
                let Some(list) = self.api.playlist(playlist) else { return Err(EngineError::NotFound) };
                if list.mixed || !list.writable {
                    return Err(EngineError::Failed);
                }
                // Chilpa refuses it while an earlier change is on its way, which must not pass for this one.
                if crate::app::change_pending(&mut self.api, playlist) {
                    return Err(EngineError::Failed);
                }
                self.api.delete_playlist(playlist);
                if !crate::app::change_pending(&mut self.api, playlist) && self.api.playlist(playlist).is_some() {
                    return Err(EngineError::Failed);
                }
            }
            PlayerCmd::ServerSetup(action) => {
                use chilpa_chiltuipa_remote::ServerSetupCmd;
                match action {
                    ServerSetupCmd::Begin { provider } => self.api.setup_server(&provider),
                    ServerSetupCmd::Address { address } => self.api.setup_address(&address),
                    ServerSetupCmd::SignIn { user, secret, as_key } => self.api.setup_sign_in(&user, secret.as_str(), as_key),
                    ServerSetupCmd::SendPassword { user, secret, only_here } => self.api.setup_send_password(&user, secret.as_str(), only_here),
                    ServerSetupCmd::Pick { identity } => self.api.setup_pick_server(&identity),
                    ServerSetupCmd::Finish { libraries } => {
                        if !self.api.setup_finish(&libraries) && self.api.server_setup().error.is_empty() {
                            return Err(EngineError::Failed);
                        }
                    }
                    ServerSetupCmd::Cancel => self.api.setup_cancel(),
                    ServerSetupCmd::Unknown => return Err(EngineError::Unsupported),
                }
                self.servers_dirty = true;
            }
        }
        Ok(())
    }

    fn queue(&mut self, cmd: QueueCmd) -> Result<(), EngineError> {
        let _keep = crate::services::Keeping::new();
        self.refresh();
        let result = self.run_queue(cmd);
        // Whatever it did, the rows are read again at the next look.
        self.dirty = true;
        self.let_go();
        result
    }

    fn found(&mut self, act: &str, rows: Vec<chilpa_chiltuipa_remote::FoundCard>) -> Result<(), EngineError> {
        let _keep = crate::services::Keeping::new();
        self.refresh();
        // Only a plugin this player has loaded and enabled; nothing of an unknown one is taken into the catalogue or the library.
        let plugins = self.api.plugins();
        if !rows.iter().all(|r| plugins.iter().any(|p| p.id == r.source && matches!(p.state.as_str(), "fine" | "stumbling"))) {
            return Err(EngineError::NotFound);
        }
        let found: Vec<chilpa_api::FoundRow> = rows.into_iter().map(found_of).collect();
        if act == "play" {
            self.start_other(|api| act_on(api, &found, act));
        } else {
            act_on(&mut self.api, &found, act);
        }
        self.dirty = true;
        Ok(())
    }

    fn save(&mut self) -> Result<(), EngineError> {
        let _keep = crate::services::Keeping::new();
        // The facade writes the queue as it is edited; this writes it down once more, with the
        // place in it. Only if the user keeps the queue: a save never changes that setting, and
        // `set_keep_queue(false)` would delete the files.
        if self.api.keep_queue() {
            self.api.set_keep_queue(true);
        }
        Ok(())
    }

    fn library_rev(&mut self) -> u64 {
        let _keep = crate::services::Keeping::new();
        self.library_rev
    }

    fn intern(&mut self, path: &str) -> Option<u64> {
        let _keep = crate::services::Keeping::new();
        if path.is_empty() || path.len() > MAX_PATH || path.contains('\0') {
            return None;
        }
        Some(self.intern_with(path, None))
    }

    fn text(&mut self, track: u64) -> Option<ObservedText> {
        let _keep = crate::services::Keeping::new();
        self.interned.get(&track).map(|i| i.text.clone())
    }

    fn tick(&mut self) {
        let _keep = crate::services::Keeping::new();
        let now = Instant::now();
        if self.last_poll.is_some_and(|t| now.duration_since(t) < POLL_EVERY) {
            return;
        }
        self.last_poll = Some(now);
        let last = crate::station::is_last(&self.api);
        let played = self.api.now_playing().playing;
        self.api.poll();
        self.sleep_look(Instant::now(), played);
        let turn = self.dj.tick(&mut self.api);
        self.dirty |= turn.changed;
        if let Some(said) = turn.said {
            self.say(said);
        }
        if self.api.library_changed() {
            self.library_rev += 1;
            self.dirty = true;
            self.servers_dirty = true;
        }
        self.look_for_the_station();
        let now = self.api.now_playing();
        let (playing, seconds, error, path) = (now.playing, now.seconds, now.error.clone(), now.path.clone());
        let had = self.station.url().is_some();
        self.cast_pending |= connect_waiting_speaker(&mut self.api, &mut self.station);
        let (speaker, loading) = (self.api.cast_destination(), self.api.awaiting_audio());
        let turn = self.station.tick(Heard { playing, seconds, error: &error, path: &path, last, speaker: speaker.as_deref(), loading });
        self.order(turn.order);
        if let Some(said) = turn.said {
            self.say(said);
        } else if had && self.station.url().is_none() || self.station_said_at.is_some_and(|at| at.elapsed() >= SAID_FOR) {
            self.station_said.clear();
            self.station_said_at = None;
        }
    }

    fn similar_artists(&mut self, artist: &str) -> Result<(Vec<String>, bool), EngineError> {
        let _keep = crate::services::Keeping::new();
        let text = self.api.artist_network(artist);
        Ok(crate::app::similar_names_in(&text))
    }

    fn busy(&mut self) -> bool {
        let _keep = crate::services::Keeping::new();
        self.look_for_the_station();
        let now = self.api.now_playing();
        let playing = !self.station.is_restored_stopped() && now.playing && !now.paused;
        // Music that waits for its server goes on by itself: the player must still be there then.
        // A server that is being read is read to its end, or the next start would begin at its first page (#466).
        self.server_watch.is_waiting() || self.station.busy(playing) || reading_holds(self.reading_since, Instant::now())
    }
}

impl Drop for FacadeEngine {
    /// The relay ends with the player: its address goes out of the queue before the facade saves that.
    fn drop(&mut self) {
        self.dj.leave(&mut self.api);
        if self.station.opened || self.station.speakers_to_stop() {
            self.station.leave();
            forget_relay(&mut self.api);
        }
    }
}

/// Takes the address of a station's relay out of every queue. What else is in them stays, in its order.
pub fn forget_relay(api: &mut Chilpa) {
    take_out(api, crate::radio::is_relay_address);
}

/// Takes the addresses out of every queue that `gone` names. What else is in them stays, in its order.
pub fn take_out(api: &mut Chilpa, gone: impl Fn(&str) -> bool) {
    let lists: serde_json::Value = serde_json::from_str(&api.listen_json()).unwrap_or_default();
    let ids = lists["tabs"].as_array().into_iter().flatten().filter_map(|tab| tab["id"].as_str()?.parse::<u64>().ok());
    for id in ids {
        let mut paths = api.listen_paths(id);
        let before = paths.len();
        paths.retain(|path| !gone(path));
        if paths.len() < before {
            api.listen_replace(id, &paths);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::radio::hide_addresses;

    #[test]
    fn heap_trim_triggers_only_when_sync_finishes() {
        let mut was_syncing = false;
        assert!(!super::sync_finished(&mut was_syncing, false));
        assert!(!super::sync_finished(&mut was_syncing, true));
        assert!(!super::sync_finished(&mut was_syncing, true));
        assert!(super::sync_finished(&mut was_syncing, false));
        assert!(!super::sync_finished(&mut was_syncing, false));
        assert!(!super::sync_finished(&mut was_syncing, true));
        assert!(super::sync_finished(&mut was_syncing, false));
    }

    #[test]
    fn a_reading_keeps_the_player_but_not_for_ever() {
        let start = std::time::Instant::now();
        assert!(!super::reading_holds(None, start));
        assert!(super::reading_holds(Some(start), start));
        assert!(super::reading_holds(Some(start), start + super::READS_AT_MOST - std::time::Duration::from_secs(1)));
        assert!(!super::reading_holds(Some(start), start + super::READS_AT_MOST));
    }

    const TOKEN: &str = "SECRET-TOKEN-4711";

    #[test]
    fn an_address_in_the_trouble_is_cut_to_its_host_before_it_leaves_the_player() {
        let said = [
            format!("could not open https://alice:hunter2@media.example:8443/rest/stream?id=7&t={TOKEN}&s=abc (403)"),
            format!("http://[::1]:4533/stream?token={TOKEN} refused"),
            format!("two: \"ftp://u:{TOKEN}@one.example/x\" and <https://two.example/y?k={TOKEN}>."),
            format!("no address here, token={TOKEN} stays (it is no address)"),
        ];
        let want = [
            "could not open https://media.example (403)",
            "http://[::1] refused",
            "two: \"ftp://one.example\" and <https://two.example>.",
            "no address here, token=SECRET-TOKEN-4711 stays (it is no address)",
        ];
        for (text, want) in said.iter().zip(want) {
            assert_eq!(hide_addresses(text), want);
        }
        // What goes into the log is the same text.
        assert!(!hide_addresses(&said[0]).contains(TOKEN));
    }
}
