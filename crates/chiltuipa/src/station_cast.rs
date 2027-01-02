//! Direct speaker casting for internet radio via `chilpa-cast`.
//!
//! Unlike songs and files, a radio station is never proxied from `PlayRelay`:
//! the station's resolved stream URL goes directly to the speaker (`connect(&Device)`),
//! keeping our loopback relay on `127.0.0.1`. While the speaker plays the audio,
//! `TitleProber` reads announced song titles via the smallest endpoint the
//! station offers (`/status-json.xsl`, `/7.html`, HLS tags, or a one-shot ICY probe).

use chilpa_cast::registry::{parse as parse_endpoints, Locator, Stored};
use chilpa_cast::{Device, Error as CastError, Kind, Metadata, RemoteTransport, State as CastPlayState};
use chilpa_chiltuipa_outputs::{parse_speaker_id, speaker_id, CastStatus};
use chilpa_chiltuipa_radio::{ResolveCancel, Resolved, TitleProber};
use chilpa_chiltuipa_remote::state::CastState;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use url::Url;

/// DLNA protocolInfo additional-info flags for live unbounded radio streams:
/// `DLNA.ORG_OP=00` disables both time-range and byte-range seeking (unlike files' `01`).
pub const DLNA_LIVE_FEATURES: &str =
    "DLNA.ORG_OP=00;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";

const STATUS_POLL_EVERY: Duration = Duration::from_millis(400);
const ENDPOINT_READ_ATTEMPTS: usize = 8;
const ENDPOINT_READ_STEP: Duration = Duration::from_millis(25);
const ENDPOINT_FILE_MAX_BYTES: u64 = 4 * 1024 * 1024;
const NETWORK_GRACE_POLLS: u8 = 4;
/// How many looks in a row must find a speaker silent: some say "stopped" for a moment between two streams.
const SILENT_POLLS: u8 = 2;
/// How long a speaker that took a station may stand still before it counts as one that cannot play it.
const START_PATIENCE: Duration = Duration::from_secs(8);
/// The same for one that says it is still filling its buffer.
const BUFFER_PATIENCE: Duration = Duration::from_secs(20);
/// A station that ends this soon after its first sound is one the speaker cannot play.
const SOUNDED: Duration = Duration::from_secs(5);

/// A resolved network speaker chosen to play an internet radio station.
#[derive(Clone, Debug)]
pub struct CastTarget {
    pub output_id: String,
    pub device: Device,
}

/// How a speaker receives a resolved radio stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeakerLoadKind {
    Load {
        url: String,
        mime: String,
    },
    LoadFrom {
        url: String,
        protocol_info: String,
        mime: String,
    },
}

impl SpeakerLoadKind {
    pub fn mime(&self) -> &str {
        match self {
            Self::Load { mime, .. } | Self::LoadFrom { mime, .. } => mime,
        }
    }
}

/// True when `device` is a Sonos DLNA player (UDN `RINCON_` or Sonos model).
pub fn is_sonos(device: &Device) -> bool {
    device.kind == Kind::Dlna
        && (device.id.to_ascii_uppercase().starts_with("UUID:RINCON_")
            || device.model.to_ascii_lowercase().contains("sonos"))
}

/// Converts a resolved `http://` or `https://` radio stream URL into Sonos's
/// `x-rincon-mp3radio://` scheme for UPnP `AVTransport`.
pub fn sonos_radio_uri(stream_url: &str) -> String {
    if let Some(rest) = stream_url.strip_prefix("http://") {
        format!("x-rincon-mp3radio://{rest}")
    } else if let Some(rest) = stream_url.strip_prefix("https://") {
        format!("x-rincon-mp3radio://https://{rest}")
    } else {
        stream_url.to_string()
    }
}

/// Builds a DLNA `protocolInfo` string for a live radio stream (`DLNA.ORG_OP=00`).
pub fn dlna_live_protocol_info(mime: &str) -> String {
    format!("http-get:*:{mime}:{DLNA_LIVE_FEATURES}")
}

/// Normalizes a stream Content-Type (plus URL suffix fallback) to the MIME type
/// expected by network speakers.
pub fn normalize_radio_mime(content_type: &str, stream_url: &str, for_chromecast: bool) -> &'static str {
    let base = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "audio/mpeg" | "audio/mp3" | "audio/x-mp3" | "audio/mpeg3" => "audio/mpeg",
        "audio/aac" | "audio/aacp" | "audio/x-aac" => "audio/aac",
        "audio/ogg" | "application/ogg" | "audio/x-ogg" => "audio/ogg",
        "audio/flac" | "audio/x-flac" | "application/flac" | "application/x-flac" => "audio/flac",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "audio/mp4",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "audio/wav",
        "audio/opus" => "audio/opus",
        "application/vnd.apple.mpegurl"
        | "application/x-mpegurl"
        | "audio/x-mpegurl"
        | "audio/mpegurl" => {
            if for_chromecast {
                "application/x-mpegurl"
            } else {
                "application/vnd.apple.mpegurl"
            }
        }
        _ => mime_from_url(stream_url, for_chromecast),
    }
}

fn mime_from_url(stream_url: &str, for_chromecast: bool) -> &'static str {
    let path = Url::parse(stream_url)
        .ok()
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_default();
    if path.ends_with(".m3u8") {
        if for_chromecast {
            "application/x-mpegurl"
        } else {
            "application/vnd.apple.mpegurl"
        }
    } else if path.ends_with(".aac") || path.ends_with(".aacp") {
        "audio/aac"
    } else if path.ends_with(".ogg") || path.ends_with(".oga") {
        "audio/ogg"
    } else if path.ends_with(".flac") {
        "audio/flac"
    } else if path.ends_with(".m4a") {
        "audio/mp4"
    } else if path.ends_with(".wav") {
        "audio/wav"
    } else if path.ends_with(".opus") {
        "audio/opus"
    } else {
        // Unlabeled Icecast/Shoutcast streams default to MPEG.
        "audio/mpeg"
    }
}

/// Computes the exact load URL, protocolInfo, and MIME for `device` and `resolved`.
pub fn build_speaker_load(device: &Device, resolved: &Resolved) -> SpeakerLoadKind {
    let mime = normalize_radio_mime(
        &resolved.content_type,
        &resolved.url,
        device.kind == Kind::Chromecast,
    )
    .to_string();
    match device.kind {
        Kind::Dlna => {
            let uri = if is_sonos(device) {
                sonos_radio_uri(&resolved.url)
            } else {
                resolved.url.clone()
            };
            SpeakerLoadKind::LoadFrom {
                url: uri,
                protocol_info: dlna_live_protocol_info(&mime),
                mime,
            }
        }
        Kind::Chromecast | Kind::Bluos => SpeakerLoadKind::Load {
            url: resolved.url.clone(),
            mime,
        },
    }
}

