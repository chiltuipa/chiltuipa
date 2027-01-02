//! The window as a client of the player: what each seam method of `playback.rs` does in `Remote`.
//!
//! Invariants: a window in Remote mode never plays or queues by its own facade, so every method
//! here sends a command or says "not yet", and the facade is only read (library rows, covers).
//! Text that came from the player is untrusted: control characters are taken out where it
//! enters the window, so every place that draws it is safe.

use super::state::{Item, Playing};
use super::App;
use crate::player::client::{lookup_window, plan_add, Refused, RemotePlayer, State};
use chilpa_api::{Repeat, TrackRow, VolumeView};
use chilpa_chiltuipa_remote::state::{Mode, INTERNED_FROM};
use chilpa_chiltuipa_remote::{At, Cmd, RepeatMode};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The line for everything the player cannot do yet.
pub fn not_yet_text() -> String {
    chilpa_i18n::t("Not yet while the music plays in the background")
}
/// The line when the player is gone.
pub fn stopped_text() -> String {
    chilpa_i18n::t("The player has stopped. Start it again to go on")
}
/// The line while the player is started again.
pub fn starting_text() -> String {
    chilpa_i18n::t("Starting the player")
}

/// The queue, the entry that plays, whether nothing plays, and the library revision of the last page built.
type QueueSeen = (std::sync::Arc<Vec<chilpa_chiltuipa_remote::state::QueueItem>>, Option<chilpa_chiltuipa_remote::state::ItemId>, bool, u64);

/// The player and what the window keeps of it between ticks.
pub struct Remote {
    pub(super) player: RemotePlayer,
    /// The library row of the entry that plays, read once when it changes.
    current: Option<(u64, Option<TrackRow>)>,
    /// Library rows of queue entries by track id, read in one go when the queue changed.
    rows: HashMap<u64, TrackRow>,
    seen: u64,
    /// The places of the queue whose rows were read for the page last (see `queue_fetch_range`).
    read: std::ops::Range<usize>,
    /// How long the songs of the queue last.
    length: Length,
    /// What the queue page was built from: the queue itself (it is a new one for every change of it), the entry that
    /// plays, whether anything plays and the library revision. A pause, a seek or a volume changes none of them.
    queue_seen: Option<QueueSeen>,
    said_lost: bool,
    /// A start that is on its way (see `restart_player`).
    pub(super) restart: Option<std::sync::mpsc::Receiver<Result<RemotePlayer, String>>>,
    /// The restart was asked while music played: it plays again when the new player is there.
    pub(super) resume: bool,
    /// How many commands the player has refused since the window opened: a queue edit that waits for its answer
    /// compares it with the number at the time it was sent.
    pub(super) failed: usize,
    /// How many times the queue page was built from the model.
    rebuilds: u64,
    /// The output id of the player this window last made its own facade choose, so that the pages show the player's.
    pub(super) output_followed: String,
    /// The last line of the player's station that was put in the notice.
    station_said: String,
    /// Station URLs and logo URLs cached for an attached window (`radio_overlay` and `radio_add_current`).
    pub(super) station_logos: Vec<(String, String)>,
    /// Last library revision observed from the player, so marks and lists refresh when servers/ratings change.
    pub(super) library_rev: u64,
    /// True after sending a `ServerSetup` command until the player's command queue drains.
    pub(super) setup_pending: bool,
    /// True when the pending `ServerSetup` command is `Begin`.
    pub(super) setup_begin: bool,
    /// Refusal code when a pending `ServerSetup` command got `Code::Busy`, or any refusal of `Begin`.
    pub(super) setup_refused: Option<chilpa_chiltuipa_remote::Code>,
    /// True after sending a `Rate`, `SetFavorite`, `AddToPlaylist`, or `DeletePlaylist` command until the player answers.
    pub(super) marks_pending: bool,
    /// Pending optimistic favorite states by track id while `SetFavorite` commands are in flight.
    pub(super) pending_favorites: HashMap<i64, bool>,
    /// In-flight `Cmd::SimilarArtists` requests by artist name.
    pub(super) similar_in_flight: HashMap<String, u64>,
    /// Completed `Cmd::SimilarArtists` answers for the current lookup (`loading == false`).
    pub(super) similar_cache: HashMap<String, Vec<String>>,
    /// True if the player returned `Code::Unsupported` for `Cmd::SimilarArtists`.
    pub(super) similar_unsupported: bool,
    /// The question for a player that does not answer (`hang.rs`).
    pub(super) hung: super::hang::Hung,
}

const MAX_STATION_LOGOS: usize = 16;

/// The length of the player's queue, from the numbers of its tracks. A long queue is read a piece at each tick, so that no
/// key waits for it; until it is whole the page names the number of songs only.
#[derive(Default)]
struct Length {
    /// Milliseconds by track number, of every track that was asked for (0: the library does not have it).
    known: HashMap<u64, u64>,
    /// The library revision they were read at.
    rev: u64,
    /// The queue that was added up last, and its sum.
    sum: Option<(std::sync::Arc<Vec<chilpa_chiltuipa_remote::state::QueueItem>>, u64)>,
}

impl Length {
    fn of(&self, queue: &std::sync::Arc<Vec<chilpa_chiltuipa_remote::state::QueueItem>>) -> Option<u64> {
        self.sum.as_ref().filter(|(summed, _)| std::sync::Arc::ptr_eq(summed, queue)).map(|(_, ms)| *ms)
    }
}

/// How many tracks one piece of [`Length`] reads.
const LENGTH_AT_ONCE: usize = 1_000;

impl Remote {
    /// The record of the entry that plays, when the library has it.
    pub fn current_album(&self) -> i64 {
        self.current.as_ref().and_then(|(_, row)| row.as_ref()).map_or(0, |row| row.album_id)
    }

    pub fn new(player: RemotePlayer) -> Remote {
        let library_rev = player.model().library_rev;
        Remote {
            player,
            current: None,
            rows: HashMap::new(),
            seen: u64::MAX,
            read: 0..0,
            length: Length::default(),
            queue_seen: None,
            said_lost: false,
            restart: None,
            resume: false,
            failed: 0,
            rebuilds: 0,
            output_followed: String::new(),
            station_said: String::new(),
            station_logos: Vec::new(),
            library_rev,
            setup_pending: false,
            setup_begin: false,
            setup_refused: None,
            marks_pending: false,
            pending_favorites: HashMap::new(),
            similar_in_flight: HashMap::new(),
            similar_cache: HashMap::new(),
            similar_unsupported: false,
            hung: Default::default(),
        }
    }

