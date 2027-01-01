//! The outputs page's seam: opens it, hands it the keys, and carries out
//! what it asks through the facade.
//!
//! Invariants: the page is `Some` exactly while it is open and then takes
//! every key but the global ones (`page_passes`); a key it does not use
//! does nothing; a choice goes through `use_output_as_chosen`, so the
//! facade alone writes Chilpa's settings and moves what is playing; the
//! facade watches the outputs only while the page is open (`close_outputs`
//! is the one place that ends it); a failure to list outputs is kept in
//! `outputs_trouble` and drawn in the bar.

use super::App;
use chilpa_chiltuipa_outputs::{
    clean_query, match_name, name_error_sentence, parse_speaker_id, read_cast_json,
    resolve_all, speaker_id, CastStatus, Group, Model, NameMatch, Request,
};
use crossterm::event::KeyEvent;
use std::time::{Duration, Instant};

const RENDERER_REFUSED: &str = "The renderer refused the command.";

fn is_upnp_protocol(protocol: &str) -> bool {
    let proto = protocol.to_ascii_lowercase();
    proto.contains("upnp") || proto.contains("dlna")
}

/// Returns true when the track's quality label or path indicates Opus audio.
fn is_opus_track(source: &str, path: &str) -> bool {
    let source_lc = source.to_ascii_lowercase();
    if source_lc.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "opus") {
        return true;
    }
    let path_no_query = path.split('?').next().unwrap_or(path);
    std::path::Path::new(path_no_query)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("opus"))
}

fn catalog_codec_for_path(api: &mut chilpa_api::Chilpa, path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    super::playback::queue_row_format(api, path)
}

fn explain_cast_error_with_lookup(
    protocol: &str,
    source: &str,
    path: &str,
    is_load: bool,
    raw_error: &str,
    translated_refusal: &str,
    catalog_format: impl FnOnce(&str) -> Option<String>,
) -> String {
    let trimmed = raw_error.trim();
    let is_refusal = trimmed == RENDERER_REFUSED || trimmed == translated_refusal.trim();
    if !is_load || !is_upnp_protocol(protocol) || !is_refusal {
        return raw_error.to_string();
    }
    let is_opus = is_opus_track(source, path)
        || catalog_format(path).is_some_and(|fmt| is_opus_track(&fmt, ""));
    if is_opus {
        crate::lang::t("This speaker does not accept Opus directly. Choose FLAC or another format, or another output.")
    } else {
        raw_error.to_string()
    }
}

#[cfg(test)]
fn explain_cast_error_with_refusal(
    protocol: &str,
    is_opus: bool,
    is_load: bool,
    raw_error: &str,
    translated_refusal: &str,
) -> String {
    explain_cast_error_with_lookup(
        protocol,
        if is_opus { "Opus" } else { "" },
        "",
        is_load,
        raw_error,
        translated_refusal,
        |_| None,
    )
}

/// Rewrites a generic UPnP/DLNA load refusal into a plain message when the track is Opus.
#[cfg(test)]
fn explain_cast_error(protocol: &str, is_opus: bool, is_load: bool, raw_error: &str) -> String {
    let translated = crate::lang::t("The renderer refused the command.");
    explain_cast_error_with_refusal(protocol, is_opus, is_load, raw_error, &translated)
}

/// Rewrites a generic UPnP/DLNA load refusal for an Opus track, consulting the queue's
/// library/catalog format when `source` was cleared (e.g. `remote:` Subsonic tracks).
pub fn explain_cast_load_error(
    api: &mut chilpa_api::Chilpa,
    protocol: &str,
    source: &str,
    path: &str,
    is_load: bool,
    raw_error: &str,
) -> String {
    let translated = crate::lang::t("The renderer refused the command.");
    explain_cast_error_with_lookup(
        protocol,
        source,
        path,
        is_load,
        raw_error,
        &translated,
        |p| catalog_codec_for_path(api, p),
    )
}

/// Upper bound on waiting for a remote `:output NAME` discovery pass that stalls.
const OUTPUT_LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

/// Pending `:output NAME` request waiting on network speaker discovery.
pub(super) struct OutputLookup {
    pub(super) query: String,
    pub(super) started: Instant,
    pub(super) saw_searching: bool,
}

