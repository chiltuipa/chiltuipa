//! Everything that starts a song or puts one into the queue, and nothing else does: Enter, the menu,
//! playlists, results of sources, opened files, the queue page, the media keys.
//!
//! Why: a rule about what may play (a ban, a filter) holds only if there is no way around it. Chilpa's
//! player goes through its queue by itself (next, shuffle, repeat, the song it opens ahead), so what
//! is not in the queue cannot sound, and what is in it came through here.
//!
//! Everything here goes on through `playback.rs`, which asks who makes the sound: this window's
//! facade or a background player. Nothing else may call the facade (`tests/playback_guard.rs`).
//!
//! Invariants: no other file of this program calls a function of the facade that plays, queues or
//! resumes; `tests/one_way_in.rs` fails and names the file, the line and the call. The rows are given
//! with their paths, so that a rule can be asked about the song and not only about its file.

use super::{ban::PIECE, App};
use chilpa_api::open_media::OpenedMedia;
use chilpa_api::{FoundRow, Leads, TrackRow};

/// Where songs go that are added to the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Behind everything.
    End,
    /// Right after what plays.
    Next,
    /// After what was put next.
    Later,
}

/// What became of songs that were asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Went {
    /// How many went to the queue.
    pub songs: usize,
    /// A sentence about songs that were left out; empty when none was. It is on the notice line
    /// already; a caller that says something of its own puts it behind that (`and`).
    pub left_out: String,
}

impl Went {
    fn all(songs: usize) -> Went {
        Went { songs, left_out: String::new() }
    }

    /// `said`, and what was left out behind it.
    pub fn and(&self, said: String) -> String {
        if self.left_out.is_empty() { said } else { format!("{said}. {}", self.left_out) }
    }
}

fn paths_of(rows: &[TrackRow]) -> Vec<String> {
    rows.iter().map(|row| row.path.clone()).collect()
}

impl App {
    /// Starts other music; call it only when there is something to start. While the station's stream stands in this
    /// window's queue it stays the source until that queue was replaced: the facade starts nothing when none of the
    /// songs can be played, and the station then plays on. The player does the same (`player/engine.rs`).
    pub(super) fn start_other<T>(&mut self, start: impl FnOnce(&mut App) -> T) -> T {
        let in_queue = self.station_in_queue();
        if !in_queue {
            self.radio_clear();
        }
        let done = start(self);
        if in_queue {
            if self.station_in_queue() {
                // Songs of a service may come later; the station's own look lets it go then.
                let path = self.api.now_playing().path.clone();
                self.radio.other_music_asked(&path);
            } else {
                self.radio_clear();
            }
        }
        done
    }

    fn station_in_queue(&self) -> bool {
        self.api.queue_paths().iter().any(|path| self.radio.on_stream(path))
    }

    /// Plays `paths` from `at`. None of them: nothing starts, and what plays goes on.
    fn start_from(&mut self, paths: &[String], at: usize) {
        if !paths.is_empty() {
            self.start_other(|app| app.play_from(paths, at));
        }
    }

    /// The listener chose the song at `at`: it plays, with `rows` as the queue.
    pub fn start_song(&mut self, rows: &[TrackRow], at: usize) -> Went {
        if self.bans_any() {
            let (paths, at, went) = self.sift(rows, Some(at));
            self.start_from(&paths, at);
            return went;
        }
        self.start_from(&paths_of(rows), at);
        Went::all(rows.len())
    }

    /// The same for a list held as ids (the page of all tracks), whose rows are not read for it.
    pub fn start_id(&mut self, ids: &[i64], at: usize) -> Went {
        if self.bans_any() {
            let Some((paths, at, went)) = self.sift_ids(ids, at) else { return Went::default() };
            self.start_from(&paths, at);
            return went;
        }
        let Some(reader) = self.api.reader() else { return Went::default() };
        let (paths, start) = reader.paths_with_start(ids, at);
        let Some(start) = start else { return Went::default() };
        self.start_from(&paths, start);
        Went::all(paths.len())
    }

    /// Plays `rows` as a whole from the first (a mix, an album); no song of them was chosen.
    pub fn start_all(&mut self, rows: &[TrackRow]) -> Went {
        if self.bans_any() {
            let (paths, at, went) = self.sift(rows, None);
            self.start_from(&paths, at);
            return went;
        }
        self.start_from(&paths_of(rows), 0);
        Went::all(rows.len())
    }

    /// Plays a saved playlist, whose rows are `rows`. No song in the result: it has nothing to play.
    pub fn start_playlist(&mut self, id: i64, rows: &[TrackRow]) -> Went {
        // A plugin's playlist is a card and no saved list. Chilpa plays a saved list in its own order only, so
        // a list shown in another order plays the rows as shown (Chilpa then does not count the play).
        if id < 0 || self.song_order(id).0 != chilpa_chiltuipa_playlists::SongOrder::Own {
            return self.start_all(rows);
        }
        if self.bans_any() {
            // Chilpa would read the list again itself and play all of it.
            let went = self.start_all(rows);
            if went.songs > 0 && !self.is_remote() {
                self.api.playlist_started(id);
            }
            return went;
        }
        let paths = paths_of(rows);
        Went::all(self.start_other(|app| app.play_saved(id, &paths)))
    }

    /// Hands a plugin a change of one of its playlists (`playlist.{action}`). It starts and queues nothing; it is here because
    /// the same call of the facade can, and so nothing but a change of a playlist gets out through it.
    pub(super) fn hand_playlist_change(&mut self, plugin: &str, action: &str, mut ask: serde_json::Value) {
        ask["action"] = format!("playlist.{action}").into();
        self.api.sources_command("native", plugin, &ask.to_string());
    }