/// Looks up the remembered `Device` for a `cast:<proto>:<id>` output id from
/// Chilpa's `network-endpoints.json` store without changing Chilpa.
pub fn lookup_device(output_id: &str) -> Result<Device, String> {
    lookup_device_in(&endpoints_path(), output_id, "", "")
}

/// Looks up a remembered speaker by `output_id`, or by `(name, protocol_label)` when Chilpa
/// just selected it before `cast_json` populated `checked`.
pub fn lookup_target(output_id: &str, name: &str, protocol: &str) -> Result<CastTarget, String> {
    let device = lookup_device_in(&endpoints_path(), output_id, name, protocol)?;
    let resolved_id = if output_id.is_empty() {
        speaker_output_id(&device)
    } else {
        output_id.to_string()
    };
    Ok(CastTarget {
        output_id: resolved_id,
        device,
    })
}

pub fn endpoints_path() -> PathBuf {
    chilpa_dirs::data().join("network-endpoints.json")
}

fn kind_from_word(word: &str) -> Option<Kind> {
    match word {
        "dlna" | "upnp" | "DLNA / UPnP" => Some(Kind::Dlna),
        "cast" | "chromecast" | "Chromecast" => Some(Kind::Chromecast),
        "bluos" | "BluOS" | "BluOS (experimental)" => Some(Kind::Bluos),
        _ => None,
    }
}

pub(crate) fn lookup_device_in(
    path: &std::path::Path,
    output_id: &str,
    name: &str,
    protocol: &str,
) -> Result<Device, String> {
    let parsed_id = parse_speaker_id(output_id).and_then(|(proto, raw)| {
        kind_from_word(proto).map(|kind| (kind, raw.to_string()))
    });
    if parsed_id.is_none() && name.is_empty() {
        return Err(chilpa_i18n::t("That speaker could not be found."));
    }
    let proto_hint = kind_from_word(protocol);
    // Chilpa writes `network-endpoints.json` asynchronously via its registry writer thread,
    // so retry briefly if the speaker was discovered moments ago.
    for attempt in 0..ENDPOINT_READ_ATTEMPTS {
        if let Ok(bytes) = read_bounded(path, ENDPOINT_FILE_MAX_BYTES) {
            if let Ok(stored) = parse_endpoints(&bytes) {
                let matched = if let Some((kind, ref raw_id)) = parsed_id {
                    stored
                        .iter()
                        .find(|entry| entry.key.protocol == kind && entry.key.stable_id == *raw_id)
                } else {
                    stored.iter().find(|entry| {
                        entry.name == name
                            && proto_hint.is_none_or(|k| entry.key.protocol == k)
                    })
                };
                if let Some(found) = matched {
                    if let Some(device) = device_from_stored(found) {
                        return Ok(device);
                    }
                }
            }
        }
        if attempt + 1 < ENDPOINT_READ_ATTEMPTS {
            thread::sleep(ENDPOINT_READ_STEP);
        }
    }
    Err(CastError::Network.to_string())
}

fn read_bounded(path: &std::path::Path, max_bytes: u64) -> Result<Vec<u8>, std::io::Error> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "endpoint store too large",
        ));
    }
    Ok(bytes)
}

fn device_from_stored(stored: &Stored) -> Option<Device> {
    let mut description = String::new();
    let mut address: Option<SocketAddr> = None;
    for locator in &stored.locators {
        match locator {
            Locator::Description(url) => {
                if description.is_empty() {
                    description = url.clone();
                }
                if address.is_none() {
                    address = socket_from_url(url);
                }
            }
            Locator::Address(addr) => {
                if address.is_none() {
                    address = addr.parse::<SocketAddr>().ok();
                }
            }
            Locator::Mdns(_) => {}
        }
    }
    let kind = stored.key.protocol;
    match kind {
        Kind::Dlna if description.is_empty() => None,
        Kind::Chromecast | Kind::Bluos if address.is_none() => None,
        _ => Some(Device {
            id: stored.key.stable_id.clone(),
            name: stored.name.clone(),
            model: stored.model.clone(),
            kind,
            address: address.unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 0))),
            description,
        }),
    }
}

fn socket_from_url(raw: &str) -> Option<SocketAddr> {
    let url = Url::parse(raw).ok()?;
    let host = url.host_str()?;
    let port = url.port_or_known_default().unwrap_or(80);
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        return Some(SocketAddr::new(ip, port));
    }
    (host, port)
        .to_socket_addrs()
        .ok()?
        .min_by_key(|a| !a.is_ipv4())
}

/// Speaker playback phase seen by `RadioState` / `App` / `FacadeEngine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastPhase {
    Connecting,
    Playing,
    Paused,
    Stopped,
    Failed,
}

/// One-shot events raised by the background speaker worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CastEvent {
    /// Speaker refused this format/stream; play locally with one-sentence notice.
    Refused(String),
    /// Network or session failure while trying to switch onto a speaker.
    ConnectFailed(String),
    /// Active playback lost the speaker or was taken over by another app.
    Gone(String),
    /// A volume or mute command failed; notice only.
    VolumeError(String),
}

/// Thread-safe snapshot exposed by an active `SpeakerRadio`.
#[derive(Clone, Debug)]
pub struct CastSnapshot {
    pub target: CastTarget,
    pub phase: CastPhase,
    pub mime: String,
    pub stream_title: String,
    pub said: String,
    pub error: String,
    pub volume: u8,
    pub muted: bool,
    pub volume_known: bool,
    pub speaker_volume_rev: u64,
}

impl CastSnapshot {
    /// Produces a [`CastStatus`] matching Chilpa's structure for `:outputs` and the player bar.
    pub fn to_cast_status(&self) -> CastStatus {
        CastStatus {
            active: !matches!(self.phase, CastPhase::Failed),
            searching: false,
            offline: chilpa_stream::network::current().offline,
            chosen_id: self.target.output_id.clone(),
            name: self.target.device.name.clone(),
            protocol: self.target.device.kind.title(),
            state: match self.phase {
                CastPhase::Connecting => chilpa_i18n::t("Connecting…"),
                CastPhase::Playing => chilpa_i18n::t("Playing"),
                CastPhase::Paused => chilpa_i18n::t("Paused"),
                CastPhase::Stopped => chilpa_i18n::t("Stopped"),
                CastPhase::Failed => String::new(),
            },
            connecting: matches!(self.phase, CastPhase::Connecting),
            error: self.error.clone(),
            ..Default::default()
        }
    }

    /// Produces a [`CastState`] for remote player sync without dropping the chosen speaker.
    pub fn merge_cast_state(&self, base: &mut CastState) {
        let status = self.to_cast_status();
        overlay_cast_state(base, &status);
    }
}

/// Copies active radio cast fields onto a [`CastStatus`] without overwriting unrelated fields.
pub fn overlay_cast_status(base: &mut CastStatus, overlay: CastStatus) {
    base.active = overlay.active;
    base.chosen_id = overlay.chosen_id;
    base.name = overlay.name;
    base.protocol = overlay.protocol;
    base.state = overlay.state;
    base.connecting = overlay.connecting;
    if !overlay.error.is_empty() {
        base.error = overlay.error;
    }
}

