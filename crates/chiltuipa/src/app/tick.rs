//! Time: what is collected from the facade on every tick, and whether
//! something is on its way that should not wait for a slow one.
//!
//! Invariants: `tick` is the only place the transport, the verdict, the
//! volume, the device, the scan line and the lyrics are copied from the
//! facade, and it says whether anything drawn changed; it never blocks (rows
//! read on the query thread come back through the channel).

use super::{App, Playing, Rows, Verdict};
use serde_json::Value;

/// The stages of the signal path that process the sound, in words and separated, found by name (never by place): what a
/// window of its own shows, and what the player sends to a window of the player.
pub fn processing_words_of(api: &chilpa_api::Chilpa, path: &Value) -> String {
    let fixed: Vec<String> = ["Source", "Output", "System mixer", "Device"].iter().map(|label| api.t(label)).collect();
    let processing = api.t("Processing");
    let stages = path["stages"].as_array().cloned().unwrap_or_default();
    let words: Vec<String> = stages
        .iter()
        .filter_map(|stage| {
            let label = stage["label"].as_str()?;
            if fixed.iter().any(|f| f == label) {
                None
            } else if label == processing {
                stage["value"].as_str().map(str::to_string)
            } else {
                Some(label.to_string())
            }
        })
        .collect();
    words.join(", ")
}

impl App {
    /// What Chilpa does to the samples, in words: since Chilpa 0.1.6 the signal path has one stage for each
    /// change (DSD to PCM, Normalization, Volume and so on) between the source and the output, so the
    /// labels of those stages are the words; a stage called Processing holds one word of its own
    /// ("Receiver", "Unchanged").
    fn processing_words(&self, path: &Value) -> String {
        processing_words_of(&self.api, path)
    }