/// Output or speaker choice awaiting engine confirmation or error.
#[derive(Clone)]
pub(super) struct OutputAsked {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) stale_error: String,
    pub(super) stale_cast: String,
    pub(super) stale_failed: usize,
    pub(super) cast_req: Option<u64>,
}

fn remote_cast_status(sound: &chilpa_chiltuipa_remote::state::Sound, offline: bool) -> CastStatus {
    let c = &sound.cast;
    let mut chosen_id = c.chosen_id.clone();
    let groups: Vec<Group> = if offline || c.offline {
        vec![Group {
            label: crate::lang::t("Speakers on the network"),
            present: false,
            missing: crate::lang::t("offline mode"),
            fidelity: String::new(),
            caveat: String::new(),
            outputs: Vec::new(),
        }]
    } else {
        c.groups
            .iter()
            .map(|g| Group {
                label: g.label.clone(),
                present: true,
                missing: String::new(),
                fidelity: String::new(),
                caveat: g.caveat.clone(),
                outputs: g
                    .speakers
                    .iter()
                    .map(|sp| chilpa_chiltuipa_outputs::Item {
                        id: speaker_id(&sp.protocol, &sp.id),
                        label: sp.name.clone(),
                        detail: sp.detail.clone(),
                        fidelity: String::new(),
                    })
                    .collect(),
            })
            .collect()
    };
    if chosen_id.is_empty() && c.active {
        chosen_id = groups
            .iter()
            .flat_map(|g| g.outputs.iter())
            .find(|i| parse_speaker_id(&i.id).is_some_and(|(p, _)| p == c.protocol || chilpa_chiltuipa_outputs::cast_protocol_title(p) == c.protocol) && i.label == c.name)
            .map(|i| i.id.clone())
            .unwrap_or_default();
    }
    CastStatus {
        active: c.active,
        chosen_id,
        name: c.name.clone(),
        protocol: c.protocol.clone(),
        state: c.state.clone(),
        // `CastState` is a wire type without a typed phase field, so infer it once at this boundary.
        connecting: c.active && c.state == chilpa_i18n::t("Connecting…"),
        error: c.error.clone(),
        searching: !offline && !c.offline && c.searching,
        groups,
        offline: offline || c.offline,
    }
}

impl App {
    /// Cached wrapper around `explain_cast_load_error` so repeated ticks on the same
    /// `(path, source, raw_error)` do not rescan `api.queue_rows()`.
    pub(super) fn cached_cast_load_error(
        &mut self,
        protocol: &str,
        source: &str,
        path: &str,
        is_load: bool,
        raw_error: &str,
    ) -> String {
        if !is_load || !is_upnp_protocol(protocol) {
            self.cast_error_seen = None;
            return raw_error.to_string();
        }
        if let Some((seen_path, seen_source, seen_raw, seen_explained)) = &self.cast_error_seen {
            if seen_path == path && seen_source == source && seen_raw == raw_error {
                return seen_explained.clone();
            }
        }
        let explained =
            explain_cast_load_error(&mut self.api, protocol, source, path, is_load, raw_error);
        self.cast_error_seen = Some((
            path.to_string(),
            source.to_string(),
            raw_error.to_string(),
            explained.clone(),
        ));
        explained
    }

    /// Current speaker inventory and active cast state, whether playback is local or in a background player.
    pub(super) fn cast_status(&self) -> CastStatus {
        if self.is_remote() {
            match self.remote_sound() {
                Some(sound) => remote_cast_status(&sound, self.api.offline()),
                None => CastStatus { offline: self.api.offline(), ..Default::default() },
            }
        } else {
            let mut status = read_cast_json(&self.api.cast_json(), self.api.offline());
            if let Some(radio_cast) = self.radio.cast_status() {
                crate::station_cast::overlay_cast_status(&mut status, radio_cast);
            }
            status
        }
    }

    /// Reads combined `(groups, chosen, route, cast)` uniformly across Own and Remote modes.
    fn combined_outputs(&self) -> (Vec<Group>, String, (String, String), CastStatus) {
        let local = chilpa_chiltuipa_outputs::read(&self.api);
        let cast = self.cast_status();
        let (groups, chosen, route) = resolve_all(local, &cast, self.api.chosen_output().0, self.api.output_route());
        (groups, chosen, route, cast)
    }