/// Copies active radio cast fields from a [`CastStatus`] onto a remote [`CastState`].
pub fn overlay_cast_state(base: &mut CastState, overlay: &CastStatus) {
    base.active = overlay.active;
    base.chosen_id = overlay.chosen_id.clone();
    base.name = overlay.name.clone();
    base.protocol = overlay.protocol.clone();
    base.state = overlay.state.clone();
    if !overlay.error.is_empty() {
        base.error = overlay.error.clone();
    }
}

pub fn route_detail(device: &Device, mime: &str) -> String {
    if !mime.is_empty() {
        format!("{} · {mime}", chilpa_i18n::t("Live radio"))
    } else if !device.model.is_empty() {
        device.model.clone()
    } else {
        device.kind.title()
    }
}

#[derive(Clone)]
pub struct StartSpec {
    pub raw_url: String,
    pub resolved: Resolved,
    pub artwork: String,
    pub initial_volume: Option<f64>,
    pub connect_delay: Duration,
    pub is_switch: bool,
}

enum WorkerCmd {
    /// Which load it is (see [`SharedState::asked`]), and what to play.
    Load(u64, StartSpec),
    Pause,
    SetVolume(f64),
    SetMuted(bool),
    /// Other music is about to take the speaker: say nothing more to it and wait for one of the next two.
    Hold,
    /// Go without a word to the speaker: other music plays on it now, and a stop would end that.
    Release,
    Disconnect,
}

/// What a speaker's own state says about the station it was handed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word {
    /// Nothing certain yet.
    Waiting,
    Playing,
    /// Paused at the speaker, or with its own app.
    Held,
    /// It never played, or fell silent right after it began.
    CannotPlay,
    /// It played and has stopped.
    Ended,
}

/// Follows what a speaker says about one station, from the moment it took it.
struct Watch {
    since: Instant,
    heard: Option<Instant>,
    silent: u8,
}

impl Watch {
    fn new(now: Instant) -> Self {
        Watch { since: now, heard: None, silent: 0 }
    }

    fn look(&mut self, state: &CastPlayState, now: Instant) -> Word {
        if !matches!(state, CastPlayState::Stopped | CastPlayState::Finished) {
            self.silent = 0;
        }
        match state {
            CastPlayState::Playing => {
                self.heard.get_or_insert(now);
                Word::Playing
            }
            CastPlayState::Paused if self.heard.is_some() => Word::Held,
            CastPlayState::Paused | CastPlayState::Buffering => {
                if self.heard.is_none() && now.duration_since(self.since) >= BUFFER_PATIENCE { Word::CannotPlay } else { Word::Waiting }
            }
            CastPlayState::Stopped | CastPlayState::Finished => {
                self.silent = self.silent.saturating_add(1);
                match self.heard {
                    _ if self.silent < SILENT_POLLS => Word::Waiting,
                    // "Finished" is about this stream; a plain "stopped" can still be from before it began.
                    None if *state == CastPlayState::Stopped && now.duration_since(self.since) < START_PATIENCE => Word::Waiting,
                    None => Word::CannotPlay,
                    Some(at) if now.duration_since(at) < SOUNDED => Word::CannotPlay,
                    Some(_) => Word::Ended,
                }
            }
        }
    }
}

/// Active background session driving one radio station on one network speaker.
pub struct SpeakerRadio {
    shared: Arc<Mutex<SharedState>>,
    tx: Sender<WorkerCmd>,
    active_cancel: Arc<Mutex<ResolveCancel>>,
    stopping: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

struct SharedState {
    snapshot: CastSnapshot,
    event: Option<CastEvent>,
    /// The number of the last load that was asked for. A title that was read for an earlier one is not shown.
    asked: u64,
    /// The number of the last load the worker is done with, whatever became of it.
    done: u64,
}

impl SpeakerRadio {
    /// Connects to `target.device` in the background, loads `spec`, and starts
    /// polling speaker status + lightweight stream titles. `before` is the session that still says goodbye to the same
    /// speaker: the new one waits for its end, on its own thread, so that only one of them ever talks to the speaker.
    pub fn start(target: CastTarget, spec: StartSpec, before: Option<JoinHandle<()>>) -> Self {
        let mime = build_speaker_load(&target.device, &spec.resolved)
            .mime()
            .to_string();
        let initial_vol = spec
            .initial_volume
            .map(|v| (v.clamp(0.0, 1.0) * 100.0).round() as u8)
            .unwrap_or(100);
        let shared = Arc::new(Mutex::new(SharedState {
            snapshot: CastSnapshot {
                target: target.clone(),
                phase: CastPhase::Connecting,
                mime,
                stream_title: String::new(),
                said: chilpa_i18n::t("Connecting…"),
                error: String::new(),
                volume: initial_vol,
                muted: false,
                volume_known: false,
                speaker_volume_rev: 0,
            },
            event: None,
            asked: 1,
            done: 0,
        }));
        let active_cancel = Arc::new(Mutex::new(ResolveCancel::new()));
        let stopping = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let shared_bg = Arc::clone(&shared);
        let cancel_bg = Arc::clone(&active_cancel);
        let stopping_bg = Arc::clone(&stopping);
        let _ = tx.send(WorkerCmd::Load(1, spec));
        let join = thread::Builder::new()
            .name("station-cast".into())
            .spawn(move || {
                if let Some(before) = before {
                    let _ = before.join();
                }
                worker_loop(target, rx, shared_bg, cancel_bg, stopping_bg);
            })
            .ok();
        Self {
            shared,
            tx,
            active_cancel,
            stopping,
            join,
        }
    }

    fn cancel_in_flight(&self) {
        if let Ok(guard) = self.active_cancel.lock() {
            guard.cancel();
        }
    }

    pub fn load_station(&mut self, spec: StartSpec) {
        self.cancel_in_flight();
        let mut number = 0;
        if let Ok(mut guard) = self.shared.lock() {
            guard.asked += 1;
            number = guard.asked;
            let mime = build_speaker_load(&guard.snapshot.target.device, &spec.resolved)
                .mime()
                .to_string();
            guard.snapshot.phase = CastPhase::Connecting;
            guard.snapshot.mime = mime;
            guard.snapshot.stream_title.clear();
            guard.snapshot.said = chilpa_i18n::t("Connecting…");
            guard.snapshot.error.clear();
            guard.event = None;
        }
        let _ = self.tx.send(WorkerCmd::Load(number, spec));
    }