    /// Adds songs to the queue; they start if nothing plays.
    pub fn add_songs(&mut self, rows: &[TrackRow], place: Place) -> Went {
        let (paths, went) = if self.bans_any() {
            let (paths, _, went) = self.sift(rows, None);
            (paths, went)
        } else {
            (paths_of(rows), Went::all(rows.len()))
        };
        if paths.is_empty() {
            return went;
        }
        match place {
            Place::End => self.enqueue_here(&paths),
            Place::Next => self.play_next_here(&paths),
            Place::Later => self.play_later_here(&paths),
        }
        went
    }

    /// Plays these paths from the first, as a list of no smart playlist (a theme of `--play` made of playlists).
    pub(super) fn start_paths(&mut self, paths: &[String]) {
        let paths = self.sieve_paths(paths.to_vec());
        if !paths.is_empty() {
            self.start_other(|app| app.play_paths(&paths));
        }
    }

    /// Adds these paths to the end of the queue (a refill of such a theme).
    pub(super) fn queue_paths(&mut self, paths: &[String]) {
        let paths = self.sieve_paths(paths.to_vec());
        if !paths.is_empty() {
            self.enqueue_here(&paths);
        }
    }

    /// Plays the result of a source at `at` among the facade's hits.
    pub(super) fn start_hit(&mut self, at: usize) {
        let Some(hit) = self.api.found().get(at) else { return };
        let (artist, title) = (hit.artist.clone(), hit.title.clone());
        // Chilpa does not ask its list here, so it is asked also when the ban is not strict.
        if !self.may_play_hit(&artist, &title) {
            return;
        }
        self.start_other(|app| app.play_hit(at));
        // The facade queues the other local results behind it.
        self.ban_looks();
    }

    /// Enter on what a source found: a song plays; a record or a playlist says where its page is.
    pub(super) fn start_found(&mut self, row: FoundRow) -> Leads {
        let opens = matches!(&row, FoundRow::Remote(r) if r.collection);
        if self.bans_any() && !opens && !self.is_remote() {
            // The songs the row stands for, as rows (the facade takes a remote song into its catalogue first).
            let ids = self.api.found_track_ids(&row);
            let rows: Vec<TrackRow> = self.rows_of(&ids).into_iter().flatten().collect();
            if !self.sift(&rows, None).2.left_out.is_empty() {
                self.start_all(&rows);
                return Leads::Nowhere;
            }
        }
        if opens {
            return self.act_on_found(row, "open");
        }
        self.start_other(|app| app.act_on_found(row, "play"))
    }

    /// Plays a record or a playlist of a service as a whole. Its songs may come later; a station plays until then.
    pub(super) fn start_collection(&mut self, row: FoundRow) {
        self.start_other(|app| app.act_on_found(row, "play"));
    }

    /// Makes a queue of files from outside; none of them plays until it is chosen on its page. True when the window shows it (a window of a background player has them played by the player and shows nothing).
    pub(super) fn open_queue(&mut self, media: OpenedMedia) -> bool {
        self.play_opened(media)
    }

    /// Does `act` on the row of a queue with that key: `play`, `move` to the row `target`, `remove`
    /// and what else the facade's menu of the row names.
    pub(super) fn queue_act(&mut self, key: &str, act: &str, target: &str) -> bool {
        if act == "play" && self.bans_any() && !self.may_play_row(key) {
            return false;
        }
        if act == "play" {
            // The facade changes to the row a moment later, so its answer counts here and not the queue.
            let starts = self.row_action(key, act);
            if starts {
                self.radio_clear();
            }
            return starts;
        }
        match act {
            "move" => self.move_row(key, target),
            "remove" => self.remove_row(key),
            _ => self.row_action(key, act),
        }
    }

    /// Puts a song that was taken out back at the end of the queue on the page.
    pub(super) fn queue_put_back(&mut self, row: &TrackRow, after: Option<&str>) -> bool {
        if self.bans_any() && self.sift(std::slice::from_ref(row), Some(0)).2.songs == 0 {
            return false;
        }
        self.add_row(row, after)
    }

    /// The next or the previous queue on the queue page. Nothing plays.
    pub(super) fn queue_turn(&mut self, next: bool) {
        self.queue_order(if next { "next" } else { "previous" }, "", "");
    }

    /// Empties the queue (`clear`) or saves it as a playlist (`saveNamed`). Nothing plays.
    pub(super) fn queue_command(&mut self, act: &str, target: &str, name: &str) {
        if matches!(act, "clear" | "saveNamed") {
            self.queue_order(act, target, name);
        }
    }

    /// Plays the queue that waits, from where it stands. Never asked while a station is the source: the key then
    /// starts or stops the station (`actions.rs`), and only a station that was about to be tuned in is dropped here.
    pub(super) fn start_queue(&mut self) {
        self.radio_clear();
        if self.bans_any() {
            let id = self.ban_queue();
            self.ban_clean(id, true, true);
            self.ban_looks();
        }
        self.queue_order("play", "", "");
    }

    /// Pauses, or goes on with what was paused or left at the last end of the program.
    pub(super) fn hold_still(&mut self, paused: bool) {
        if !paused && self.bans_any() {
            let id = self.ban_queue();
            self.ban_clean(id, false, true);
        }
        self.set_paused(paused);
    }

    /// The next song.
    pub(super) fn go_next(&mut self) {
        // A banned song that sounded was left for the next one already.
        self.ban_sweep(PIECE);
        if self.bans_any() && self.ban_clean(self.ban_queue(), true, false) {
            return;
        }
        self.next();
    }

    /// The previous song, or the start of this one, as Chilpa's back button is set.
    pub(super) fn go_back(&mut self) {
        if self.bans_any() && self.ban_clean(self.ban_queue(), true, false) {
            return;
        }
        self.previous();
    }
}