    /// Remembers a station logo URL by station URL so looking up an older active
    /// station does not overwrite a newly requested station's logo.
    pub(super) fn remember_station_logo(&mut self, url: &str, logo: &str) {
        if let Some(pos) = self.station_logos.iter().position(|(u, _)| u == url) {
            self.station_logos.remove(pos);
        }
        if self.station_logos.len() >= MAX_STATION_LOGOS {
            self.station_logos.remove(0);
        }
        self.station_logos.push((url.to_string(), logo.to_string()));
    }

    pub(super) fn station_logo_for(&self, url: &str) -> Option<&str> {
        self.station_logos.iter().rev().find(|(u, _)| u == url).map(|(_, l)| l.as_str())
    }

    /// Resets cached per-player state after `:restart` or reconnect to a new player.
    fn reset_for_new_player(&mut self, player: RemotePlayer) -> bool {
        self.player = player;
        self.restart = None;
        self.said_lost = false;
        self.current = None;
        self.seen = u64::MAX;
        self.read = 0..0;
        self.length = Length::default();
        self.queue_seen = None;
        self.output_followed.clear();
        self.station_said.clear();
        self.library_rev = self.player.model().library_rev;
        self.setup_pending = false;
        self.setup_begin = false;
        self.setup_refused = None;
        self.marks_pending = false;
        self.pending_favorites.clear();
        self.similar_in_flight.clear();
        self.similar_cache.clear();
        self.similar_unsupported = false;
        std::mem::take(&mut self.resume)
    }
}

/// Text from the player or a tag, without control characters.
pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn blank(path: String, title: &str, artist: &str, album: &str, ms: u64) -> TrackRow {
    TrackRow {
        id: 0, path, title: clean(title), artist: clean(artist), album: clean(album), album_id: 0, disc: 0, number: 0,
        duration_ms: ms, plays: 0, quality: Default::default(), bit_depth: None, artwork_path: String::new(), available: true,
        composer: String::new(), disc_subtitle: String::new(), work: String::new(), composer_target: String::new(),
        groups: None, explicit: None, ai_generated: None, credits: None, position: String::new(), root_work_id: 0, section: String::new(),
    }
}

/// Range of queue positions whose library metadata is fetched when displaying the remote queue.
/// Small queues load everything; large queues load a window around `center` so opening a 100,000-track
/// queue does not fetch and cache every `TrackRow` at once.
const QUEUE_LOAD_ALL: usize = 1_000;
const QUEUE_WINDOW: usize = 200;

/// `room` is how many rows the list shows: a tall terminal reads more.
fn queue_fetch_range(len: usize, center: usize, room: usize) -> std::ops::Range<usize> {
    if len <= QUEUE_LOAD_ALL {
        return 0..len;
    }
    let window = QUEUE_WINDOW.max(room.saturating_mul(4));
    let start = center.saturating_sub(window / 2);
    let end = (start + window).min(len);
    let start = end.saturating_sub(window);
    start..end
}

/// Whether the rows the list can show around `center` are among those that were read.
fn queue_covers(read: &std::ops::Range<usize>, len: usize, center: usize, room: usize) -> bool {
    // The cursor counts the page's headings too, three at most.
    read.start <= center.saturating_sub(room + 3) && read.end >= (center + room).min(len)
}

impl App {
    pub(crate) fn is_remote(&self) -> bool {
        matches!(self.playback, super::Playback::Remote(_))
    }

    pub(super) fn not_yet(&mut self) {
        self.notice = not_yet_text();
    }

    /// Sends the commands of one user action, or says why not.
    pub(super) fn tell(&mut self, cmds: Vec<Cmd>) {
        let _ = self.tell_tracked(cmds);
    }

    /// Sends the commands of one user action, returning the first request id on success or the refusal text.
    pub(super) fn tell_tracked(&mut self, cmds: Vec<Cmd>) -> Result<u64, String> {
        let super::Playback::Remote(r) = &self.playback else { return Ok(0) };
        let kept = cmds.clone();
        match r.player.send_tracked(cmds) {
            Ok(first) => Ok(first),
            Err(why) => {
                let text = why.text();
                self.notice = text.clone();
                if why == Refused::Lost {
                    self.wish_while_starting(&kept);
                    self.restart_player();
                }
                Err(text)
            }
        }
    }

    /// A key for the music that is pressed while the player is being started again (it takes a few seconds, and the
    /// window still shows the old song meanwhile) is not lost: it says whether the music plays when the player is up.
    fn wish_while_starting(&mut self, cmds: &[Cmd]) {
        let super::Playback::Remote(r) = &mut self.playback else { return };
        if r.restart.is_some() {
            r.resume = resume_after(r.resume, cmds);
        }
    }

    /// Whether the setup of a music server, a mark or a change of a server playlist still waits for the player's answer.
    /// Other commands do not count: a window that only waits for an answer is not busy (`busy` decides how fast the
    /// window ticks, and `:output` of a window of a player resolves at once).
    pub(super) fn remote_busy(&self) -> bool {
        matches!(&self.playback, super::Playback::Remote(r) if r.setup_pending || r.marks_pending)
    }

    /// True once when the player's library revision advances (server sync, add/remove, remote rating).
    pub(super) fn remote_library_changed(&mut self) -> bool {
        let super::Playback::Remote(r) = &mut self.playback else { return false };
        let rev = r.player.model().library_rev;
        if rev == r.library_rev {
            return false;
        }
        r.library_rev = rev;
        true
    }

    /// True once when a pending `Rate`, `SetFavorite`, `AddToPlaylist`, or `DeletePlaylist` command has been answered by the player.
    pub(super) fn remote_marks_answered(&mut self) -> bool {
        let super::Playback::Remote(r) = &mut self.playback else { return false };
        if !r.marks_pending || r.player.waiting() > 0 {
            return false;
        }
        r.marks_pending = false;
        r.pending_favorites.clear();
        true
    }

    /// Sends a music-server setup action to the player and holds `page.follow` until acknowledged.
    pub(super) fn send_server_setup(&mut self, action: chilpa_chiltuipa_remote::ServerSetupCmd) {
        let begin = matches!(action, chilpa_chiltuipa_remote::ServerSetupCmd::Begin { .. });
        if self.ask_player(vec![Cmd::ServerSetup { action }]) {
            if let super::Playback::Remote(r) = &mut self.playback {
                r.setup_pending = true;
                r.setup_begin = begin;
                r.setup_refused = None;
            }
        }
    }