    pub fn pause(&mut self) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.snapshot.phase = CastPhase::Paused;
            guard.snapshot.said = String::new();
        }
        let _ = self.tx.send(WorkerCmd::Pause);
    }

    pub fn set_volume(&self, level: f64) {
        let pct = (level.clamp(0.0, 1.0) * 100.0).round() as u8;
        if let Ok(mut guard) = self.shared.lock() {
            guard.snapshot.volume = pct;
            guard.snapshot.volume_known = true;
        }
        let _ = self.tx.send(WorkerCmd::SetVolume(level.clamp(0.0, 1.0)));
    }

    pub fn set_muted(&self, muted: bool) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.snapshot.muted = muted;
            guard.snapshot.volume_known = true;
        }
        let _ = self.tx.send(WorkerCmd::SetMuted(muted));
    }

    pub fn snapshot(&self) -> CastSnapshot {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot
            .clone()
    }

    pub fn take_event(&self) -> Option<CastEvent> {
        self.shared.lock().ok().and_then(|mut g| g.event.take())
    }

    pub fn target(&self) -> CastTarget {
        self.snapshot().target
    }

    /// Whether the worker has nothing under way that would still change what the speaker plays.
    pub fn is_calm(&self) -> bool {
        self.shared.lock().is_ok_and(|g| g.asked == g.done)
    }

    /// Other music is about to take the speaker. The session says nothing more to it, but is still there to stop it
    /// when that music does not come: [`SpeakerRadio::release`] or [`SpeakerRadio::let_go`] ends it.
    pub fn hold(&self) {
        self.cancel_in_flight();
        let _ = self.tx.send(WorkerCmd::Hold);
    }

    /// Ends the session and leaves the speaker as it is: other music plays on it.
    pub fn release(self) {
        let _ = self.tx.send(WorkerCmd::Release);
    }

    /// Stops the speaker and disconnects, on the worker's thread. A speaker that is slow or gone takes seconds for that:
    /// nobody who draws a window waits for the handle.
    pub fn let_go(mut self) -> Option<JoinHandle<()>> {
        self.join.take()
    }
}

impl Drop for SpeakerRadio {
    fn drop(&mut self) {
        self.cancel_in_flight();
        // After a release this is not read any more.
        let _ = self.tx.send(WorkerCmd::Disconnect);
        self.stopping.store(true, Ordering::Release);
    }
}

fn refusal_sentence() -> String {
    chilpa_i18n::t("The speaker refused this station, so it plays on this computer.")
}

fn is_refusal_error(err: &CastError) -> bool {
    matches!(
        err,
        CastError::Unsupported | CastError::Silent | CastError::Protocol | CastError::Fault(_)
    )
}

/// The last thing a session says: the event for the window, and its sentence on the screen. Nothing is said, and the
/// answer is false, when another station than `judged` was asked for meanwhile: its load is the next command.
fn finish(shared: &Mutex<SharedState>, judged: u64, phase: CastPhase, event: CastEvent) -> bool {
    let (CastEvent::Refused(msg) | CastEvent::ConnectFailed(msg) | CastEvent::Gone(msg) | CastEvent::VolumeError(msg)) = &event;
    let Ok(mut guard) = shared.lock() else { return true };
    if guard.asked != judged {
        return false;
    }
    guard.snapshot.phase = phase;
    guard.snapshot.said = msg.clone();
    guard.snapshot.error = msg.clone();
    guard.event = Some(event);
    true
}

fn volume_failed(shared: &Mutex<SharedState>, err: &CastError) {
    if let Ok(mut guard) = shared.lock() {
        let msg = err.to_string();
        guard.snapshot.error = msg.clone();
        guard.event = Some(CastEvent::VolumeError(msg));
    }
}

fn metadata_for(spec: &StartSpec, stream_title: &str) -> Metadata {
    let station = spec.resolved.name.trim();
    if stream_title.is_empty() {
        Metadata {
            title: station.to_string(),
            artist: String::new(),
            album: chilpa_i18n::t("Live radio"),
            duration: 0.0,
            artwork: spec.artwork.clone(),
        }
    } else {
        Metadata {
            title: stream_title.to_string(),
            artist: station.to_string(),
            album: chilpa_i18n::t("Live radio"),
            duration: 0.0,
            artwork: spec.artwork.clone(),
        }
    }
}

fn send_load(transport: &mut dyn RemoteTransport, device: &Device, spec: &StartSpec) -> Result<(), CastError> {
    // The address that leaves this computer is held to the rule for stations once more: no user name
    // or password, no odd characters, http(s) only.
    if chilpa_chiltuipa_radio::check_station_url(&spec.resolved.url).is_err() {
        return Err(CastError::Unsupported);
    }
    let load = build_speaker_load(device, &spec.resolved);
    let meta = metadata_for(spec, "");
    match load {
        SpeakerLoadKind::Load { url, mime } => transport.load(&url, &mime, &meta),
        SpeakerLoadKind::LoadFrom {
            url,
            protocol_info,
            ..
        } => transport.load_from(&url, &protocol_info, &meta),
    }
}