    /// Collects what happened since the last one. True when something that
    /// is drawn changed.
    pub fn tick(&mut self) -> bool {
        let _keep = crate::services::Keeping::new();
        let before = (self.now.clone(), self.verdict.clone(), self.volume.clone(), self.lyric_at, self.scan.clone(), self.device.clone(), self.notice.clone(), self.outputs_trouble.clone(), self.outputs.as_ref().map(|p| p.notice.clone()));
        self.restarted();
        self.hang_watch();
        let last = crate::station::is_last(&self.api);
        let lyrics_seen = self.lyrics_seen;
        let mut dj_changed = false;
        let now = if self.is_remote() {
            chilpa_api::playback_view::PlaybackView::read(self.api.poll(), lyrics_seen)
        } else {
            let _ = self.api.poll();
            dj_changed = self.dj_tick();
            chilpa_api::playback_view::PlaybackView::read(self.api.now_playing(), lyrics_seen)
        };
        // A window that is a client shows the player's state; the facade's own is idle and ignored.
        let remote = self.remote_now();
        // A window of a player shows the cover of the player's song: its own cover, else the stand-in of its record.
        let album_playing = if own_playback_is_remote(self) { self.playing_album() } else { self.dj_heard().map_or(now.album_id, |heard| heard.row.album_id) };
        let held = self.queue_held_tick();
        let own = remote.is_none();
        let raw_error = remote.as_ref().map(|r| r.error.clone()).unwrap_or_else(|| now.error.clone());
        let mut shown = remote.unwrap_or_else(|| Playing {
            source: now.quality.long(),
            path: now.path,
            title: now.title,
            artist: now.artist,
            album: now.album,
            artwork: now.artwork_path,
            playing: now.playing,
            paused: now.paused,
            loading: now.loading,
            live: now.live,
            // Whole seconds: nothing finer is drawn.
            seconds: now.seconds.floor(),
            total: now.total_seconds.floor(),
            output: now.format,
            bit_perfect: now.bit_perfect,
            index: now.index,
            count: now.queue_len,
            error: raw_error.clone(),
        });
        if own {
            self.dj_shown(&mut shown);
        }
        if !shown.path.is_empty() {
            self.last_remote_path = if shown.path.starts_with("remote:") { shown.path.clone() } else { String::new() };
        }
        if !self.chilpa_said.is_empty() && raw_error == self.chilpa_said {
            shown.error.clear();
        } else if self.chilpa_said != raw_error {
            self.chilpa_said.clear();
        }
        if crate::server_watch::parse_skipped_unavailable(&shown.error).is_some() {
            let servers = self.servers_rows();
            shown.error = self.server_watch.name_skipped(&mut self.api, &shown.error, &self.last_remote_path, servers);
        }
        let gone = if own {
            if self.casting_active() {
                self.api.watch_outputs(false);
                if !shown.error.is_empty() {
                    let cast = self.cast_status();
                    let is_load = !shown.playing && !shown.paused;
                    shown.error = self.cached_cast_load_error(
                        &cast.protocol,
                        &shown.source,
                        &shown.path,
                        is_load,
                        &shown.error,
                    );
                } else {
                    self.cast_error_seen = None;
                }
                String::new()
            } else {
                self.cast_error_seen = None;
                self.output_gone(shown.playing, shown.paused, shown.seconds)
            }
        } else {
            String::new()
        };
        let raw_radio_error = shown.error.clone();
        self.radio_overlay(&mut shown);
        // Apply after `radio_overlay` so `radio::classify_error` does not turn the missing-output sentence into "No network" (#35).
        apply_output_gone(&mut shown, gone);
        if !shown.live {
            if !shown.artwork.is_empty() && album_playing > 0 {
                let has_library_cover = match self.album_covers.known_library_cover(album_playing) {
                    Some(known) => known,
                    None => {
                        let has = !self.api.album(album_playing).is_some_and(|a| a.artwork_path.is_empty());
                        self.album_covers.record_library_cover(album_playing, has);
                        has
                    }
                };
                if has_library_cover {
                    self.album_covers.forget(album_playing);
                } else {
                    self.album_covers.remember(album_playing, &shown.artwork);
                }
            }
            shown.artwork = self.standin(album_playing, std::mem::take(&mut shown.artwork));
        }
        // A title comes with the length, a moment after the start. One that is blank then has nothing to say: the file's name does.
        if !shown.live && shown.total > 0.0 {
            if let Some(name) = crate::untitled::instead(&shown.title, &shown.path) {
                shown.title = name;
            }
        }
        let moved = (shown.index, shown.count, shown.path != self.now.path) != (self.now.index, self.now.count, false);
        self.now = shown;
        self.lyric_at = if own { now.lyrics_line } else { -1 };
        if self.chilpa_said != self.api.now_playing().error {
            self.chilpa_said.clear();
        }
        let mut changed = false;
        if own && now.lyrics_revision != lyrics_seen {
            self.lyrics_seen = now.lyrics_revision;
            self.lyric_lines = now.lyrics;
            changed = true;
        }
        let path: Value = serde_json::from_str(&self.api.audio_signal_path()).unwrap_or_default();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let sound = self.remote_sound();
        if let Some(id) = sound.as_ref().map(|s| s.output_id.clone()).filter(|id| !id.is_empty()) {
            self.follow_player_output(&id);
        }
        self.verdict = if let Some(s) = &sound {
            Verdict { status: s.status.clone(), summary: s.summary.clone(), processing: s.processing.clone() }
        } else if own { Verdict { status: text(&path["status"]), summary: text(&path["summary"]), processing: self.processing_words(&path) } } else { Verdict::default() };
        if own && self.dj_heard().is_some() {
            crate::dj::mark_sound(&mut self.verdict.status, &mut self.verdict.summary, &mut self.verdict.processing);
        }

        if own && (self.api.outputs_changed() || self.api.outputs_revision() != self.outputs_seen) {
            self.outputs_seen = self.api.outputs_revision();
            self.device = self.api.output_route();
            self.outputs_refresh();
        }
        let cast_changed = self.outputs_cast_changed();
        if cast_changed || (!own && (self.outputs_seen == u64::MAX || self.outputs_asked.is_some())) {
            if !own {
                self.outputs_seen = self.api.outputs_revision();
            }
            self.outputs_refresh();
        }
        if own {
            if self.casting_active() {
                let cast = self.cast_status();
                self.device = chilpa_chiltuipa_outputs::cast_route(&cast);
            } else {
                self.device = self.api.output_route();
            }
        }
        if let Some(s) = sound {
            self.device = (s.output, s.route);
        }
        self.outputs_trouble = self.api.outputs_failure().unwrap_or_default();
        if own && self.radio.cast_active() {
            if let Some(snap) = self.radio.cast_snapshot() {
                if snap.volume_known {
                    self.volume.percent = snap.volume;
                    self.volume.muted = snap.muted;
                    self.volume.locked = false;
                    self.volume.why.clear();
                }
            }
        } else if own && (self.api.volume_revision() != self.volume_seen || moved || self.api.cast_destination().is_some()) {
            self.volume_seen = self.api.volume_revision();
            self.volume = self.api.player_volume();
        }
        if self.api.scan_revision() != self.scan_seen || self.api.scan_status().running {
            self.scan_seen = self.api.scan_revision();
            let status = self.api.scan_status();
            let (running, error, read, unchanged) = (status.running, status.error.clone(), status.summary.read, status.summary.unchanged);
            self.scan = if running {
                format!("Scanning {}/{}", status.done, status.total.max(status.found))
            } else if error.is_empty() {
                self.servers_sync_line.clone()
            } else {
                super::folders::reading_stopped(&error)
            };
            // The end of a scan is said in words, as a sentence a screen reader reads whole, and the
            // change is drawn without a key.
            if let (false, Some(folder)) = (running, self.reading.take_if(|_| !running)) {
                self.notice = if error.is_empty() {
                    format!("Finished reading {}: {read} files read, {unchanged} unchanged", folder.display())
                } else {
                    format!("Reading {} stopped: {error}", folder.display())
                };
            }
        }
        changed |= self.server_sync_tick();
        changed |= self.server_watch_tick();
        let library_changed = self.api.library_changed() || self.remote_library_changed();
        // Before the page is read again: the page of a playlist that is deleted now is left.
        changed |= self.deletions_tick(library_changed);
        if library_changed {
            self.marks = None;
            self.play_library_changed();
            self.album_covers.library_changed();
            self.artist_pictures.library_changed();
            self.reload_as(true);
            changed = true;
        }
        if self.remote_marks_answered() {
            self.marks = None;
            self.marks_now();
            changed = true;
        }
        changed |= self.ban_tick(library_changed);
        changed |= self.blacklist_follow(library_changed);
        changed |= self.dj_page_tick();
        if self.api.artwork_rev() != self.art_revision {
            self.art_revision = self.api.artwork_rev();
            self.artist_pictures.artwork_changed(self.art_revision);
            self.gallery.renew(self.terminal.art.clone());
            changed = true;
        }
        if self.api.search_changed() {
            self.show_hits();
            changed = true;
        }
        changed |= self.follow_search();
        let queue_changed = self.remote_queue_changed();
        if (moved || queue_changed || dj_changed) && self.queue.is_some() {
            self.read_queue();
            changed = true;
        }
        changed |= self.remote_queue_follow();
        changed |= self.remote_length_tick();
        while let Some(asked) = self.api.window_request() {
            use chilpa_api::WindowRequest::{Quit, QuitAsked};
            // There is no window to raise or hide.
            self.quit |= matches!(asked, Quit | QuitAsked);
        }
        while let Ok((visit, rows)) = self.told.try_recv() {
            if let Some(rows) = self.take_library(visit, rows) {
                self.fill(visit, rows);
            }
            self.arrange_page(visit);
            self.show_hits();
            changed = true;
        }
        changed |= self.poll_output_lookup();
        changed |= self.follow_marks();
        changed |= self.discover_tick();
        changed |= self.home_tick();
        changed |= self.mix_tick();
        changed |= self.hunt_tick();
        changed |= self.reach_tick();
        changed |= self.lyrics_tick();
        changed |= self.plugins_refresh();
        changed |= self.open_tick();
        changed |= self.import_tick();
        changed |= self.gone_tick();
        // The timer first: a station it stopped is not a broken one.
        changed |= self.timers_tick();
        let was_casting = own && self.casting_active();
        changed |= own && self.parked_speaker_tick();
        changed |= self.radio_tick_error(last, &raw_radio_error);
        if own && self.casting_active() != was_casting {
            if self.casting_active() {
                let cast = self.cast_status();
                self.device = chilpa_chiltuipa_outputs::cast_route(&cast);
            } else {
                self.device = self.api.output_route();
            }
            self.outputs_refresh();
            changed = true;
        }
        changed |= self.album_covers_tick();
        changed |= self.artist_pictures_tick();
        changed |= self.play_tick();
        changed |= self.info_tick();
        changed |= self.folders_tick();
        let gallery_new = self.gallery.collect();
        if self.intro.is_none() {
            changed |= gallery_new;
        }
        changed |= self.intro_tick();
        changed |= self.servers_tick();
        changed |= self.playlists_tick();
        changed |= self.settings_tick();
        changed |= held;
        changed |= self.source_albums_tick();
        changed |= self.plugin_page_tick();
        changed |= self.pictures_tick();
        changed || before != (self.now.clone(), self.verdict.clone(), self.volume.clone(), self.lyric_at, self.scan.clone(), self.device.clone(), self.notice.clone(), self.outputs_trouble.clone(), self.outputs.as_ref().map(|p| p.notice.clone()))
    }