    /// The player's server setup view once the pending setup command has drained, or `None` locally / while waiting.
    /// Returns `(setup, refused)` where `refused` is the error code if `Busy` (or any refusal of `Begin`) ended it.
    pub(super) fn remote_server_setup(&mut self) -> (Option<chilpa_api::ServerSetup>, Option<chilpa_chiltuipa_remote::Code>) {
        if !matches!(self.playback, super::Playback::Remote(_)) {
            return (None, None);
        }
        if matches!(&self.playback, super::Playback::Remote(r) if r.player.waiting() > 0) {
            return (None, None);
        }
        // Read before checking `setup_refused`: an answer that arrived after `remote_now` is already in `answers`.
        self.player_said();
        let super::Playback::Remote(r) = &mut self.playback else { return (None, None) };
        r.setup_pending = false;
        r.setup_begin = false;
        if let Some(code) = r.setup_refused.take() {
            return (None, Some(code));
        }
        let s = &r.player.model().server_setup;
        (
            Some(chilpa_api::ServerSetup {
                step: s.step.clone(),
                error: s.error.clone(),
                busy: s.busy,
                product: s.product.clone(),
                code: s.code.clone(),
                link: s.link.clone(),
                api_key: s.api_key,
                choices: s.choices.clone(),
                ..Default::default()
            }),
            None,
        )
    }

    /// Sends the commands and goes on: the answer is taken up at a later tick (`queue_held_tick`), and the
    /// changes come before it, so the model has them then. True when the commands were sent.
    pub(super) fn ask_player(&mut self, cmds: Vec<Cmd>) -> bool {
        let super::Playback::Remote(r) = &self.playback else { return false };
        r.player.send_all(cmds).is_ok()
    }