fn worker_loop(
    target: CastTarget,
    rx: Receiver<WorkerCmd>,
    shared: Arc<Mutex<SharedState>>,
    active_cancel: Arc<Mutex<ResolveCancel>>,
    stopping: Arc<AtomicBool>,
) {
    let mut transport: Option<Box<dyn RemoteTransport>> = None;
    let mut dlna_rc: Option<DlnaRenderingControl> = None;
    let mut probe_cancel = ResolveCancel::new();
    let mut probe_stop = Arc::new(AtomicBool::new(false));
    // The station the speaker plays, as far as the listener asked for it; none while paused or before the first load.
    let mut watch: Option<Watch> = None;
    // The number of that load.
    let mut judged = 0;
    let mut held_there = false;
    let mut holding = false;
    let mut released = false;
    let mut net_errors: u8 = 0;
    let mut last_reported_vol: Option<u8> = None;
    let mut last_reported_mute: Option<bool> = None;

    'outer: loop {
        // The offline switch is for the speaker too: the station comes from the internet, whoever fetches it.
        if !holding && chilpa_stream::network::current().offline {
            let latest = shared.lock().map_or(judged, |guard| guard.asked);
            finish(&shared, latest, CastPhase::Stopped, CastEvent::Gone(crate::radio::RadioError::Offline.to_string()));
            break 'outer;
        }
        match rx.recv_timeout(STATUS_POLL_EVERY) {
            Ok(WorkerCmd::Disconnect) | Err(mpsc::RecvTimeoutError::Disconnected) => break 'outer,
            Ok(WorkerCmd::Release) => {
                released = true;
                break 'outer;
            }
            Ok(WorkerCmd::Hold) => {
                holding = true;
                probe_stop.store(true, Ordering::Release);
                probe_cancel.cancel();
            }
            Ok(WorkerCmd::Pause) => {
                watch = None;
                probe_stop.store(true, Ordering::Release);
                probe_cancel.cancel();
                if let Some(t) = transport.as_mut() {
                    let _ = t.stop();
                }
                if let Ok(mut guard) = shared.lock() {
                    // A load that was asked for after this pause has set its own phase already.
                    if guard.asked == guard.done {
                        guard.snapshot.phase = CastPhase::Paused;
                        guard.snapshot.said.clear();
                    }
                }
            }
            Ok(WorkerCmd::SetVolume(level)) => {
                if let Some(Err(err)) = transport.as_mut().map(|t| t.volume(level)) {
                    volume_failed(&shared, &err);
                }
            }
            Ok(WorkerCmd::SetMuted(muted)) => {
                if let Some(Err(err)) = transport.as_mut().map(|t| t.mute(muted)) {
                    volume_failed(&shared, &err);
                }
            }
            Ok(WorkerCmd::Load(mut number, mut spec)) => {
                watch = None;
                held_there = false;
                net_errors = 0;
                let mut pending_volume: Option<f64> = None;
                let mut pending_muted: Option<bool> = None;
                if !spec.connect_delay.is_zero() {
                    // Brief pause so Chilpa's worker finishes disconnecting before we open the speaker.
                    let deadline = Instant::now() + spec.connect_delay;
                    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                        match rx.recv_timeout(left) {
                            Ok(WorkerCmd::Disconnect) | Err(mpsc::RecvTimeoutError::Disconnected) => break 'outer,
                            Ok(WorkerCmd::Release) => {
                                released = true;
                                break 'outer;
                            }
                            Ok(WorkerCmd::Load(newer, newer_spec)) => (number, spec) = (newer, newer_spec),
                            Ok(WorkerCmd::Pause | WorkerCmd::Hold) => {
                                if let Ok(mut guard) = shared.lock() {
                                    guard.done = number;
                                    if guard.asked == number {
                                        guard.snapshot.phase = CastPhase::Paused;
                                        guard.snapshot.said.clear();
                                    }
                                }
                                continue 'outer;
                            }
                            Ok(WorkerCmd::SetVolume(level)) => pending_volume = Some(level),
                            Ok(WorkerCmd::SetMuted(muted)) => pending_muted = Some(muted),
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                        }
                    }
                }
                if stopping.load(Ordering::Acquire) {
                    break 'outer;
                }
                judged = number;
                if transport.is_none() {
                    match chilpa_cast::connect(&target.device) {
                        Ok(t) => {
                            transport = Some(t);
                            if stopping.load(Ordering::Acquire) {
                                break 'outer;
                            }
                            if target.device.kind == Kind::Dlna {
                                dlna_rc = DlnaRenderingControl::discover(&target.device.description);
                            }
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            if finish(&shared, judged, CastPhase::Failed, if spec.is_switch { CastEvent::ConnectFailed(msg) } else { CastEvent::Gone(msg) }) {
                                break 'outer;
                            }
                            continue 'outer;
                        }
                    }
                }
                let Some(t) = transport.as_deref_mut() else { continue };
                if let Err(err) = send_load(t, &target.device, &spec) {
                    let event = if is_refusal_error(&err) {
                        CastEvent::Refused(refusal_sentence())
                    } else if spec.is_switch {
                        CastEvent::ConnectFailed(err.to_string())
                    } else {
                        CastEvent::Gone(err.to_string())
                    };
                    if finish(&shared, judged, CastPhase::Failed, event) {
                        break 'outer;
                    }
                    if err.ends_session() {
                        transport = None;
                    }
                    continue 'outer;
                }
                watch = Some(Watch::new(Instant::now()));
                if let Some(Err(err)) = pending_volume.map(|level| t.volume(level)) {
                    volume_failed(&shared, &err);
                }
                if let Some(Err(err)) = pending_muted.map(|muted| t.mute(muted)) {
                    volume_failed(&shared, &err);
                }
                probe_stop.store(true, Ordering::Release);
                probe_cancel.cancel();
                probe_cancel = ResolveCancel::new();
                probe_stop = Arc::new(AtomicBool::new(false));
                if let Ok(mut guard) = active_cancel.lock() {
                    *guard = probe_cancel.clone();
                }
                spawn_title_poller(
                    TitleProber::new(&spec.resolved),
                    probe_cancel.clone(),
                    Arc::clone(&probe_stop),
                    Arc::clone(&shared),
                    number,
                );
                if let Ok(mut st) = t.status() {
                    if let Some(rc) = &dlna_rc {
                        rc.overlay_status(&mut st);
                    }
                    sync_status_fields(&st, &shared, &mut last_reported_vol, &mut last_reported_mute);
                }
                if let Ok(mut guard) = shared.lock() {
                    guard.done = number;
                    // A pause or another station may have been asked for meanwhile: its command is next.
                    if guard.asked == number && guard.snapshot.phase == CastPhase::Connecting {
                        guard.snapshot.phase = CastPhase::Playing;
                        guard.snapshot.said.clear();
                        guard.snapshot.error.clear();
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }

        // Poll speaker status (volume, mute, external stop/takeover).
        if holding {
            // A Chromecast closes a connection that says nothing for some seconds, and then nobody could stop the station.
            if let Some(t) = transport.as_mut().filter(|_| target.device.kind == Kind::Chromecast) {
                let _ = t.status();
            }
            continue;
        }
        let Some(t) = transport.as_mut() else { continue };
        match t.status() {
            Ok(mut st) => {
                net_errors = 0;
                if let Some(rc) = &dlna_rc {
                    rc.overlay_status(&mut st);
                }
                sync_status_fields(&st, &shared, &mut last_reported_vol, &mut last_reported_mute);
                match watch.as_mut().map(|w| w.look(&st.state, Instant::now())) {
                    None | Some(Word::Waiting) => {}
                    Some(Word::Playing) => {
                        if std::mem::take(&mut held_there) {
                            move_phase(&shared, CastPhase::Paused, CastPhase::Playing);
                        }
                    }
                    Some(Word::Held) => held_there |= move_phase(&shared, CastPhase::Playing, CastPhase::Paused),
                    Some(Word::CannotPlay) => {
                        if finish(&shared, judged, CastPhase::Failed, CastEvent::Refused(refusal_sentence())) {
                            break 'outer;
                        }
                        watch = None;
                    }
                    Some(Word::Ended) => {
                        let msg = chilpa_i18n::t("The station stopped on the speaker. Start it again to hear it on this computer.");
                        if !finish(&shared, judged, CastPhase::Stopped, CastEvent::Gone(msg)) {
                            watch = None;
                            continue;
                        }
                        // Nothing of ours plays there now, and what plays next is somebody else's: no stop is sent.
                        // A Chromecast closes our app only.
                        if let Some(mut t) = transport.take().filter(|_| target.device.kind == Kind::Chromecast) {
                            let _ = t.disconnect();
                        }
                        break 'outer;
                    }
                }
            }
            // A Chromecast says only now that it cannot play what it took.
            Err(CastError::Unsupported | CastError::Silent) if watch.is_some() => {
                if finish(&shared, judged, CastPhase::Failed, CastEvent::Refused(refusal_sentence())) {
                    break 'outer;
                }
                watch = None;
            }
            Err(err) => {
                net_errors = net_errors.saturating_add(1);
                if err.ends_session() || net_errors >= NETWORK_GRACE_POLLS {
                    let over = finish(&shared, judged, CastPhase::Failed, CastEvent::Gone(err.to_string()));
                    if err.ends_session() {
                        transport = None;
                    }
                    if over {
                        break 'outer;
                    }
                    (watch, net_errors) = (None, 0);
                }
            }
        }
    }

    probe_stop.store(true, Ordering::Release);
    probe_cancel.cancel();
    if let Some(mut t) = transport.filter(|_| !released) {
        let _ = t.stop();
        // After a hold Chilpa is connected to the same speaker, and closing the app of a Chromecast would end its session too.
        if !holding {
            let _ = t.disconnect();
        }
    }
}

/// Changes the phase the window sees when it is still `from`; what the listener did meanwhile counts more.
fn move_phase(shared: &Mutex<SharedState>, from: CastPhase, to: CastPhase) -> bool {
    let Ok(mut guard) = shared.lock() else { return false };
    let moves = guard.asked == guard.done && guard.snapshot.phase == from;
    if moves {
        guard.snapshot.phase = to;
    }
    moves
}

fn spawn_title_poller(
    mut prober: TitleProber,
    cancel: ResolveCancel,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<SharedState>>,
    number: u64,
) {
    let _ = thread::Builder::new()
        .name("station-title-probe".into())
        .spawn(move || {
            while !stop.load(Ordering::Acquire) {
                if let Ok(Some(title)) = prober.poll(&cancel) {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(mut guard) = shared.lock() {
                        if guard.asked == number {
                            guard.snapshot.stream_title = title;
                        }
                    }
                }
                let Some(wait) = prober.poll_interval() else {
                    break;
                };
                let deadline = Instant::now() + wait;
                while !stop.load(Ordering::Acquire) {
                    let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                        break;
                    };
                    thread::sleep(left.min(Duration::from_millis(50)));
                }
            }
        });
}