    /// Ensures speaker discovery is active iff we are online and either `:outputs` or `:output NAME` needs it.
    pub(super) fn sync_cast_watch(&mut self) {
        let want = !self.api.offline() && (self.outputs.is_some() || self.output_lookup.is_some());
        if want != self.cast_watched {
            self.cast_watched = want;
            self.set_cast_watch(want);
        }
    }

    pub fn open_outputs(&mut self) {
        self.close_pages();
        self.outputs_asked = None;
        self.output_lookup = None;
        self.api.watch_outputs(true);
        self.outputs_watched = true;
        let (groups, chosen, route, _) = self.combined_outputs();
        self.cast_seen = if self.is_remote() { String::new() } else { self.api.cast_json() };
        self.outputs = Some(Model::new(groups, chosen, route));
        // Set `self.outputs = Some(...)` first so `sync_cast_watch` sees the page is open.
        self.sync_cast_watch();
        self.outputs_refresh();
    }

    /// Closes the page and lets the facade stop watching the devices.
    pub(super) fn close_outputs(&mut self) {
        self.outputs = None;
        if self.outputs_asked.as_ref().is_some_and(|a| parse_speaker_id(&a.id).is_none()) {
            self.outputs_asked = None;
        }
        self.api.watch_outputs(false);
        self.outputs_watched = false;
        self.sync_cast_watch();
    }

    /// Switches playback to `id` (local computer output or network speaker), records `outputs_asked`, and returns the status notice.
    fn begin_output_choice(&mut self, id: String, name: String, mut stale_cast: String) -> String {
        let stale_error = self.now.error.clone();
        let stale_failed = self.remote_failed();
        let result = if let Some((protocol, sp_id)) = parse_speaker_id(&id) {
            self.connect_speaker(protocol, sp_id)
        } else {
            self.choose_output(&id).map(|()| None)
        };
        self.outputs_seen = u64::MAX;
        match result {
            Ok(cast_req) => {
                // In Own mode, `cast_connect` may clear the old cast error synchronously before the first tick.
                if !self.is_remote() && parse_speaker_id(&id).is_some() && self.cast_status().error.is_empty() {
                    stale_cast.clear();
                }
                self.outputs_asked = Some(OutputAsked { id, name: name.clone(), stale_error, stale_cast, stale_failed, cast_req });
                crate::lang::t_args("Switching output to \"{}\".", &[&name])
            }
            Err(why) => {
                self.outputs_asked = None;
                crate::lang::translate(&why)
            }
        }
    }

    /// Implements `:output NAME`: switches immediately if known or offline, otherwise runs discovery briefly until resolved.
    pub(super) fn output_command(&mut self, raw: &str) -> Result<(), String> {
        self.output_command_inner(raw, false)
    }

    /// Resolves `raw` for the shell, returning `Err` on ambiguity or when nothing matched offline/idle.
    pub fn output_name_command(&mut self, raw: &str) -> Result<(), String> {
        self.output_command_inner(raw, true)
    }

    pub fn output_pending(&self) -> bool {
        self.output_lookup.is_some() || self.outputs_asked.is_some()
    }

    pub fn take_output_verdict(&mut self) -> Option<Result<String, String>> {
        self.output_verdict.take()
    }

    pub fn chosen_output_label(&self) -> String {
        let (groups, chosen, _, cast) = self.combined_outputs();
        if !cast.name.is_empty() && cast.active {
            return cast.name;
        }
        groups
            .into_iter()
            .flat_map(|g| g.outputs)
            .find(|o| o.id == chosen)
            .map(|o| o.label)
            .unwrap_or_else(|| self.remote_sound().map(|s| s.output).unwrap_or_default())
    }