    /// Whether something is on its way that should not wait for a slow tick.
    pub fn busy(&self) -> bool {
        self.output_lookup.is_some() || self.importing.is_some() || self.gone_look.is_some() || (self.outputs.is_some() && self.cast_status().searching) || self.radio.cast_connecting() || self.gallery.waiting() || self.radio_pictures.library_waiting() || self.album_covers.waiting() || self.artist_pictures.album_waiting() || self.queue_held.is_some() || self.remote_length_waits() || self.remote_busy() || self.servers_page.as_ref().is_some_and(|p| p.step.busy) || self.mix_busy() || self.hunt.is_some() || self.discover.busy() || self.plugins.as_ref().is_some_and(|p| p.busy()) || self.plugins_catalog.merging() || (self.tabs.current().screen == chilpa_api::navigation::Screen::Home && self.home_waiting()) || matches!(self.pages.get(&self.tabs.visit()).map(|p| &p.rows), Some(Rows::Loading))
    }

    /// True while waiting for an artist portrait dwell timer to fire.
    pub fn artist_picture_waiting(&self) -> bool {
        self.artist_pictures.dwell_waiting()
    }
}

fn own_playback_is_remote(app: &App) -> bool {
    app.is_client()
}

fn apply_output_gone(shown: &mut Playing, gone: String) {
    if !gone.is_empty() {
        shown.error = if shown.error.is_empty() { gone } else { format!("{gone} {}", shown.error) };
    }
}