fn sync_status_fields(
    st: &chilpa_cast::Status,
    shared: &Arc<Mutex<SharedState>>,
    last_vol: &mut Option<u8>,
    last_mute: &mut Option<bool>,
) {
    let mut guard = match shared.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if let Some(v) = st.volume {
        let pct = (v.clamp(0.0, 1.0) * 100.0).round() as u8;
        if *last_vol != Some(pct) {
            *last_vol = Some(pct);
            guard.snapshot.volume = pct;
            guard.snapshot.volume_known = true;
            guard.snapshot.speaker_volume_rev = guard.snapshot.speaker_volume_rev.wrapping_add(1);
        }
    }
    if let Some(m) = st.muted {
        if *last_mute != Some(m) {
            *last_mute = Some(m);
            guard.snapshot.muted = m;
            guard.snapshot.volume_known = true;
            guard.snapshot.speaker_volume_rev = guard.snapshot.speaker_volume_rev.wrapping_add(1);
        }
    }
}

/// Live `RenderingControl` poller for DLNA/Sonos speakers.
/// `chilpa-cast` 0.1.6 caches volume at connect time and does not re-read it
/// in `Dlna::status()`, so we query `GetVolume` / `GetMute` directly.
struct DlnaRenderingControl {
    host_header: String,
    addr: SocketAddr,
    control_path: String,
}

const DLNA_RC_TIMEOUT: Duration = Duration::from_millis(800);
const DLNA_RC_MAX_BYTES: usize = 64 * 1024;

fn is_allowed_speaker_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => (v4.is_private() || v4.is_loopback()) && !v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                is_allowed_speaker_ip(IpAddr::V4(mapped))
            } else {
                v6.is_loopback() || v6.is_unique_local()
            }
        }
    }
}

fn has_http_ctl(s: &str) -> bool {
    s.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
}

impl DlnaRenderingControl {
    fn discover(description_url: &str) -> Option<Self> {
        if chilpa_stream::network::current().offline {
            return None;
        }
        let base = Url::parse(description_url).ok()?;
        if base.scheme() != "http" || !base.username().is_empty() || base.password().is_some() {
            return None;
        }
        let addr = socket_from_url(description_url)?;
        if !is_allowed_speaker_ip(addr.ip()) {
            return None;
        }
        let base_path = if base.path().is_empty() { "/" } else { base.path() };
        let host_header = host_header_for(&base);
        let xml = http_exchange(addr, "GET", base_path, &host_header, &[], None)?;
        let control = find_rendering_control_url(&xml)?;
        let joined = base.join(&control).ok()?;
        if joined.scheme() != "http"
            || !joined.username().is_empty()
            || joined.password().is_some()
            || joined.host_str() != base.host_str()
            || joined.port_or_known_default() != base.port_or_known_default()
        {
            return None;
        }
        let mut control_path = joined.path().to_string();
        if let Some(q) = joined.query() {
            control_path.push('?');
            control_path.push_str(q);
        }
        Some(Self {
            host_header,
            addr,
            control_path,
        })
    }

    fn overlay_status(&self, st: &mut chilpa_cast::Status) {
        if let Some(vol) = self.get_volume() {
            st.volume = Some(f64::from(vol.min(100)) / 100.0);
        }
        if let Some(muted) = self.get_mute() {
            st.muted = Some(muted);
        }
    }

    fn get_volume(&self) -> Option<u8> {
        let body = "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:GetVolume xmlns:u=\"urn:schemas-upnp-org:service:RenderingControl:1\"><InstanceID>0</InstanceID><Channel>Master</Channel></u:GetVolume></s:Body></s:Envelope>";
        let xml = http_exchange(
            self.addr,
            "POST",
            &self.control_path,
            &self.host_header,
            &[("SOAPAction", "\"urn:schemas-upnp-org:service:RenderingControl:1#GetVolume\""), ("Content-Type", "text/xml; charset=utf-8")],
            Some(body.as_bytes()),
        )?;
        xml_tag_text(&xml, "CurrentVolume")?.trim().parse::<u8>().ok()
    }

    fn get_mute(&self) -> Option<bool> {
        let body = "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:GetMute xmlns:u=\"urn:schemas-upnp-org:service:RenderingControl:1\"><InstanceID>0</InstanceID><Channel>Master</Channel></u:GetMute></s:Body></s:Envelope>";
        let xml = http_exchange(
            self.addr,
            "POST",
            &self.control_path,
            &self.host_header,
            &[("SOAPAction", "\"urn:schemas-upnp-org:service:RenderingControl:1#GetMute\""), ("Content-Type", "text/xml; charset=utf-8")],
            Some(body.as_bytes()),
        )?;
        match xml_tag_text(&xml, "CurrentMute")?.trim() {
            "1" | "true" | "TRUE" => Some(true),
            "0" | "false" | "FALSE" => Some(false),
            _ => None,
        }
    }
}