    /// The facade's `move`, by ids: going forward the row lands after the target, going back before it.
    pub(super) fn remote_move(&mut self, key: &str, target: &str) -> bool {
        let super::Playback::Remote(r) = &self.playback else { return false };
        let queue = r.player.model();
        let place = |key: &str| key.parse::<u64>().ok().and_then(|id| queue.queue.iter().position(|q| q.id.0 == id));
        let (Some(from), Some(to)) = (place(key), place(target)) else { return false };
        let after = match from.cmp(&to) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => Some(queue.queue[to].id.0),
            std::cmp::Ordering::Greater => to.checked_sub(1).map(|i| queue.queue[i].id.0),
        };
        self.ask_player(vec![Cmd::Move { id: queue.queue[from].id.0, after }])
    }

    /// How many songs the player's queue holds and how long they last, as the facade words it.
    pub(super) fn remote_total(&self) -> Option<String> {
        let super::Playback::Remote(r) = &self.playback else { return None };
        self.queue.as_ref()?;
        let queue = r.player.model().queue.clone();
        let count = queue.len();
        let songs = self.api.tf("{} song", "{} songs", count as i64, &[&count.to_string()]);
        let Some(ms) = r.length.of(&queue) else { return Some(songs) };
        let (hours, minutes) = (ms / 3_600_000, ms / 60_000 % 60);
        let minutes = crate::lang::t_args("{} min", &[&minutes.to_string()]);
        let long = if hours == 0 { minutes } else { format!("{} {minutes}", self.api.tf("{} hr", "{} hrs", hours as i64, &[&hours.to_string()])) };
        Some(format!("{songs} {long}"))
    }

    /// The entry that plays, as the player numbers it.
    pub(super) fn current_item(&self) -> Option<u64> {
        let super::Playback::Remote(r) = &self.playback else { return None };
        r.player.model().current.map(|id| id.0)
    }

    /// The rows of the page that the paths of one action stand for: those the cursor and `play_start` point at, and the
    /// rows a mixed page lists.
    pub(super) fn page_rows(&mut self, paths: usize, play_start: Option<usize>) -> Vec<TrackRow> {
        let cursor = self.page().cursor;
        let wanted: Vec<i64> = match &self.page().rows {
            super::Rows::Tracks(ids) => ids[lookup_window(ids.len(), cursor, paths, play_start)].to_vec(),
            _ => Vec::new(),
        };
        let mut rows: Vec<TrackRow> = self.api.track_rows(&wanted).into_iter().flatten().collect();
        if let super::Rows::Mixed(items) = &self.page().rows {
            rows.extend(items.iter().filter_map(|i| if let Item::Track { row, .. } = i { Some(row.clone()) } else { None }));
        }
        rows
    }

    /// How the player is told of tracks: a library track by its number, anything else by `path:`.
    pub(super) fn refs(&mut self, paths: &[String], play_start: Option<usize>) -> Vec<String> {
        let mut known: HashMap<String, i64> = HashMap::new();
        let rows = self.page_rows(paths.len(), play_start);
        for row in rows.iter().filter(|r| r.id > 0) {
            known.insert(row.path.clone(), row.id);
        }
        paths.iter().map(|p| known.get(p).map_or_else(|| format!("path:{p}"), |id| id.to_string())).collect()
    }

    pub(super) fn remote_play(&mut self, paths: &[String], start: usize) {
        if start >= paths.len() {
            return;
        }
        if let Some(cards) = self.service_cards(paths, Some(start)) {
            self.send_found("play", cards[start..].to_vec());
            return;
        }
        let refs = self.refs(paths, Some(start));
        let super::Playback::Remote(r) = &self.playback else { return };
        match r.player.play(&refs, start) {
            Ok(played) => {
                if let Some(line) = played.note() {
                    self.notice = line;
                }
            }
            Err(why) => {
                self.notice = why.text();
                if why == Refused::Lost {
                    self.restart_player();
                }
            }
        }
    }

    pub(super) fn remote_add(&mut self, paths: &[String], at: At) {
        if let Some(cards) = self.service_cards(paths, None) {
            self.send_found(if matches!(at, At::Next) { "next" } else { "queue" }, cards);
            return;
        }
        let refs = self.refs(paths, None);
        match plan_add(&refs, at) {
            Some((cmds, _)) if cmds.is_empty() => {}
            Some((cmds, _)) => self.tell(cmds),
            None => self.notice = Refused::Invalid.text(),
        }
    }

    /// What a queue row's key (its item id) asks for.
    pub(super) fn remote_row(&mut self, key: &str, act: &str) {
        let Ok(id) = key.parse::<u64>() else { return };
        let super::Playback::Remote(r) = &self.playback else { return };
        let queue = r.player.model().queue.clone();
        let Some(at) = queue.iter().position(|q| q.id.0 == id) else { return };
        let cmd = match act {
            "play" => Cmd::PlayFrom { id },
            "remove" => Cmd::Remove { ids: vec![id] },
            "up" if at > 0 => Cmd::Move { id, after: at.checked_sub(2).map(|i| queue[i].id.0) },
            "down" if at + 1 < queue.len() => Cmd::Move { id, after: Some(queue[at + 1].id.0) },
            "up" | "down" => return,
            _ => return self.not_yet(),
        };
        self.tell(vec![cmd]);
    }

    pub(super) fn remote_menu(&self) -> Vec<Value> {
        [("listen:play", "Play"), ("listen:remove", "Remove"), ("listen:up", "Move up"), ("listen:down", "Move down")]
            .iter().map(|(act, text)| json!({"act": act, "text": self.api.t(text)})).collect()
    }

    pub(super) fn remote_repeat(mode: Repeat) -> RepeatMode {
        match mode {
            Repeat::Off => RepeatMode::Off,
            Repeat::All => RepeatMode::All,
            Repeat::One => RepeatMode::One,
        }
    }

    /// How many commands sent to the background player have not been answered yet.
    pub fn remote_waiting(&self) -> usize {
        match &self.playback {
            super::Playback::Remote(r) => r.player.waiting(),
            super::Playback::Own => 0,
        }
    }

    /// Whether a specific command request sent to the background player is still awaiting its `Done` reply.
    pub(super) fn remote_req_pending(&self, req: u64) -> bool {
        match &self.playback {
            super::Playback::Remote(r) => r.player.req_pending(req),
            super::Playback::Own => false,
        }
    }

    /// How many commands the background player has refused since this window opened.
    pub fn remote_failed(&self) -> usize {
        match &self.playback {
            super::Playback::Remote(r) => r.failed,
            super::Playback::Own => 0,
        }
    }

    /// Takes the sentences of the commands the player refused: the last one is the notice, and each is counted.
    pub(super) fn player_said(&mut self) {
        let super::Playback::Remote(r) = &mut self.playback else { return };
        let answers = r.player.answers();
        r.failed += answers.len();
        if r.setup_pending {
            if let Some(f) = answers.iter().rev().find(|f| f.code == chilpa_chiltuipa_remote::Code::Busy || r.setup_begin) {
                r.setup_refused = Some(f.code);
            }
        }
        if let Some(said) = answers.into_iter().last().map(|f| crate::player::client::code_text(f.code)) {
            self.notice = said;
        }
    }

    /// What the transport shows, from the player's model; none when the window plays itself.
    pub(super) fn remote_now(&mut self) -> Option<Playing> {
        let super::Playback::Remote(r) = &mut self.playback else { return None };
        let model = r.player.model();
        let lost = match r.player.state() {
            State::Lost(_) => true,
            State::Connected => false,
        };
        if lost && !r.said_lost {
            r.said_lost = true;
            self.notice = stopped_text();
        }
        self.player_said();
        let super::Playback::Remote(r) = &mut self.playback else { return None };
        let current = model.current.map(|id| id.0);
        if r.current.as_ref().map(|(id, _)| *id) != current {
            let track = current.and_then(|id| model.queue.iter().find(|q| q.id.0 == id)).map(|q| q.track);
            let row = track.filter(|t| *t < INTERNED_FROM).and_then(|t| self.api.track_rows(&[t as i64]).into_iter().next().flatten());
            r.current = current.map(|id| (id, row));
        }
        let playing = model.transport.mode;
        let index = current.and_then(|id| model.queue.iter().position(|q| q.id.0 == id)).unwrap_or(0);
        let row = r.current.as_ref().and_then(|(_, row)| row.as_ref());
        let shown = model.now_playing.as_ref().filter(|n| Some(n.item.0) == current);
        let live = model.sound.live;
        // While a station is connecting, the entry can still be the library track that played before it.
        let row = row.filter(|_| !live);
        let (mut title, mut artist, album) = match (row, shown) {
            (Some(row), _) => (row.title.clone(), row.artist.clone(), row.album.clone()),
            (None, Some(n)) => (n.title.clone(), n.artist.clone(), n.album.clone()),
            _ => Default::default(),
        };
        // A station renamed in this window is shown by its new name; the player says the one it was given.
        let (url, old) = (&model.sound.station, &model.sound.station_name);
        if !url.is_empty() {
            let station_name = self
                .stations
                .items
                .iter()
                .find(|s| s.url == **url)
                .map(|s| s.display_name())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    if old.is_empty() {
                        crate::radio::station_host(url)
                    } else {
                        old.to_string()
                    }
                });
            for text in [&mut title, &mut artist] {
                if text.as_str() == &**old {
                    text.clone_from(&station_name);
                }
            }
            if !model.sound.station_title.is_empty() && shown.is_none() {
                (title, artist) = crate::radio::format_now_playing(&station_name, &model.sound.station_title, url);
            } else if title.is_empty() {
                (title, artist) = crate::radio::format_now_playing(&station_name, "", url);
            }
        }
        if *r.station_said != *model.sound.station_said {
            r.station_said = model.sound.station_said.to_string();
            if !r.station_said.is_empty() {
                self.notice = clean(&r.station_said);
            }
        }
        let total = if live { 0 } else { shown.map_or(0, |n| n.duration_ms) / 1000 };
        let at = if lost { 0 } else { r.player.position() / 1000 };
        let (shuffle, repeat) = (model.shuffle, match model.repeat {
            chilpa_chiltuipa_remote::state::Repeat::Off => Repeat::Off,
            chilpa_chiltuipa_remote::state::Repeat::All => Repeat::All,
            chilpa_chiltuipa_remote::state::Repeat::One => Repeat::One,
        });
        let (volume, count) = (model.volume, model.queue.len());
        let out = Playing {
            path: row.map(|r| r.path.clone()).or_else(|| current.map(|id| format!("player:{id}"))).unwrap_or_else(|| url.to_string()),
            title: clean(&title),
            artist: clean(&artist),
            album: clean(&album),
            artwork: row.map(|r| r.artwork_path.clone()).unwrap_or_default(),
            playing: !lost && playing != Mode::Stopped,
            paused: !lost && playing == Mode::Paused,
            live,
            seconds: at as f64,
            total: total as f64,
            // What the player says it plays through (its own words); else what the library knows of the file.
            source: if model.sound.source.is_empty() { row.map(|r| r.quality.long()).unwrap_or_default() } else { clean(&model.sound.source) },
            error: clean(&model.sound.trouble),
            index,
            count,
            ..Default::default()
        };
        self.shuffle = shuffle;
        self.repeat = repeat;
        let sound = &model.sound;
        self.volume = VolumeView { percent: volume, muted: sound.muted, locked: !sound.locked.is_empty(), why: clean(&sound.locked), ..Default::default() };
        Some(out)
    }

    /// The player's sound as its own words: source, device, verdict. None when the window plays by itself.
    pub(super) fn remote_sound(&self) -> Option<chilpa_chiltuipa_remote::state::Sound> {
        let super::Playback::Remote(r) = &self.playback else { return None };
        let mut sound = r.player.model().sound.clone();
        for text in [&mut sound.output, &mut sound.output_id, &mut sound.route, &mut sound.status, &mut sound.summary, &mut sound.processing] {
            *text = clean(text);
        }
        let dj = &mut sound.dj;
        for text in [&mut dj.title, &mut dj.artist, &mut dj.how, &mut dj.why] {
            *text = clean(text);
        }
        Some(sound)
    }

    /// How many times the queue page was built from the player's model (0 for a window of its own).
    pub fn queue_rebuilds(&self) -> u64 {
        match &self.playback {
            super::Playback::Remote(r) => r.rebuilds,
            _ => 0,
        }
    }

    /// Whether the player's queue changed since the page was read.
    pub(super) fn remote_queue_changed(&mut self) -> bool {
        let super::Playback::Remote(r) = &mut self.playback else { return false };
        let model = r.player.model();
        let key = (model.current, model.transport.mode == Mode::Stopped, model.library_rev);
        if r.queue_seen.as_ref().is_some_and(|(queue, current, stopped, rev)| std::sync::Arc::ptr_eq(queue, &model.queue) && (*current, *stopped, *rev) == key) {
            return false;
        }
        r.queue_seen = Some((std::sync::Arc::clone(&model.queue), key.0, key.1, key.2));
        true
    }

    /// The queue page from the model.
    pub(super) fn remote_read_queue(&mut self) {
        let super::Playback::Remote(r) = &mut self.playback else { return };
        r.rebuilds += 1;
        let model = r.player.model();
        // The same three parts as the facade's own page, with the same words.
        let current = model.current.and_then(|id| model.queue.iter().position(|q| q.id == id)).unwrap_or(0);
        let cursor = self.queue.as_ref().map_or(current, |p| p.cursor);
        let range = queue_fetch_range(model.queue.len(), cursor, self.room);
        r.read = range.clone();
        let ids: Vec<i64> = model.queue[range.clone()].iter().map(|q| q.track).filter(|t| *t < INTERNED_FROM).map(|t| t as i64).collect();
        if r.seen != model.library_rev || ids.iter().any(|id| !r.rows.contains_key(&(*id as u64))) {
            if r.seen != model.library_rev || r.rows.len() > QUEUE_LOAD_ALL * 2 {
                r.rows.clear();
            }
            r.seen = model.library_rev;
            for piece in ids.chunks(1_000) {
                for row in self.api.track_rows(piece).into_iter().flatten() {
                    r.rows.insert(row.id as u64, row);
                }
            }
        }
        let now = if model.transport.mode == Mode::Stopped { self.api.t("Saved position") } else { self.api.t("Now playing") };
        let (history, next) = (self.api.t("History"), self.api.t("Up next"));
        let mut items: Vec<Item> = Vec::with_capacity(model.queue.len() + 3);
        for (at, q) in model.queue.iter().enumerate() {
            let heading = match at {
                0 if current > 0 => Some(&history),
                at if at == current => Some(&now),
                at if at == current + 1 => Some(&next),
                _ => None,
            };
            items.extend(heading.map(|text| Item::Heading(text.clone())));
            let row = match (r.rows.get(&q.track), &q.text) {
                (Some(row), _) => row.clone(),
                (None, Some(t)) => blank(format!("player:{}", q.id.0), &t.title, &t.artist, &t.album, t.duration_ms),
                (None, None) => blank(format!("player:{}", q.id.0), "", "", "", 0),
            };
            items.push(Item::Track { row, key: q.id.0.to_string() });
        }
        let playing = model.current.map(|id| id.0.to_string()).unwrap_or_default();
        self.show_queue(items, &playing);
        self.remote_length_tick();
    }

    /// Reads the rows of a long queue around the cursor when it has left the part that was read. The page itself stays:
    /// only the rows that were empty are filled.
    pub fn remote_queue_follow(&mut self) -> bool {
        let super::Playback::Remote(r) = &mut self.playback else { return false };
        let Some(page) = &mut self.queue else { return false };
        let super::Rows::Mixed(items) = &mut page.rows else { return false };
        let model = r.player.model();
        let len = model.queue.len();
        if len <= QUEUE_LOAD_ALL || queue_covers(&r.read, len, page.cursor, self.room) {
            return false;
        }
        let range = queue_fetch_range(len, page.cursor, self.room);
        let wanted = &model.queue[range.clone()];
        let ids: Vec<i64> = wanted.iter().map(|q| q.track).filter(|t| *t < INTERNED_FROM && !r.rows.contains_key(t)).map(|t| t as i64).collect();
        if r.rows.len() + ids.len() > QUEUE_LOAD_ALL * 2 {
            // The rows on the page are copies: they stay.
            r.rows.retain(|track, _| wanted.iter().any(|q| q.track == *track));
        }
        for piece in ids.chunks(1_000) {
            for row in self.api.track_rows(piece).into_iter().flatten() {
                r.rows.insert(row.id as u64, row);
            }
        }
        // The page may be a moment older than the model: a row is filled by its own key, never by its place.
        let read: HashMap<String, &TrackRow> = wanted.iter().filter_map(|q| Some((q.id.0.to_string(), r.rows.get(&q.track)?))).collect();
        for item in items.iter_mut() {
            if let Item::Track { row, key } = item {
                if let Some(found) = read.get(key.as_str()).filter(|_| row.id == 0) {
                    *row = (*found).clone();
                }
            }
        }
        r.read = range;
        true
    }

    /// Reads one more piece of the length of the player's queue. True when the whole length is known now.
    pub(super) fn remote_length_tick(&mut self) -> bool {
        if self.queue.is_none() {
            return false;
        }
        let super::Playback::Remote(r) = &mut self.playback else { return false };
        let model = r.player.model();
        if r.length.rev != model.library_rev {
            r.length = Length { rev: model.library_rev, ..Length::default() };
        }
        if r.length.of(&model.queue).is_some() {
            return false;
        }
        let library = |q: &&chilpa_chiltuipa_remote::state::QueueItem| q.track < INTERNED_FROM;
        let ids: Vec<i64> = model.queue.iter().filter(library).filter(|q| !r.length.known.contains_key(&q.track)).take(LENGTH_AT_ONCE).map(|q| q.track as i64).collect();
        for id in &ids {
            r.length.known.insert(*id as u64, 0);
        }
        for row in self.api.track_rows(&ids).into_iter().flatten() {
            r.length.known.insert(row.id as u64, row.duration_ms);
        }
        if ids.len() == LENGTH_AT_ONCE {
            return false;
        }
        let ms: u64 = model.queue.iter().map(|q| match &q.text {
            Some(text) if q.track >= INTERNED_FROM => text.duration_ms,
            _ => r.length.known.get(&q.track).copied().unwrap_or(0),
        }).sum();
        r.length.sum = Some((std::sync::Arc::clone(&model.queue), ms));
        true
    }

    /// Whether the length of the open queue is still being read.
    pub(super) fn remote_length_waits(&self) -> bool {
        let super::Playback::Remote(r) = &self.playback else { return false };
        self.queue.is_some() && r.length.of(&r.player.model().queue).is_none()
    }

    /// The library's numbers of the songs in the player's queue, in order, and how many of its songs the library does
    /// not have. From the player's own list, so that it does not matter which rows the page has read.
    pub(super) fn remote_queue_ids(&self) -> Option<(Vec<i64>, usize)> {
        let super::Playback::Remote(r) = &self.playback else { return None };
        let queue = r.player.model().queue.clone();
        let ids: Vec<i64> = queue.iter().map(|q| q.track).filter(|t| *t < INTERNED_FROM).map(|t| t as i64).collect();
        let left_out = queue.len() - ids.len();
        Some((ids, left_out))
    }

    /// The library ids of these rows of the player's queue, by their keys; a song that is not in the library is not
    /// among them. Empty when this window plays itself.
    pub(super) fn remote_tracks_of(&self, keys: &std::collections::HashSet<String>) -> HashMap<String, i64> {
        let super::Playback::Remote(r) = &self.playback else { return HashMap::new() };
        r.player.model().queue.iter().filter(|q| q.track < INTERNED_FROM).map(|q| (q.id.0.to_string(), q.track as i64)).filter(|(key, _)| keys.contains(key)).collect()
    }

    /// The songs of the player's queue as the ban looks at them: the library's rows, or what the player says of a file of its own.
    pub(super) fn remote_look(&mut self) -> super::playback::QueueLook {
        let super::Playback::Remote(r) = &mut self.playback else { return super::playback::QueueLook { songs: Vec::new(), playing: String::new() } };
        let model = r.player.model();
        let ids: Vec<i64> = model.queue.iter().map(|q| q.track).filter(|t| *t < INTERNED_FROM).map(|t| t as i64).collect();
        let reload = r.seen != model.library_rev || ids.iter().any(|id| !r.rows.contains_key(&(*id as u64)));
        r.seen = model.library_rev;
        if reload {
            for piece in ids.chunks(1_000) {
                for row in self.api.track_rows(piece).into_iter().flatten() {
                    if let super::Playback::Remote(r) = &mut self.playback {
                        r.rows.insert(row.id as u64, row);
                    }
                }
            }
        }
        let super::Playback::Remote(r) = &self.playback else { return super::playback::QueueLook { songs: Vec::new(), playing: String::new() } };
        let songs = model.queue.iter().map(|q| {
            let row = match (r.rows.get(&q.track), &q.text) {
                (Some(row), _) => row.clone(),
                (None, Some(t)) => blank(format!("player:{}", q.id.0), &t.title, &t.artist, &t.album, t.duration_ms),
                (None, None) => blank(format!("player:{}", q.id.0), "", "", "", 0),
            };
            (q.id.0.to_string(), row)
        }).collect();
        super::playback::QueueLook { songs, playing: model.current.map(|id| id.0.to_string()).unwrap_or_default() }
    }

    pub(super) fn remote_found(&self, at: usize) -> Option<String> {
        self.api.found().get(at).filter(|hit| hit.source == "local").map(|hit| hit.id.clone())
    }
}