    fn output_command_inner(&mut self, raw: &str, fail_on_miss: bool) -> Result<(), String> {
        self.output_verdict = None;
        let query = clean_query(raw);
        if query.is_empty() {
            return Err(crate::lang::t("Use :output NAME"));
        }
        let offline = self.api.offline();
        let (groups, _, _, cast) = self.combined_outputs();
        match match_name(&groups, &query) {
            NameMatch::Found(item) => {
                let msg = self.begin_output_choice(item.id, item.label, cast.error);
                self.notice = msg.clone();
                if let Some(page) = &mut self.outputs {
                    page.notice = msg.clone();
                }
                if self.outputs_asked.is_none() {
                    self.output_verdict = Some(Err(msg));
                    if fail_on_miss {
                        return Err(self.notice.clone());
                    }
                }
                return Ok(());
            }
            other @ NameMatch::Doubled { .. } => {
                let msg = name_error_sentence(&query, &other);
                self.notice = msg.clone();
                self.output_verdict = Some(Err(msg.clone()));
                if fail_on_miss {
                    return Err(msg);
                }
                return Ok(());
            }
            other @ NameMatch::NotFound { .. } => {
                let already_idle = self.outputs.is_some()
                    && !cast.searching
                    && !(self.is_remote() && self.remote_waiting() > 0);
                if offline || already_idle {
                    let msg = name_error_sentence(&query, &other);
                    let msg = if offline {
                        format!("{msg} {}", crate::lang::t("Offline mode is on, so network speakers were not searched."))
                    } else {
                        msg
                    };
                    self.notice = msg.clone();
                    self.output_verdict = Some(Err(msg.clone()));
                    if fail_on_miss {
                        return Err(msg);
                    }
                    return Ok(());
                }
            }
        }
        self.output_lookup = Some(OutputLookup { query: query.clone(), started: Instant::now(), saw_searching: false });
        self.sync_cast_watch();
        self.notice = crate::lang::t_args("Looking for output \"{}\"…", &[&query]);
        Ok(())
    }

    /// Resolves a pending `:output NAME` lookup once discovery completes (or times out).
    pub(super) fn poll_output_lookup(&mut self) -> bool {
        if self.output_lookup.is_none() {
            return false;
        }
        // Read `remote_waiting` before `cast_status` so an answer and state arriving between the two cannot finish the lookup early with old state.
        let waiting = self.remote_waiting();
        let cast = self.cast_status();
        let (saw_searching, timed_out) = {
            let pending = self.output_lookup.as_mut().unwrap();
            if cast.searching {
                pending.saw_searching = true;
            }
            (pending.saw_searching, pending.started.elapsed() >= OUTPUT_LOOKUP_TIMEOUT)
        };
        if !timed_out {
            if cast.searching {
                return false;
            }
            if self.is_remote() && !saw_searching && waiting > 0 {
                return false;
            }
        }
        let pending = self.output_lookup.take().unwrap();
        self.sync_cast_watch();
        let (groups, _, _, _) = self.combined_outputs();
        match match_name(&groups, &pending.query) {
            NameMatch::Found(item) => {
                let msg = self.begin_output_choice(item.id, item.label, cast.error);
                self.notice = msg.clone();
                if let Some(page) = &mut self.outputs {
                    page.notice = msg.clone();
                }
                if self.outputs_asked.is_none() {
                    self.output_verdict = Some(Err(msg));
                }
            }
            other => {
                let msg = name_error_sentence(&pending.query, &other);
                self.output_verdict = Some(Err(msg.clone()));
                self.notice = msg;
            }
        }
        true
    }

    /// Whether cast discovery or active speaker state changed since the last tick.
    pub(super) fn outputs_cast_changed(&mut self) -> bool {
        if self.is_remote() {
            let now = self.remote_sound().map(|s| *s.cast);
            if now != self.cast_remote_seen {
                self.cast_remote_seen = now;
                return true;
            }
            return false;
        }
        if self.outputs.is_some() || self.outputs_asked.is_some() || self.casting_active() || self.output_lookup.is_some() {
            let json = format!(
                "{}|{:?}",
                self.api.cast_json(),
                self.radio.cast_status().map(|c| (c.active, c.chosen_id, c.name, c.protocol, c.state, c.error))
            );
            if json != self.cast_seen {
                self.cast_seen = json;
                return true;
            }
        }
        false
    }