fn host_header_for(url: &Url) -> String {
    let host = url.host_str().unwrap_or("127.0.0.1");
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

fn find_rendering_control_url(xml: &str) -> Option<String> {
    for section in xml.split("<service>").skip(1) {
        let end = section.find("</service>").unwrap_or(section.len());
        let block = &section[..end];
        if block.contains(":service:RenderingControl:") {
            let url = xml_tag_text(block, "controlURL")?.trim();
            if !url.is_empty() {
                return Some(url.to_string());
            }
        }
    }
    None
}

fn xml_tag_text<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let rest = xml.split(&open).nth(1)?;
    rest.split(&close).next()
}

fn http_exchange(
    addr: SocketAddr,
    method: &str,
    path: &str,
    host: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Option<String> {
    if chilpa_stream::network::current().offline || !is_allowed_speaker_ip(addr.ip()) {
        return None;
    }
    if has_http_ctl(method)
        || has_http_ctl(path)
        || has_http_ctl(host)
        || extra_headers
            .iter()
            .any(|(k, v)| has_http_ctl(k) || has_http_ctl(v))
    {
        return None;
    }
    let mut stream = TcpStream::connect_timeout(&addr, DLNA_RC_TIMEOUT).ok()?;
    let _ = stream.set_read_timeout(Some(DLNA_RC_TIMEOUT));
    let _ = stream.set_write_timeout(Some(DLNA_RC_TIMEOUT));
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(bytes) = body {
        req.push_str(&format!("Content-Length: {}\r\n\r\n", bytes.len()));
        stream.write_all(req.as_bytes()).ok()?;
        stream.write_all(bytes).ok()?;
    } else {
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).ok()?;
    }
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let mut header_end: Option<usize> = None;
    let mut content_length: Option<usize> = None;
    while raw.len() < DLNA_RC_MAX_BYTES {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(DLNA_RC_MAX_BYTES - raw.len());
                raw.extend_from_slice(&buf[..take]);
                if header_end.is_none() {
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..pos]);
                        let status = head
                            .lines()
                            .next()?
                            .split_whitespace()
                            .nth(1)?
                            .parse::<u16>()
                            .ok()?;
                        if !(200..300).contains(&status) {
                            return None;
                        }
                        for line in head.lines().skip(1) {
                            if let Some((name, value)) = line.split_once(':') {
                                let name = name.trim();
                                let value = value.trim();
                                if name.eq_ignore_ascii_case("transfer-encoding")
                                    && value.to_ascii_lowercase().contains("chunked")
                                {
                                    // Reject chunked responses cleanly rather than returning framing bytes.
                                    return None;
                                }
                                if name.eq_ignore_ascii_case("content-length") {
                                    let len = value.parse::<usize>().ok()?;
                                    if len > DLNA_RC_MAX_BYTES {
                                        return None;
                                    }
                                    content_length = Some(len);
                                }
                            }
                        }
                        header_end = Some(pos + 4);
                    }
                }
                if let (Some(body_start), Some(expected)) = (header_end, content_length) {
                    if raw.len().saturating_sub(body_start) >= expected {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    let body_start = header_end?;
    let body_bytes = match content_length {
        Some(len) => {
            let end = body_start.saturating_add(len).min(raw.len());
            &raw[body_start..end]
        }
        None => &raw[body_start..],
    };
    Some(String::from_utf8_lossy(body_bytes).into_owned())
}

pub fn speaker_output_id(device: &Device) -> String {
    speaker_id(device.kind.word(), &device.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddrV4};

    fn dev(kind: Kind, id: &str, model: &str) -> Device {
        Device {
            id: id.into(),
            name: "Living Room".into(),
            model: model.into(),
            kind,
            address: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8009)),
            description: "http://127.0.0.1:1400/xml/desc.xml".into(),
        }
    }

    fn res(url: &str, ct: &str) -> Resolved {
        Resolved {
            url: url.into(),
            name: "Test Radio".into(),
            content_type: ct.into(),
            private: false,
        }
    }

    #[test]
    fn a_speaker_that_stands_still_stops_or_pauses_is_told_apart() {
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        // Stopped for a moment before it begins, then playing; stopped once between two looks is nothing.
        let mut watch = Watch::new(start);
        for (state, secs, word) in [
            (CastPlayState::Stopped, 0, Word::Waiting),
            (CastPlayState::Stopped, 1, Word::Waiting),
            (CastPlayState::Buffering, 2, Word::Waiting),
            (CastPlayState::Playing, 3, Word::Playing),
            (CastPlayState::Stopped, 30, Word::Waiting),
            (CastPlayState::Playing, 31, Word::Playing),
            (CastPlayState::Paused, 32, Word::Held),
            (CastPlayState::Stopped, 33, Word::Waiting),
            (CastPlayState::Stopped, 34, Word::Ended),
        ] {
            assert_eq!(watch.look(&state, at(secs)), word, "{state:?} at {secs} s");
        }
        // Never a sound: stopped, or filling its buffer for ever.
        let mut watch = Watch::new(start);
        assert_eq!(watch.look(&CastPlayState::Stopped, at(7)), Word::Waiting);
        assert_eq!(watch.look(&CastPlayState::Stopped, at(9)), Word::CannotPlay);
        let mut watch = Watch::new(start);
        assert_eq!(watch.look(&CastPlayState::Buffering, at(19)), Word::Waiting);
        assert_eq!(watch.look(&CastPlayState::Buffering, at(21)), Word::CannotPlay);
        // A Chromecast says "finished" for a stream it gave up right after it began.
        let mut watch = Watch::new(start);
        assert_eq!(watch.look(&CastPlayState::Playing, at(1)), Word::Playing);
        assert_eq!(watch.look(&CastPlayState::Finished, at(2)), Word::Waiting);
        assert_eq!(watch.look(&CastPlayState::Finished, at(3)), Word::CannotPlay);
    }

    #[test]
    fn what_is_judged_about_the_station_before_is_not_said_about_the_next_one() {
        let snapshot = CastSnapshot {
            target: CastTarget { output_id: "cast:dlna:test".into(), device: dev(Kind::Dlna, "test", "Speaker") },
            phase: CastPhase::Connecting,
            mime: String::new(),
            stream_title: String::new(),
            said: String::new(),
            error: String::new(),
            volume: 50,
            muted: false,
            volume_known: false,
            speaker_volume_rev: 0,
        };
        // The second station was asked for while the speaker was still asked about the first.
        let shared = Mutex::new(SharedState { snapshot, event: None, asked: 2, done: 1 });
        assert!(!finish(&shared, 1, CastPhase::Failed, CastEvent::Refused("no".into())));
        assert!(shared.lock().unwrap().event.is_none());
        assert_eq!(shared.lock().unwrap().snapshot.phase, CastPhase::Connecting);
        assert!(finish(&shared, 2, CastPhase::Failed, CastEvent::Refused("no".into())));
        assert_eq!(shared.lock().unwrap().event, Some(CastEvent::Refused("no".into())));
    }

    #[test]
    fn sonos_uses_x_rincon_mp3radio_and_live_dlna_flags() {
        let sonos = dev(Kind::Dlna, "uuid:RINCON_000E5812345601400", "Sonos One");
        assert!(is_sonos(&sonos));

        assert_eq!(
            build_speaker_load(&sonos, &res("http://radio.example/stream.mp3", "audio/mpeg")),
            SpeakerLoadKind::LoadFrom {
                url: "x-rincon-mp3radio://radio.example/stream.mp3".into(),
                protocol_info: "http-get:*:audio/mpeg:DLNA.ORG_OP=00;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000".into(),
                mime: "audio/mpeg".into(),
            }
        );
        assert_eq!(
            sonos_radio_uri("https://radio.example/stream.aac"),
            "x-rincon-mp3radio://https://radio.example/stream.aac"
        );
    }

    #[test]
    fn generic_dlna_uses_http_url_with_no_seek_flags() {
        let dlna = dev(Kind::Dlna, "uuid:generic-renderer", "AV Receiver");
        assert!(!is_sonos(&dlna));
        assert_eq!(
            build_speaker_load(&dlna, &res("http://radio.example/aacp", "audio/aacp; charset=utf-8")),
            SpeakerLoadKind::LoadFrom {
                url: "http://radio.example/aacp".into(),
                protocol_info: "http-get:*:audio/aac:DLNA.ORG_OP=00;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000".into(),
                mime: "audio/aac".into(),
            }
        );
    }

    #[test]
    fn chromecast_normalizes_mime_and_maps_hls_to_x_mpegurl() {
        let cast = dev(Kind::Chromecast, "cast-1", "Chromecast Audio");
        for (input_ct, expected_mime) in [
            ("audio/mpeg", "audio/mpeg"),
            ("audio/aac", "audio/aac"),
            ("audio/aacp", "audio/aac"),
            ("application/ogg", "audio/ogg"),
            ("application/vnd.apple.mpegurl", "application/x-mpegurl"),
            ("audio/x-mpegurl", "application/x-mpegurl"),
        ] {
            assert_eq!(
                build_speaker_load(&cast, &res("https://radio.example/live", input_ct)),
                SpeakerLoadKind::Load {
                    url: "https://radio.example/live".into(),
                    mime: expected_mime.into(),
                }
            );
        }
    }

    #[test]
    fn speaker_ip_policy_allows_lan_and_loopback_only() {
        for allowed in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.1.2",
            "192.168.1.42",
            "::1",
            "fc00::1",
            "fd12:3456:789a::1",
        ] {
            let ip: IpAddr = allowed.parse().unwrap();
            assert!(is_allowed_speaker_ip(ip), "expected {allowed} to be allowed");
        }
        for denied in [
            "93.184.216.34",
            "8.8.8.8",
            "169.254.169.254",
            "0.0.0.0",
            "2606:2800:220:1:248:1893:25c8:1946",
            "::ffff:169.254.169.254",
            "::ffff:8.8.8.8",
            "fe80::1",
        ] {
            let ip: IpAddr = denied.parse().unwrap();
            assert!(!is_allowed_speaker_ip(ip), "expected {denied} to be denied");
        }
    }

    static NET_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn dlna_discover_rejects_public_metadata_userinfo_and_offline() {
        let _guard = NET_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = chilpa_stream::network::current();
        chilpa_stream::network::configure(chilpa_stream::network::Policy {
            offline: false,
            ..prev
        });
        assert!(DlnaRenderingControl::discover("http://93.184.216.34:1400/desc.xml").is_none());
        assert!(DlnaRenderingControl::discover("http://169.254.169.254/latest/meta-data/").is_none());
        assert!(DlnaRenderingControl::discover("http://user:pass@127.0.0.1:1400/desc.xml").is_none());
        assert!(DlnaRenderingControl::discover("http://user@127.0.0.1:1400/desc.xml").is_none());

        chilpa_stream::network::configure(chilpa_stream::network::Policy {
            offline: true,
            ..prev
        });
        let offline_res = DlnaRenderingControl::discover("http://127.0.0.1:1400/desc.xml");
        let offline_status = CastSnapshot {
            target: CastTarget {
                output_id: "cast:dlna:test".into(),
                device: dev(Kind::Dlna, "test", "Speaker"),
            },
            phase: CastPhase::Playing,
            mime: "audio/mpeg".into(),
            stream_title: String::new(),
            said: String::new(),
            error: String::new(),
            volume: 50,
            muted: false,
            volume_known: true,
            speaker_volume_rev: 0,
        }
        .to_cast_status();
        chilpa_stream::network::configure(prev);
        assert!(offline_res.is_none());
        assert!(offline_status.offline);
    }

    #[test]
    fn http_exchange_rejects_ctl_injection_and_chunked_and_honors_content_length() {
        use std::net::TcpListener;

        let _guard = NET_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let prev = chilpa_stream::network::current();
        chilpa_stream::network::configure(chilpa_stream::network::Policy {
            offline: false,
            ..prev
        });

        // Header/path CRLF and NUL injection rejected before connecting.
        assert!(http_exchange(addr, "GET", "/ok\r\nEvil: 1", "127.0.0.1", &[], None).is_none());
        assert!(http_exchange(addr, "GET", "/ok\n", "127.0.0.1", &[], None).is_none());
        assert!(http_exchange(addr, "GET", "/ok\0", "127.0.0.1", &[], None).is_none());
        assert!(http_exchange(addr, "GET", "/ok", "127.0.0.1", &[("X-Test", "a\r\nb")], None).is_none());

        // Keep-alive response with Content-Length returns promptly without stalling for timeout.
        let body = "<CurrentVolume>42</CurrentVolume>";
        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).unwrap();
            thread::sleep(Duration::from_millis(600));
        });
        let started = Instant::now();
        let got = http_exchange(addr, "GET", "/vol", "127.0.0.1", &[], None);
        let elapsed = started.elapsed();
        let _ = server.join();
        assert_eq!(got.as_deref(), Some(body));
        assert!(elapsed < Duration::from_millis(400), "stalled {elapsed:?} on keep-alive");

        // Chunked response rejected cleanly.
        let chunk_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let chunk_addr = chunk_listener.local_addr().unwrap();
        let chunk_server = thread::spawn(move || {
            let (mut sock, _) = chunk_listener.accept().unwrap();
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf);
            let resp = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n";
            sock.write_all(resp.as_bytes()).unwrap();
        });
        let chunk_got = http_exchange(chunk_addr, "GET", "/chunked", "127.0.0.1", &[], None);
        let _ = chunk_server.join();
        assert!(chunk_got.is_none());

        chilpa_stream::network::configure(prev);
    }

    #[test]
    fn read_bounded_rejects_oversized_file() {
        let dir = std::env::temp_dir().join(format!("ct-bounded-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("big.json");
        std::fs::write(&path, vec![b'a'; 128]).unwrap();
        assert!(read_bounded(&path, 128).is_ok());
        assert!(read_bounded(&path, 127).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