impl App {
    /// Whether the window is a client of a player and something plays there.
    pub fn remote_playing(&self) -> bool {
        let super::Playback::Remote(r) = &self.playback else { return false };
        matches!(r.player.state(), State::Connected) && r.player.model().transport.mode != Mode::Stopped
    }

    /// Whether the window is a client of a player whose source is a built-in radio station.
    pub fn remote_station_on(&self) -> bool {
        let super::Playback::Remote(r) = &self.playback else { return false };
        let m = r.player.model();
        matches!(r.player.state(), State::Connected) && m.sound.live && !m.sound.station.is_empty()
    }

    /// What the player of this window is doing; `None` when it is not connected.
    pub fn remote_mode(&self) -> Option<Mode> {
        let super::Playback::Remote(r) = &self.playback else { return None };
        matches!(r.player.state(), State::Connected).then(|| r.player.model().transport.mode)
    }

    pub fn remote_model(&self) -> Option<std::sync::Arc<chilpa_chiltuipa_remote::state::Model>> {
        let super::Playback::Remote(r) = &self.playback else { return None };
        matches!(r.player.state(), State::Connected).then(|| r.player.model())
    }

    /// Whether the window is a client of a player at all.
    pub fn is_client(&self) -> bool {
        self.is_remote()
    }