    pub(super) fn outputs_key(&mut self, event: KeyEvent) {
        let Some(input) = chilpa_chiltuipa_tui_outputs::input(event) else { return };
        let Some(mut page) = self.outputs.take() else { return };
        match page.input(input) {
            Request::Nothing => {}
            Request::Close => return self.close_outputs(),
            Request::Use(id) => {
                let name = page.current().map(|i| i.label.clone()).unwrap_or_default();
                let stale_cast = self.cast_status().error;
                // Put the page back after `begin_output_choice` so `self.outputs` stays consistent.
                page.notice = self.begin_output_choice(id, name, stale_cast);
            }
        }
        self.outputs = Some(page);
    }

    /// The speaker chosen for a station did not take it, and the radio has just let go of it: its error is gone with it.
    /// `outputs_refresh` sees that error only when it comes between two ticks, not when it comes in the middle of one, so
    /// the page would say "Switching output" for ever. The sentence is in `notice`.
    pub(super) fn speaker_gave_up(&mut self) {
        if self.outputs_asked.take_if(|a| parse_speaker_id(&a.id).is_some()).is_none() {
            return;
        }
        self.output_verdict = Some(Err(self.notice.clone()));
        if let Some(page) = &mut self.outputs {
            page.notice = self.notice.clone();
        }
    }