impl App {
    /// Refreshes the plain server-sync progress line in `self.scan` when no local scan runs (#296).
    fn server_sync_tick(&mut self) -> bool {
        let local_running = self.api.scan_status().running;
        if local_running {
            return false;
        }
        let interval = if self.servers_sync_line.is_empty() {
            std::time::Duration::from_secs(2)
        } else {
            std::time::Duration::from_secs(1)
        };
        if self.servers_sync_at.is_some_and(|t| t.elapsed() < interval) {
            return false;
        }
        self.servers_sync_at = Some(std::time::Instant::now());
        let servers = self.servers_rows();
        // Where `:q` leaves the reading to the player, nothing starts over.
        let goes_on = crate::player::AVAILABLE && !self.config.quit_stops_music;
        let line = crate::server_watch::sync_progress_line(&servers, goes_on);
        let changed = line != self.servers_sync_line;
        if changed {
            let old = std::mem::replace(&mut self.servers_sync_line, line.clone());
            if self.scan.is_empty() || self.scan == old {
                self.scan = line;
            }
        }
        changed
    }

    /// Waits for a music server that went away under the last songs of the queue, and plays on when it answers
    /// again (#294). A window of the player leaves this to the player.
    fn server_watch_tick(&mut self) -> bool {
        if self.is_remote() {
            return false;
        }
        let still = crate::server_watch::stands_still(&self.api) && !self.radio_active();
        let error = self.api.now_playing().error.clone();
        let api = &mut self.api;
        match self.server_watch.observe(std::time::Instant::now(), still, &error, || crate::server_watch::look_at_end(api)) {
            crate::server_watch::Action::None => false,
            crate::server_watch::Action::Wait { notice } => {
                self.chilpa_said = error;
                self.now.error.clear();
                self.notice = notice;
                true
            }
            crate::server_watch::Action::Resume { path, notice } => {
                self.notice.clear();
                // Through the way in, like every start: a song banned meanwhile stays silent, and that is said.
                let row = crate::server_watch::passed_over(&mut self.api, &path);
                if row.is_some_and(|key| self.queue_act(&key, "play", "")) {
                    self.notice = notice;
                }
                true
            }
        }
    }