    /// Asks the player to save and end; false when there is none.
    /// The window is about to go and the music stays: what the ban would have taken out of the queue goes now.
    pub fn ban_leaving(&mut self) {
        // The list as Chilpa holds it now, not as the last tick read it.
        self.blocked_read();
        if self.bans_any() {
            self.ban_sweep(usize::MAX);
            let id = self.ban_queue();
            self.ban_clean(id, true, false);
        }
    }

    pub fn end_player(&self) -> bool {
        let super::Playback::Remote(r) = &self.playback else { return false };
        r.player.shutdown(true);
        true
    }

    /// Asks the player to save and end only when nothing is playing and no other window is open.
    pub fn leave_if_idle(&self) -> bool {
        let super::Playback::Remote(r) = &self.playback else { return false };
        r.player.leave_if_idle()
    }

    /// The facade, given up without being dropped: its Drop would write a session (see `overlay::leave_window`).
    pub fn into_api(self) -> chilpa_api::Chilpa {
        self.api
    }

    /// What the window says first: that it is connected, and when the player is of another build, that
    /// it is and how it is started again.
    pub fn connected_words(&self) -> String {
        let super::Playback::Remote(r) = &self.playback else { return String::new() };
        let ours = crate::player::identity().0;
        match r.player.build() {
            theirs if theirs != ours => self.api.tf(
                "Player of another build ({}); :restart starts it again",
                "Player of another build ({}); :restart starts it again",
                1,
                &[&clean(theirs)],
            ),
            _ => crate::player::start::connected(),
        }
    }