    /// The lists, the choice and the route again, from the facade; what the engine said about the last choice goes under the list.
    pub fn outputs_refresh(&mut self) {
        let waiting = self.is_remote() && self.remote_waiting() > 0;
        let cast_answered = self
            .outputs_asked
            .as_ref()
            .and_then(|a| a.cast_req)
            .is_some_and(|req| !self.remote_req_pending(req));
        let failed_now = self.remote_failed();
        let (groups, chosen, route, cast) = self.combined_outputs();
        if !self.is_remote() && (cast.active || !cast.error.is_empty()) {
            self.cast_pending = false;
        }
        let error = self.now.error.clone();
        if let Some(page) = &mut self.outputs {
            page.update(groups, chosen.clone(), route);
        }
        // Read from the same `cast` snapshot as `chosen` and `cast.error` so a speaker that fails
        // between two locks cannot be announced as "Now using" before `speaker_gave_up` runs.
        let cast_connecting = cast.active && cast.connecting;
        let resolved = {
            let Some(asked) = self.outputs_asked.as_mut() else { return };
            if failed_now > asked.stale_failed {
                Err(Some(self.notice.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| crate::lang::t("The player could not do that")))
            } else {
                if cast_answered {
                    asked.cast_req = None;
                    asked.stale_cast.clear();
                } else if !asked.stale_cast.is_empty() && (cast.error.is_empty() || cast.error != asked.stale_cast) {
                    asked.stale_cast.clear();
                }
                if !cast.error.is_empty() && cast.error != asked.stale_cast {
                    let is_load = !self.now.playing && !self.now.paused;
                    Err(explain_cast_load_error(
                        &mut self.api,
                        &cast.protocol,
                        &self.now.source,
                        &self.now.path,
                        is_load,
                        &cast.error,
                    ))
                } else if !error.is_empty() && error != asked.stale_error {
                    Err(error)
                } else if !waiting && chosen == asked.id && !cast_connecting {
                    Ok(asked.name.clone())
                } else {
                    return;
                }
            }
        };
        let msg = match &resolved {
            Ok(name) => crate::lang::t_args("Now using \"{}\".", &[name]),
            Err(why) => why.clone(),
        };
        self.outputs_asked = None;
        self.output_verdict = Some(resolved);
        if let Some(page) = &mut self.outputs {
            page.notice = msg;
        } else {
            self.notice = msg;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        explain_cast_error, explain_cast_error_with_lookup, explain_cast_error_with_refusal,
        is_opus_track, RENDERER_REFUSED,
    };

    const OPUS_UNSUPPORTED_MSG: &str =
        "This speaker does not accept Opus directly. Choose FLAC or another format, or another output.";

    #[test]
    fn explain_cast_error_rewrites_upnp_opus_refusal() {
        let msg = explain_cast_error("upnp", true, true, RENDERER_REFUSED);
        assert_eq!(msg, OPUS_UNSUPPORTED_MSG);
        let msg_title = explain_cast_error("DLNA / UPnP", true, true, RENDERER_REFUSED);
        assert_eq!(msg_title, OPUS_UNSUPPORTED_MSG);
    }

    #[test]
    fn explain_cast_error_matches_translated_refusal() {
        let translated = "El reproductor rechazó el comando.";
        let msg = explain_cast_error_with_refusal("upnp", true, true, translated, translated);
        assert_eq!(msg, OPUS_UNSUPPORTED_MSG);
    }

    #[test]
    fn explain_cast_error_keeps_non_load_control_refusal() {
        assert_eq!(
            explain_cast_error("upnp", true, false, RENDERER_REFUSED),
            RENDERER_REFUSED
        );
    }

    #[test]
    fn explain_cast_error_rewrites_remote_opus_from_catalog_format() {
        let msg = explain_cast_error_with_lookup(
            "DLNA / UPnP",
            "",
            "remote:subsonic:42",
            true,
            RENDERER_REFUSED,
            RENDERER_REFUSED,
            |path| (path == "remote:subsonic:42").then(|| "Opus".to_string()),
        );
        assert_eq!(msg, OPUS_UNSUPPORTED_MSG);

        let flac_msg = explain_cast_error_with_lookup(
            "DLNA / UPnP",
            "",
            "remote:subsonic:43",
            true,
            RENDERER_REFUSED,
            RENDERER_REFUSED,
            |_| Some("FLAC".to_string()),
        );
        assert_eq!(flac_msg, RENDERER_REFUSED);
    }

    #[test]
    fn explain_cast_error_keeps_upnp_flac_refusal() {
        assert_eq!(
            explain_cast_error("upnp", false, true, RENDERER_REFUSED),
            RENDERER_REFUSED
        );
    }

    #[test]
    fn explain_cast_error_keeps_chromecast_opus_refusal() {
        assert_eq!(
            explain_cast_error("chromecast", true, true, RENDERER_REFUSED),
            RENDERER_REFUSED
        );
    }

    #[test]
    fn explain_cast_error_keeps_other_upnp_opus_error() {
        assert_eq!(
            explain_cast_error("upnp", true, true, "Connection timed out."),
            "Connection timed out."
        );
    }

    #[test]
    fn is_opus_track_matches_quality_or_extension() {
        assert!(is_opus_track("Opus · 48 kHz", "http://example.invalid/stream?id=1"));
        assert!(is_opus_track("Lossy", "/music/track.opus"));
        assert!(is_opus_track("", "/music/track.OPUS?foo=bar"));
        assert!(!is_opus_track("FLAC · 44.1 kHz / 16-bit", "/music/track.flac"));
        assert!(!is_opus_track("FLAC", "/music/opus.dir/track.flac"));
    }

    #[test]
    fn outputs_refresh_waits_while_the_radio_cast_snapshot_says_connecting() {
        use crate::station_cast::CastTarget;
        let (api, _profile) = crate::services::capture_facade();
        let term = crate::term::Terminal {
            name: "test".into(), tmux: false, colors: None, text: None, dark: true, art: crate::art::Kind::Off,
        };
        let addr = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let mut app = super::App::new(api, term, false);
        app.radio_play_address(&format!("http://{addr}/live"), Some("Quiet FM".into())).unwrap();
        app.radio.resolving = true;
        let id = "speaker:upnp:uuid:pending".to_string();
        let device = chilpa_cast::Device {
            id: "uuid:pending".into(), name: "Pending".into(), model: String::new(), kind: chilpa_cast::Kind::Dlna,
            address: addr, description: format!("http://{addr}/device.xml"),
        };
        app.radio.cast_target = Some(CastTarget { output_id: id.clone(), device });
        let mut page = chilpa_chiltuipa_outputs::Model::new(Vec::new(), String::new(), (String::new(), String::new()));
        page.notice = "Switching output to \"Pending\".".into();
        app.outputs = Some(page);
        app.outputs_asked = Some(super::OutputAsked {
            id, name: "Pending".into(), stale_error: String::new(), stale_cast: String::new(), stale_failed: 0, cast_req: None,
        });
        app.outputs_refresh();
        assert!(app.output_pending(), "a Connecting cast snapshot must not be resolved as Now using");
        assert_eq!(app.outputs.as_ref().unwrap().notice, "Switching output to \"Pending\".");
    }
}