    /// The sentence for an output that went away while this window's own music played; it goes to the log once.
    /// A window that is a client of the player gets it from the player.
    fn output_gone(&mut self, playing: bool, paused: bool, seconds: f64) -> String {
        use chilpa_chiltuipa_remote::state::Mode;
        let mode = match (playing, paused) {
            (true, false) => Mode::Playing,
            (true, true) => Mode::Paused,
            _ => Mode::Stopped,
        };
        if mode != Mode::Stopped {
            self.api.outputs_changed();
        }
        let revision = self.api.outputs_revision();
        if self.gone_list.0 != revision {
            self.gone_list = (revision, self.api.outputs().into_iter().map(|o| (o.id, o.label)).collect());
        }
        let look = crate::player::output_watch::Look {
            now: std::time::Instant::now(),
            mode,
            seconds: seconds.max(0.0) as u64,
            chosen: &self.api.chosen_output().0,
            listed: self.api.outputs_listed() && self.api.outputs_failure().is_none(),
            outputs: &self.gone_list.1,
            asked: self.last_input.is_some_and(|t| t.elapsed() < crate::player::output_watch::ASKED),
        };
        let said = self.gone.look(&look).unwrap_or_default();
        self.api.watch_outputs(self.gone.watching());
        if said != self.gone_said && !said.is_empty() {
            eprintln!("chiltuipa: {said}");
        }
        self.gone_said = said;
        self.gone_said.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_gone_is_preserved_after_radio_error_classification() {
        let mut shown = Playing { live: true, playing: true, paused: true, ..Default::default() };
        let gone = "The output Headset is gone. Paused at 0:15.".to_string();
        // Before #35, `radio::classify_error` ran after `gone` and turned it into `NoNetwork`.
        assert_eq!(crate::radio::classify_error(&gone), crate::radio::RadioError::NoNetwork);
        apply_output_gone(&mut shown, gone.clone());
        assert_eq!(shown.error, gone);

        let mut both = Playing { live: true, playing: true, paused: true, error: "No network.".into(), ..Default::default() };
        apply_output_gone(&mut both, gone.clone());
        assert_eq!(both.error, "The output Headset is gone. Paused at 0:15. No network.");
    }
}