    /// `:restart`: the player is asked to save and end, this program starts its own, and the music goes on at the
    /// same place: playing again only if it played. The window stays usable meanwhile.
    pub(super) fn restart_command(&mut self) {
        let playing = self.now.playing && !self.now.paused;
        let super::Playback::Remote(r) = &mut self.playback else {
            self.notice = self.api.t("Nothing plays in the background, so there is nothing to restart");
            return;
        };
        if r.restart.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        r.restart = Some(rx);
        r.resume = playing;
        std::thread::spawn(move || {
            let _ = tx.send(crate::player::start::restart());
        });
        self.notice = starting_text();
    }

    /// The player is lost and a key asked for something: it is started again, not blocking the window.
    /// Nothing starts by itself, so a player that crashes at once cannot loop.
    pub(super) fn restart_player(&mut self) {
        let super::Playback::Remote(r) = &mut self.playback else { return };
        if !matches!(r.player.state(), State::Lost(_)) || r.restart.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        r.restart = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(crate::player::start::again());
        });
        self.notice = starting_text();
    }

    /// Feeds a replacement player into `restart` so tests can exercise `restarted()`.
    #[doc(hidden)]
    pub fn inject_restart_for_test(&mut self, player: RemotePlayer) {
        let super::Playback::Remote(r) = &mut self.playback else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = tx.send(Ok(player));
        r.restart = Some(rx);
    }

    /// The new player, when the start has finished: it replaces the lost one and the queue is there.
    pub(super) fn restarted(&mut self) {
        let super::Playback::Remote(r) = &mut self.playback else { return };
        let Some(rx) = &r.restart else { return };
        match rx.try_recv() {
            Ok(Ok(player)) => {
                let resume = r.reset_for_new_player(player);
                self.cast_watched = false;
                self.cast_remote_seen = None;
                self.outputs_asked = None;
                if let Some(lookup) = &mut self.output_lookup {
                    lookup.saw_searching = false;
                }
                self.notice.clear();
                self.sync_cast_watch();
                if resume {
                    self.tell(vec![Cmd::Play]);
                }
            }
            Ok(Err(why)) => {
                r.restart = None;
                self.notice = why;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(_) => r.restart = None,
        }
    }
}

/// Whether the music plays when the new player is up, after these keys came while it was being started.
fn resume_after(resume: bool, cmds: &[Cmd]) -> bool {
    cmds.iter().fold(resume, |on, cmd| match cmd {
        Cmd::Play => true,
        Cmd::Pause | Cmd::Stop => false,
        Cmd::Toggle => !on,
        _ => on,
    })
}

/// What the window knows of a hit of a service, as the player takes it (`Cmd::Found`).
pub fn card_of_hit(hit: &chilpa_api::Hit) -> chilpa_chiltuipa_remote::FoundCard {
    chilpa_chiltuipa_remote::FoundCard {
        source: hit.source.clone(), id: hit.id.clone(), title: hit.title.clone(), detail: hit.artist.clone(),
        duration_ms: hit.duration_ms, entity: "track".into(), ..Default::default()
    }
}

/// The same for a row of the results that a service found.
pub fn card_of_row(row: &chilpa_api::FoundRow) -> Option<chilpa_chiltuipa_remote::FoundCard> {
    let chilpa_api::FoundRow::Remote(r) = row else { return None };
    // The hit's own JSON helps the player (cover, album); one that would not fit a frame is left out.
    let item = r.item.as_ref().map(|v| v.to_string()).filter(|s| s.len() <= chilpa_chiltuipa_remote::MAX_STRING / 2).unwrap_or_default();
    Some(chilpa_chiltuipa_remote::FoundCard {
        source: r.source.clone(), id: r.id.clone(), title: r.title.clone(), detail: r.detail.clone(), art: r.art.clone(),
        duration_ms: r.duration_ms, collection: r.collection, entity: r.entity.clone(), item,
    })
}

/// The service and the id of a queue entry of a plugin (`remote:plugin/<plugin>/<id>`, each part percent-encoded).
pub fn service_of_entry(entry: &str) -> Option<(String, String)> {
    let rest = entry.strip_prefix("remote:plugin/")?;
    let (plugin, id) = rest.split_once('/')?;
    let (plugin, id) = (unescape(plugin)?, unescape(id)?);
    (!plugin.is_empty() && !id.is_empty()).then_some((plugin, id))
}

fn unescape(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(text.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

impl App {
    /// Sends songs, records or stations of services to the player: the first part as `act`, the rest after it.
    /// For `next` the parts go last to first, as the player puts each right after the song that plays.
    pub(super) fn send_found(&mut self, act: &str, cards: Vec<chilpa_chiltuipa_remote::FoundCard>) {
        // A banned artist is never heard: the songs the window knows are asked before they go; records and playlists are
        // not sent here at all while there are bans (`act_on_found` takes them over their page).
        let before = cards.len();
        let cards: Vec<_> = if self.listed_now() {
            cards.into_iter().filter(|c| !c.collection && self.card_allowed(c)).collect()
        } else {
            cards
        };
        if cards.len() < before {
            self.notice = self.left_out(before - cards.len());
        }
        if cards.is_empty() {
            return;
        }
        let parts: Vec<Vec<chilpa_chiltuipa_remote::FoundCard>> = cards.chunks(chilpa_chiltuipa_remote::MAX_FOUND).map(<[_]>::to_vec).collect();
        let cmds: Vec<Cmd> = match act {
            "play" => parts.into_iter().enumerate().map(|(i, rows)| Cmd::Found { act: if i == 0 { "play" } else { "queue" }.into(), rows }).collect(),
            "next" => parts.into_iter().rev().map(|rows| Cmd::Found { act: "next".into(), rows }).collect(),
            _ => parts.into_iter().map(|rows| Cmd::Found { act: "queue".into(), rows }).collect(),
        };
        self.tell(cmds);
    }

    /// Cards for these queue entries when every one of them is a song of a service the page lists, `None` otherwise.
    pub(super) fn service_cards(&mut self, paths: &[String], play_start: Option<usize>) -> Option<Vec<chilpa_chiltuipa_remote::FoundCard>> {
        if paths.is_empty() || !paths.iter().all(|p| service_of_entry(p).is_some()) {
            return None;
        }
        let rows = self.page_rows(paths.len(), play_start);
        let by_path: HashMap<&str, &TrackRow> = rows.iter().map(|r| (r.path.as_str(), r)).collect();
        paths.iter().map(|p| {
            let (source, id) = service_of_entry(p)?;
            let row = by_path.get(p.as_str())?;
            Some(chilpa_chiltuipa_remote::FoundCard { source, id, title: row.title.clone(), detail: row.artist.clone(), art: String::new(), duration_ms: row.duration_ms, collection: false, entity: "track".into(), item: String::new() })
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_pressed_while_the_player_starts_again_say_whether_it_plays() {
        assert!(resume_after(false, &[Cmd::Toggle]), "Space asks for the music");
        assert!(!resume_after(true, &[Cmd::Toggle]), "Space again takes it back");
        assert!(resume_after(false, &[Cmd::Play]));
        assert!(!resume_after(true, &[Cmd::Pause]));
        assert!(resume_after(true, &[Cmd::Next { from: 1 }]), "other keys change nothing");
        assert!(!resume_after(false, &[Cmd::Stop]));
        assert!(!resume_after(false, &[Cmd::Toggle, Cmd::Toggle]));
    }

    #[cfg(unix)]
    #[test]
    fn restarting_player_clears_pending_favorites_and_similar_state() {
        use chilpa_chiltuipa_remote::unix::{HoldsProfileLock, Listener, Policy, SocketPaths};
        use chilpa_chiltuipa_remote::{read_frame, write_frame, Message, Transport, CURRENT};
        use std::os::unix::fs::PermissionsExt;
        use std::time::Duration;

        struct Lock;
        impl HoldsProfileLock for Lock {}
        struct DirGuard(std::path::PathBuf);
        impl Drop for DirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let dir = DirGuard(std::env::temp_dir().join(format!("rr-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(&dir.0).unwrap();
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o700)).unwrap();

        let connect_one = |name: &str, rev: u64| {
            let paths = SocketPaths::new(Some(&dir.0), name).unwrap();
            let listener = Listener::bind(&paths, Policy::current(), Lock).unwrap();
            let join_paths = paths.clone();
            let client = std::thread::spawn(move || RemotePlayer::connect(&join_paths, "test", Duration::from_secs(5)).unwrap());
            let mut s = listener.accept().unwrap();
            assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Hello { .. })));
            write_frame(&mut s, &Message::Welcome { protocol: CURRENT, build: "t".into(), player_run: rev, library: None }).unwrap();
            assert!(matches!(read_frame(&mut s).unwrap(), Some(Message::Subscribe { .. })));
            write_frame(&mut s, &Message::SnapshotBegin {
                seq: 0,
                now_playing: None,
                transport: Transport { playing: false, paused: false, position_ms: 0, rate_milli: 1000 },
                volume: 50,
                outputs: vec![],
                library_rev: rev,
                queue_len: 0,
                current: None,
                shuffle: false,
                stop_after: false,
                repeat: RepeatMode::Off,
                sound: Default::default(),
                server_setup: Default::default(),
                servers: Default::default(),
            }).unwrap();
            write_frame(&mut s, &Message::SnapshotEnd).unwrap();
            (client.join().unwrap(), s, listener)
        };

        let (p1, _s1, _l1) = connect_one("one", 1);
        let (p2, _s2, _l2) = connect_one("two", 2);
        let mut remote = Remote::new(p1);
        remote.pending_favorites.insert(42, true);
        remote.similar_in_flight.insert("Band".into(), 9);
        remote.similar_cache.insert("Band".into(), vec!["Other".into()]);
        remote.similar_unsupported = true;
        remote.setup_pending = true;
        remote.setup_begin = true;
        remote.setup_refused = Some(chilpa_chiltuipa_remote::Code::Busy);
        remote.marks_pending = true;
        remote.resume = true;

        assert!(remote.reset_for_new_player(p2));
        assert!(remote.pending_favorites.is_empty());
        assert!(remote.similar_in_flight.is_empty());
        assert!(remote.similar_cache.is_empty());
        assert!(!remote.similar_unsupported);
        assert!(!remote.setup_pending);
        assert!(!remote.setup_begin);
        assert!(remote.setup_refused.is_none());
        assert!(!remote.marks_pending);
        assert_eq!(remote.library_rev, 2);
    }

    #[test]
    fn queue_fetch_range_loads_all_for_small_and_windows_for_large() {
        assert_eq!(queue_fetch_range(0, 0, 20), 0..0);
        assert_eq!(queue_fetch_range(500, 250, 20), 0..500);
        assert_eq!(queue_fetch_range(1_000, 0, 20), 0..1_000);
        assert_eq!(queue_fetch_range(100_000, 0, 20), 0..200);
        assert_eq!(queue_fetch_range(100_000, 50_000, 20), 49_900..50_100);
        assert_eq!(queue_fetch_range(100_000, 99_999, 20), 99_800..100_000);
        assert_eq!(queue_fetch_range(100_000, 50_000, 100), 49_800..50_200);
    }

    #[test]
    fn a_long_queue_is_read_again_before_an_empty_row_can_be_seen() {
        for room in [5, 20, 60, 300] {
            for at in [0, 1, 99, 5_000, 9_998, 9_999] {
                let read = queue_fetch_range(10_000, at, room);
                assert!(queue_covers(&read, 10_000, at, room), "just read: {read:?} at {at}, {room} rows");
            }
            let read = queue_fetch_range(10_000, 5_000, room);
            assert!(!queue_covers(&read, 10_000, read.end, room));
            assert!(!queue_covers(&read, 10_000, read.end - 1, room), "the rows below the cursor count");
            assert!(!queue_covers(&read, 10_000, read.start, room), "the rows above the cursor count");
        }
    }
}
