//! Discover on the home page: records of the own library that are like what was played lately.
//!
//! The score and the reasons are `chilpa-chiltuipa-mix` (`discover`); this file reads the library into it, keeps the
//! answer for the day, and words the reasons through the catalogs.
//!
//! Invariants: the library is read only through `chilpa-api`; what takes long (the ids of the records and the
//! genres of each) runs on the query thread, the records themselves are read 500 at a time on the tick, never
//! more than `CANDIDATES` of them, so 100,000 songs cost the same as 3,000 records; the list is a pure
//! function of the records, the taste, the day and the ban rule, so it is the same for the whole day, in
//! memory and (the ids and the reason as data) in the program's own cache folder, never in Chilpa's data;
//! another day, or `:discover again`, makes a new one; nothing is computed while the setting is off; banned
//! records hidden by album or genre are left out by the library's own listing (asked for a kept list too), and
//! artists are dropped by the `Allow` the window was given, when the list is made and again when it is
//! read back from the cache.

use super::{App, Item};
use chilpa_api::{Album, Filter, TrackOrder};
use chilpa_chiltuipa_mix::{discover, Allow, DiscoverReason as Reason, Everything, Record};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// What Chilpa's own blacklist hides, as the rule `chilpa-chiltuipa-mix` asks for.
struct Hidden(HashSet<String>);

impl Allow for Hidden {
    fn may_be_chosen(&self, _: i64, artists: &[&str]) -> bool {
        !artists.iter().any(|name| self.0.contains(*name))
    }
}

/// Every rule at once: all of them must allow.
struct Both(Vec<Arc<dyn Allow + Send + Sync>>);

impl Allow for Both {
    fn may_be_chosen(&self, id: i64, artists: &[&str]) -> bool {
        self.0.iter().all(|rule| rule.may_be_chosen(id, artists))
    }
}

/// Rows of the shelf.
pub const LIMIT: usize = 20;
/// Records of the recently played section that make the taste.
const TASTE: usize = 10;
/// How many of the records played last are kept out of Discover.
const LATELY: usize = 100;
/// Records read for the score, at most.
const CANDIDATES: usize = 3_000;
/// Questions asked again after a change of the blacklist, a moment apart.
const SETTLE_CHECKS: u8 = 3;
const SETTLE_EVERY: std::time::Duration = std::time::Duration::from_millis(150);
/// Records read in one tick.
const CHUNK: usize = 250;
const MOST_GENRES: usize = 60;
const GENRE_CHARS: usize = 256;
const HEADER: &str = "chiltuipa discover 1";

/// One row of the shelf: the record and why it is there, as data.
#[derive(Clone, Debug)]
pub struct Found {
    pub album: Album,
    pub reason: Reason,
}

/// What the thread read: the taste, and the candidates with their genres.
struct Read {
    taste: Vec<i64>,
    /// Each genre name once; the candidates point into it.
    names: Vec<String>,
    candidates: Vec<(i64, Vec<u16>)>,
}

enum Phase {
    Idle,
    Reading { day: i64, job: Receiver<Option<Read>> },
    Fetching { day: i64, read: Read, at: usize, records: Vec<(Record, Album)> },
}

pub struct Discover {
    /// The day of `found`; `None` before the first list.
    day: Option<i64>,
    found: Vec<Found>,
    phase: Phase,
    /// When a list could not be made (the library could not be read); no new try for a minute.
    failed: Option<std::time::Instant>,
    /// Who may be chosen; the one rule every list of ours is given.
    allow: Arc<dyn Allow + Send + Sync>,
    /// Which records of the list Chilpa's library shows now. A list from the cache file is on the page only
    /// after this was asked, and it is asked again whenever the page is read again.
    visible: HashSet<i64>,
    /// That question on its way.
    check: Option<Receiver<HashSet<i64>>>,
    /// Whether the waiting place is old enough to say so (see `asked`).
    late: bool,
    /// Whether `visible` is the library's answer for the list on the page (a list made just now, or a check came
    /// back). A list read from the cache file is not on the page before that.
    vetted: bool,
    /// No job (check or making) starts before this; every job's end sets it `pace` ahead.
    rest_until: Option<std::time::Instant>,
    pace: std::time::Duration,
    /// How long a list made without a taste is kept before the first plays make it anew.
    remake: std::time::Duration,
    /// When the list on the page was made without a taste (shown, not kept for the day).
    unkept_at: Option<std::time::Instant>,
    /// A first run ended with nothing for Discover: the place of the shelf is closed and stays so.
    closed: bool,
    /// When Discover was first asked for with no list to show; kept in the cache folder, so a restart goes on counting.
    asked: Option<std::time::SystemTime>,
    asked_read: bool,
    /// Whether the waiting place was in the rows the last time they were made.
    row_shown: bool,
    /// Chilpa's blacklist as it was at the last question; a change of it ends the rest at once (a record just blocked
    /// goes from the shelf now, not in a minute).
    block_seen: String,
    /// The blacklist as it was when the check in flight was asked.
    check_blocks: String,
    /// The blacklist changed while a check was on its way.
    recheck: bool,
    /// Checks still to be asked after a change of the blacklist: a library read right then may not have the change
    /// yet, and the check that read it would otherwise be the last (#317).
    settle: u8,
    /// When the next of them is asked.
    settle_at: Option<std::time::Instant>,
    /// When the blacklist was last looked at by the tick.
    block_looked: Option<std::time::Instant>,
    /// Jobs given to the query thread (checks and listings), for the tests.
    jobs: u32,
    /// When the job now on its way was given (the making of a list, or a check).
    job_since: Option<std::time::Instant>,
    /// How long a job may take before it is given up.
    limit: std::time::Duration,
    /// Give-ups since the last list that was made; at `MOST_GIVE_UPS` Discover is closed for the session.
    giveups: u8,
    /// The job on its way is the second try (the never-played list).
    fallback: bool,
    /// Discover is closed for this session: its jobs took too long, again and again.
    dead: bool,
    /// For tests: the jobs sleep instead of reading.
    hang: Arc<std::sync::atomic::AtomicBool>,
    /// The library changed while a list was being made: when it ends it is made again from what is there.
    again_after: bool,
    /// The query thread of Discover alone: pages and the mix have the window's own, so a job of Discover that hangs
    /// and is given up never holds a page behind it or takes its reads along.
    worker: Option<chilpa_api::QueryWorker>,
}

impl Default for Discover {
    fn default() -> Discover {
        Discover { day: None, found: Vec::new(), phase: Phase::Idle, failed: None, allow: Arc::new(Everything), visible: HashSet::new(), check: None, late: false, vetted: false, rest_until: None, pace: PACE, remake: REMAKE, unkept_at: None, closed: false, asked: None, asked_read: false, row_shown: false, block_seen: String::new(), check_blocks: String::new(), recheck: false, settle: 0, settle_at: None, block_looked: None, jobs: 0, job_since: None, limit: JOB_LIMIT, giveups: 0, fallback: false, dead: false, hang: Arc::new(std::sync::atomic::AtomicBool::new(HELD_FROM_START.load(std::sync::atomic::Ordering::SeqCst))), again_after: false, worker: None }
    }
}

/// No check and no making sooner than this after the last one ended, whatever the library does.
const PACE: std::time::Duration = std::time::Duration::from_secs(60);
/// A list made without a taste is made anew when the first plays are there, but not more often than this.
const REMAKE: std::time::Duration = std::time::Duration::from_secs(180);
/// For tests: a program made while this is on has its Discover held from before its first job.
static HELD_FROM_START: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The most time the genres of the library are read for; a list is on the page soon even on a slow machine.
/// A job of Discover (the making of a list, or a check) that takes longer is given up: the page gets the list of
/// records never played, from the library's own album listing, and the query thread is started anew.
const JOB_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);
/// Give-ups in a row after which Discover stays closed until `:discover again`.
const MOST_GIVE_UPS: u8 = 3;
const GATHER_BUDGET: std::time::Duration = std::time::Duration::from_secs(3);

impl Discover {
    /// A list is on the page: it was made or checked by the library.
    fn showable(&self) -> bool {
        !self.found.is_empty() && self.vetted
    }

    fn rested(&self) -> bool {
        self.rest_until.is_none_or(|at| std::time::Instant::now() >= at)
    }

    fn rest(&mut self) {
        self.rest_until = Some(std::time::Instant::now() + self.pace);
    }

    /// Whether the waiting place is in the rows: work is on its way and there is no list to show.
    fn waiting_row(&self) -> bool {
        self.busy() && !self.showable() && !self.closed
    }

    pub fn busy(&self) -> bool {
        self.check.is_some() || !matches!(self.phase, Phase::Idle)
    }
}

/// How long the place waits for a list before it says there is nothing yet (a new profile whose library is still
/// being read, a library that cannot be read).
pub(super) const WAITS_FOR_LIST: std::time::Duration = std::time::Duration::from_secs(5);

/// Days since the epoch, by the system clock.
fn today() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as i64)
}

/// The program's own cache file of the list of the day.
fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("chiltuipa/discover"))
}

/// The file that keeps the time of the first request.
fn asked_path() -> Option<PathBuf> {
    cache_path().map(|p| p.with_file_name("discover-asked"))
}

/// The biggest cache file read (a list of 20 is well under 8 KiB; a bigger file is not ours).
const CACHE_BYTES: u64 = 64 * 1024;

/// Text for one field: control characters and the invisible ones that reorder or hide text (direction
/// marks, zero-width, byte order mark) become a space, and no more than `GENRE_CHARS` characters stay.
fn plain(text: &str) -> String {
    text.chars().take(GENRE_CHARS).map(|c| if c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}') { ' ' } else { c }).collect()
}

/// The text of the cache file; nothing when there is none or when it is bigger than it can be.
fn cache_text() -> Option<String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(cache_path()?).ok()?.take(CACHE_BYTES + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= CACHE_BYTES).then_some(text)
}

/// Writes the cache file by a temporary file of its own that must not exist yet (owner only), then a rename.
fn cache_write(day: i64, picks: &[(i64, Reason)]) -> bool {
    use std::io::Write as _;
    let Some(path) = cache_path() else { return false };
    let part = path.with_extension(format!("part{}", std::process::id()));
    let _ = std::fs::remove_file(&part);
    let made = path.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok());
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let done = made && options.open(&part).and_then(|mut f| f.write_all(write(day, picks).as_bytes())).and_then(|()| std::fs::rename(&part, &path)).is_ok();
    if !done {
        let _ = std::fs::remove_file(&part);
    }
    done
}

/// The list as text: the header, the day, then one line for each record: id, kind, what the kind needs.
pub fn write(day: i64, picks: &[(i64, Reason)]) -> String {
    let mut out = format!("{HEADER}\n{day}\n");
    for (id, reason) in picks {
        let (kind, arg) = match reason {
            Reason::LikeRecord { title } => ("like", plain(title)),
            Reason::SameGenre { genre } => ("genre", plain(genre)),
            Reason::SameDecade { decade } => ("decade", decade.to_string()),
            Reason::SameArtistNew { artist } => ("artist", plain(artist)),
            Reason::NotPlayedYet => ("new", String::new()),
        };
        out.push_str(&format!("{id}\t{kind}\t{arg}\n"));
    }
    out
}

/// The list of a text written by [`write()`]; `None` when it is not one.
pub fn read(text: &str) -> Option<(i64, Vec<(i64, Reason)>)> {
    let mut lines = text.lines();
    if lines.next()? != HEADER {
        return None;
    }
    let day = lines.next()?.parse().ok()?;
    let mut picks = Vec::new();
    for line in lines.take(LIMIT + 1) {
        let mut part = line.splitn(3, '\t');
        let id: i64 = part.next()?.parse().ok()?;
        let (kind, arg) = (part.next()?, plain(part.next()?));
        let reason = match kind {
            "like" => Reason::LikeRecord { title: arg },
            "genre" => Reason::SameGenre { genre: arg },
            "decade" => Reason::SameDecade { decade: arg.parse().ok()? },
            "artist" => Reason::SameArtistNew { artist: arg },
            "new" => Reason::NotPlayedYet,
            _ => return None,
        };
        picks.push((id, reason));
    }
    (picks.len() <= LIMIT).then_some((day, picks))
}

/// The reason in the listener's words. Literals, so that the extractor sees every text.
pub fn say(reason: &Reason) -> String {
    match reason {
        Reason::LikeRecord { title } => crate::lang::tf("Like {}", "Like {}", 1, &[title]),
        Reason::SameGenre { genre } => crate::lang::t_args("Same genre: {}", &[genre]),
        Reason::SameDecade { decade } => crate::lang::t_args("Same decade: the {}s", &[&decade.to_string()]),
        Reason::SameArtistNew { artist } => crate::lang::t_args("More by {}", &[artist]),
        Reason::NotPlayedYet => crate::lang::t("Not played yet"),
    }
}

/// The ids of the records, the genres of each and, when there are too many, those that share a genre with the
/// taste first. Read on the query thread.
fn gather(reader: &chilpa_api::Reader, taste: Vec<i64>) -> Read {
    let all = Filter::default();
    let ids = reader.snapshot(&all, TrackOrder::Title).album_ids;
    let facets = reader.facets(&all);
    let mut genres: HashMap<i64, Vec<u16>> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    // The most used genres first, as many as the budget of time allows: the taste's genres are among them in nearly
    // every library, and a list is on the page in seconds even where one listing of a genre takes long.
    let started = std::time::Instant::now();
    let mut used: Vec<_> = facets.genres.iter().filter(|g| !g.key.trim().is_empty()).collect();
    used.sort_by_key(|g| std::cmp::Reverse(g.albums));
    for (n, genre) in used.into_iter().take(MOST_GENRES).enumerate() {
        if n > 0 && started.elapsed() > GATHER_BUDGET {
            break;
        }
        names.push(plain(&genre.key));
        for id in reader.snapshot(&Filter { genres: vec![genre.key.clone()], ..Filter::default() }, TrackOrder::Title).album_ids {
            genres.entry(id).or_default().push(n as u16);
        }
    }
    let liked: HashSet<&u16> = taste.iter().filter_map(|id| genres.get(id)).flatten().collect();
    let mut first: Vec<i64> = taste.clone();
    let mut rest: Vec<i64> = Vec::new();
    let known: HashSet<i64> = taste.iter().copied().collect();
    for id in ids {
        if known.contains(&id) {
            continue;
        }
        if genres.get(&id).is_some_and(|g| g.iter().any(|g| liked.contains(g))) {
            first.push(id);
        } else {
            rest.push(id);
        }
    }
    first.extend(rest);
    first.truncate(CANDIDATES.max(taste.len()));
    let candidates = first.into_iter().map(|id| (id, genres.remove(&id).unwrap_or_default())).collect();
    Read { taste, names, candidates }
}

/// The second try: the ids of the records, no genres, no taste; the list of records never played comes from them.
fn gather_plain(reader: &chilpa_api::Reader) -> Read {
    let mut ids = reader.snapshot(&Filter::default(), TrackOrder::Title).album_ids;
    ids.truncate(CANDIDATES);
    Read { taste: Vec::new(), names: Vec::new(), candidates: ids.into_iter().map(|id| (id, Vec::new())).collect() }
}

impl App {
    /// Puts another rule of who may be chosen into every list of Discover (the Ban Hammer, when it is here).
    pub fn set_discover_allow(&mut self, allow: Arc<dyn Allow + Send + Sync>) {
        self.discover.allow = allow;
        self.discover.day = None;
        self.discover.found.clear();
        self.discover.vetted = false;
        self.discover.unkept_at = None;
        self.discover.closed = false;
        self.discover.rest_until = None;
        self.discover_want(false);
        self.home.dirty = true;
    }

    /// The one place that says who may be in Discover: what Chilpa's blacklist hides (when it is switched on) and
    /// the rule the window was given with `set_discover_allow` (Ban Hammer). Asked when a list is made and
    /// again when one is read back from the cache, so a name put on the list since never appears.
    fn discover_rule(&mut self, names: &[&str]) -> Arc<dyn Allow + Send + Sync> {
        let on = serde_json::from_str::<serde_json::Value>(&self.api.blacklist_summary_json()).ok()
            .and_then(|v| v.get("enabled").and_then(serde_json::Value::as_bool)).unwrap_or(true);
        let mut hidden = HashSet::new();
        if on {
            for name in names.iter().copied().collect::<HashSet<_>>() {
                if self.api.blacklist_artist_blocked(name) {
                    hidden.insert(name.to_string());
                }
            }
        }
        Arc::new(Both(vec![Arc::new(Hidden(hidden)), Arc::clone(&self.discover.allow)]))
    }

    /// The library changed (music came, a folder was read): a rest after an earlier list, made from what there was, ends
    /// now, so the next visit of the home page makes the list from what is there (and does not wait out the rest).
    /// Only while there is no list: with one, a server that syncs all day would have it checked at every page of songs.
    pub(super) fn discover_library_changed(&mut self) {
        if !self.discover.found.is_empty() {
            return;
        }
        self.discover.rest_until = None;
        self.discover.failed = None;
        self.discover.again_after = !matches!(self.discover.phase, Phase::Idle);
    }

    /// Asks for the list of the day when the setting is on: from memory, then from the cache file, else a new one.
    /// One job at a time, and none sooner than `pace` after the last one ended (a play, a visit, a sync of the
    /// library ask all the same); the list that is there stays on the page meanwhile.
    pub(super) fn discover_want(&mut self, again: bool) {
        let blocks = self.api.blacklist_summary_json();
        if blocks != self.discover.block_seen {
            self.discover.block_seen = blocks;
            self.discover.rest_until = None;
            self.discover.settle = SETTLE_CHECKS;
        }
        if !self.config.home_discover || !matches!(self.discover.phase, Phase::Idle) || self.discover.check.is_some() || self.discover.dead || self.discover.failed.is_some_and(|at| at.elapsed().as_secs() < 60) {
            return;
        }
        if !self.discover.asked_read {
            self.discover.asked_read = true;
            self.discover.asked = asked_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| t.trim().parse::<u64>().ok()).map(|s| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s));
        }
        if !self.discover.showable() && self.discover.asked.is_none() {
            let now = std::time::SystemTime::now();
            self.discover.asked = Some(now);
            if let (Some(path), Ok(since)) = (asked_path(), now.duration_since(std::time::UNIX_EPOCH)) {
                let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
                let _ = std::fs::write(path, since.as_secs().to_string());
            }
        }
        let day = today();
        let rested = self.discover.rested();
        if !again && self.discover.day == Some(day) {
            if rested && !self.discover.found.is_empty() {
                self.discover_check();
            }
            return;
        }
        if !again && self.discover.day.is_none() && !self.discover.found.is_empty() && self.discover.unkept_at.is_some() {
            // A list made without a taste stays for the session; the first plays make it anew, not too often.
            if !rested {
                return;
            }
            let taste_now = !self.played_albums(1).is_empty();
            if !(taste_now && self.discover.unkept_at.is_some_and(|at| at.elapsed() >= self.discover.remake)) {
                self.discover_check();
                return;
            }
        } else if !again && self.discover_load(day) {
            self.discover.vetted = false;
            self.discover_check();
            return;
        } else if !again && !rested {
            return;
        }
        if self.discover.worker.is_none() {
            self.discover.worker = self.api.query_worker();
        }
        let taste: Vec<i64> = self.played_albums(TASTE);
        let (tell, job) = channel();
        let hang = self.discover.hang.clone();
        let sent = self.discover.worker.as_ref().is_some_and(|worker| {
            worker.submit_checked(move |reader| {
                for _ in 0..12000 {
                    if !hang.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                let _ = tell.send(reader.ok().map(|reader| gather(reader, taste)));
            })
        });
        if sent {
            self.discover.jobs += 1;
            self.discover.job_since = Some(std::time::Instant::now());
            self.discover.phase = Phase::Reading { day, job };
        } else {
            self.discover.worker = None;
        }
    }

    /// Asks the library which records of the list it still shows. Its listing leaves out what the blacklist hides
    /// by artist, album or genre, which a record asked for by its id does not; so the rule is Chilpa's own.
    fn discover_check(&mut self) {
        if self.discover.worker.is_none() {
            self.discover.worker = self.api.query_worker();
        }
        let wanted: HashSet<i64> = self.discover.found.iter().map(|f| f.album.id).collect();
        let (tell, answer) = channel();
        let sent = self.discover.worker.as_ref().is_some_and(|worker| {
            worker.submit_checked(move |reader| {
                if let Ok(reader) = reader {
                    let _ = tell.send(reader.snapshot(&Filter::default(), TrackOrder::Title).album_ids.into_iter().filter(|id| wanted.contains(id)).collect());
                }
            })
        });
        if sent {
            self.discover.jobs += 1;
            self.discover.job_since = Some(std::time::Instant::now());
            self.discover.check_blocks = self.discover.block_seen.clone();
            self.discover.check = Some(answer);
        } else {
            self.discover.worker = None;
        }
    }

    /// The ids of the records played last, newest first (Chilpa's own order "last played", records never played left out).
    fn played_albums(&mut self, limit: usize) -> Vec<i64> {
        self.api.albums_sorted(chilpa_api::AlbumSort::LastPlayed, limit, 0).into_iter().filter(|a| a.play_count > 0).map(|a| a.id).collect()
    }

    /// The records played lately, as many as the Recently played shelf can show and more.
    fn played_lately(&mut self) -> std::collections::HashSet<i64> {
        self.played_albums(LATELY).into_iter().collect()
    }

    /// The list of today from the cache file; false when there is none.
    fn discover_load(&mut self, day: i64) -> bool {
        let Some((saved, picks)) = cache_text().and_then(|text| read(&text)) else { return false };
        if saved != day {
            return false;
        }
        let ids: Vec<i64> = picks.iter().map(|(id, _)| *id).collect();
        let mut albums: HashMap<i64, Album> = self.api.albums_by_ids(&ids).into_iter().map(|a| (a.id, a)).collect();
        let lately = self.played_lately();
        albums.retain(|id, _| !lately.contains(id));
        let artists: Vec<String> = albums.values().map(|a| a.artist.clone()).collect();
        let allow = self.discover_rule(&artists.iter().map(String::as_str).collect::<Vec<_>>());
        let found = picks.into_iter().filter_map(|(id, reason)| albums.remove(&id).map(|album| Found { album, reason }))
            .filter(|f| allow.may_be_chosen(f.album.id, &[f.album.artist.as_str()])).collect();
        self.discover.day = Some(day);
        self.discover.found = found;
        self.home.dirty = true;
        true
    }

    /// Takes the library's answers and moves a list that is being made one step on; true when the page has something new.
    pub(super) fn discover_tick(&mut self) -> bool {
        let mut new = false;
        if let Some(answer) = self.discover.check.take() {
            match answer.try_recv() {
                Ok(visible) => {
                    let first = !self.discover.vetted;
                    self.discover.vetted = true;
                    self.discover.rest();
                    if first || visible != self.discover.visible {
                        self.discover.visible = visible;
                        self.home.dirty = true;
                        new = true;
                    }
                    if self.discover.settle > 0 {
                        self.discover.settle -= 1;
                        self.discover.settle_at = Some(std::time::Instant::now() + SETTLE_EVERY);
                    }
                    // The blacklist changed while the question was on its way: ask again at once.
                    if self.discover.block_seen != self.discover.check_blocks || std::mem::take(&mut self.discover.recheck) {
                        self.discover.rest_until = None;
                        self.discover_want(false);
                    }
                }
                Err(TryRecvError::Empty) => self.discover.check = Some(answer),
                // A library that could not be read: the next visit, after the rest, asks again.
                Err(TryRecvError::Disconnected) => self.discover.rest(),
            }
        }
        // A change of Chilpa's blacklist (by this window or another) is looked for every two seconds while a list is
        // on the page; it ends the rest, so a record just blocked leaves the shelf at once.
        if self.config.home_discover && !self.discover.found.is_empty() && self.discover.block_looked.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(2)) {
            self.discover.block_looked = Some(std::time::Instant::now());
            if !self.discover.block_seen.is_empty() && self.api.blacklist_summary_json() != self.discover.block_seen {
                self.discover_want(false);
            }
        }
        // The library may have been read before the change of the blacklist was written there: a few more questions.
        if self.discover.settle_at.is_some_and(|at| at <= std::time::Instant::now()) && !self.discover.busy() {
            self.discover.settle_at = None;
            self.discover.rest_until = None;
            self.discover_want(false);
        }
        if self.discover.busy() && self.discover.job_since.is_some_and(|at| at.elapsed() >= self.discover.limit) {
            self.discover_give_up();
            new = true;
        }
        let stepped = self.discover_step();
        // The place of the shelf does not stand there for ever: after a few seconds without a list it says so, in
        // the same row (nothing moves), and it is taken away when the work ends with nothing to show. Only when
        // there is no list; the time runs from the first request, over restarts.
        if self.discover.showable() && self.discover.asked.take().is_some() {
            if let Some(path) = asked_path() {
                let _ = std::fs::remove_file(path);
            }
        }
        let waiting = self.discover.waiting_row();
        let late = waiting && self.discover.asked.is_some_and(|at| at.elapsed().is_ok_and(|e| e >= WAITS_FOR_LIST));
        if waiting != self.discover.row_shown || late != self.discover.late {
            self.discover.row_shown = waiting;
            self.discover.late = late;
            self.home.dirty = true;
            new = true;
        }
        stepped || new
    }

    /// A job took longer than `limit`: it is dropped (its answer, if it ever comes, is not read) and the query thread
    /// is started anew, so the next job does not wait behind it. A list that was being made gets a second try, a job
    /// on the new thread that reads only the ids (never on the window's own loop); when that is late as well, or
    /// when this is the third give-up in a row, Discover is closed for the session (the list on the page stays, if
    /// there is one). One line in the log says what happened.
    fn discover_give_up(&mut self) {
        let making = !matches!(self.discover.phase, Phase::Idle);
        let waited = self.discover.job_since.map_or(0, |at| at.elapsed().as_secs());
        let second = std::mem::take(&mut self.discover.fallback);
        self.discover.phase = Phase::Idle;
        self.discover.check = None;
        self.discover.job_since = None;
        self.discover.worker = None;
        self.discover.giveups += 1;
        self.discover.rest();
        if second || self.discover.giveups >= MOST_GIVE_UPS {
            eprintln!("chiltuipa: Discover gave up after {waited} s, {} time(s) in a row: closed for this session (:discover again tries anew)", self.discover.giveups);
            self.discover.dead = true;
            self.discover.closed = self.discover.found.is_empty();
            return;
        }
        if !making || !self.config.home_discover {
            eprintln!("chiltuipa: Discover gave up a check of the list after {waited} s (the library did not answer)");
            return;
        }
        eprintln!("chiltuipa: Discover gave up the making of the list after {waited} s (the library did not answer); trying the records never played");
        self.discover.worker = self.api.query_worker();
        let (tell, job) = channel();
        let hang = self.discover.hang.clone();
        let sent = self.discover.worker.as_ref().is_some_and(|worker| {
            worker.submit_checked(move |reader| {
                for _ in 0..12000 {
                    if !hang.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                let _ = tell.send(reader.ok().map(gather_plain));
            })
        });
        if sent {
            self.discover.jobs += 1;
            self.discover.fallback = true;
            self.discover.job_since = Some(std::time::Instant::now());
            self.discover.phase = Phase::Reading { day: today(), job };
        } else {
            self.discover.worker = None;
            self.discover.dead = true;
            self.discover.closed = self.discover.found.is_empty();
        }
    }

    /// For tests: programs made from now on have Discover held (or not) before its first job is sent.
    #[doc(hidden)]
    pub fn discover_hold_from_start(on: bool) {
        HELD_FROM_START.store(on, std::sync::atomic::Ordering::SeqCst);
    }

    /// For tests: every job of Discover sleeps instead of reading.
    #[doc(hidden)]
    pub fn discover_hang(&mut self) {
        self.discover.hang.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// For tests: lets the jobs held by `discover_hang` go on.
    #[doc(hidden)]
    pub fn discover_release(&mut self) {
        self.discover.hang.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// For tests: the time a job may take before it is given up.
    #[doc(hidden)]
    pub fn discover_limit(&mut self, limit: std::time::Duration) {
        self.discover.limit = limit;
    }

    /// Moves a list that is being made one step on.
    fn discover_step(&mut self) -> bool {
        match std::mem::replace(&mut self.discover.phase, Phase::Idle) {
            Phase::Idle => false,
            Phase::Reading { day, job } => match job.try_recv() {
                Ok(Some(read)) => {
                    self.discover.phase = Phase::Fetching { day, read, at: 0, records: Vec::new() };
                    false
                }
                Err(TryRecvError::Empty) => {
                    self.discover.phase = Phase::Reading { day, job };
                    false
                }
                // A library that could not be read: no list today; the next visit asks again.
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    self.discover.failed = Some(std::time::Instant::now());
                    self.discover.rest();
                    false
                }
            },
            Phase::Fetching { day, read, at, mut records } => {
                let end = (at + CHUNK).min(read.candidates.len());
                let wanted: Vec<i64> = read.candidates[at..end].iter().map(|(id, _)| *id).collect();
                let mut albums: HashMap<i64, Album> = self.api.albums_by_ids(&wanted).into_iter().map(|a| (a.id, a)).collect();
                for (id, genres) in &read.candidates[at..end] {
                    if let Some(album) = albums.remove(id) {
                        let record = Record {
                            id: album.id,
                            title: album.title.clone(),
                            artist: album.artist.clone(),
                            genres: genres.iter().filter_map(|n| read.names.get(usize::from(*n)).cloned()).collect(),
                            year: album.year,
                            plays: u32::try_from(album.play_count).unwrap_or(u32::MAX),
                            last_played_day: None,
                        };
                        records.push((record, album));
                    }
                }
                if end < read.candidates.len() {
                    self.discover.phase = Phase::Fetching { day, read, at: end, records };
                    return false;
                }
                self.discover_finish(day, &read.taste, records);
                true
            }
        }
    }

    fn discover_finish(&mut self, day: i64, taste: &[i64], records: Vec<(Record, Album)>) {
        // Switched off while the list was being made: nothing is shown and nothing is kept.
        if !self.config.home_discover {
            return;
        }
        // A record played lately is never chosen (the last 100 played): left out here, except the taste's own, which
        // shape the list and are left out of it by `discover` itself.
        let lately = self.played_lately();
        let records: Vec<(Record, Album)> = records.into_iter().filter(|(record, _)| !lately.contains(&record.id) || taste.contains(&record.id)).collect();
        let plain_records: Vec<Record> = records.iter().map(|(record, _)| record.clone()).collect();
        let artists: Vec<&str> = plain_records.iter().map(|r| r.artist.as_str()).collect();
        let allow = self.discover_rule(&artists);
        let picks = discover(&plain_records, taste, day, LIMIT, allow.as_ref());
        let mut albums: HashMap<i64, Album> = records.into_iter().map(|(record, album)| (record.id, album)).collect();
        let saved: Vec<(i64, Reason)> = picks.iter().map(|p| (p.id, p.reason.clone())).collect();
        self.discover.found = picks.into_iter().filter_map(|p| albums.remove(&p.id).map(|album| Found { album, reason: p.reason })).collect();
        // Made from the library's own listing just now, so nothing in it is hidden; a check asked for the list before is void.
        self.discover.visible = saved.iter().map(|(id, _)| *id).collect();
        self.discover.check = None;
        self.discover.vetted = true;
        self.discover.rest();
        self.discover.giveups = 0;
        self.discover.fallback = false;
        self.discover.closed = saved.is_empty();
        self.discover.unkept_at = (taste.is_empty() && !saved.is_empty()).then(std::time::Instant::now);
        // A list made from nothing (an empty library that is still being read) is not
        // kept for the day: the next visit makes it again, so the first day is not spent on an empty shelf.
        // A list made while nothing was played (no taste) is shown but not kept either: with the first play the
        // next visit makes it again with the reasons of the real taste, and that list is kept.
        if saved.is_empty() || taste.is_empty() {
            self.home.dirty = true;
            if saved.is_empty() && std::mem::take(&mut self.discover.again_after) {
                self.discover_want(true);
            }
            return;
        }
        self.discover.day = Some(day);
        cache_write(day, &saved);
        self.home.dirty = true;
    }

    /// Chilpa's blacklist changed: the rest ends, so a record just blocked leaves the shelf now.
    pub(super) fn discover_blocks_changed(&mut self) {
        self.discover.rest_until = None;
        self.discover.recheck = self.discover.check.is_some();
        self.discover_want(false);
    }

    /// For tests: a list that is being read and never answers, asked for `seconds` ago (`0` ends it).
    #[doc(hidden)]
    pub fn discover_stall(&mut self, seconds: u64) {
        self.discover.asked_read = true;
        if seconds == 0 {
            self.discover.phase = Phase::Idle;
            self.discover.asked = None;
        } else {
            let (_keep, job) = std::sync::mpsc::channel();
            std::mem::forget(_keep);
            self.discover.phase = Phase::Reading { day: 0, job };
            self.discover.job_since = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(seconds));
            self.discover.asked = std::time::SystemTime::now().checked_sub(std::time::Duration::from_secs(seconds));
        }
        self.discover.late = false;
        self.discover.closed = false;
        self.discover.vetted = false;
        self.discover.found.clear();
        self.home.dirty = true;
    }

    /// For tests: the rests between two jobs of Discover (a check or a making), and between two lists made
    /// without a taste; the program's own are a minute and three minutes.
    #[doc(hidden)]
    pub fn discover_pace(&mut self, rest: std::time::Duration, remake: std::time::Duration) {
        self.discover.pace = rest;
        self.discover.remake = remake;
        self.discover.rest_until = None;
    }

    /// For tests: how many jobs Discover has given to the query thread.
    #[doc(hidden)]
    pub fn discover_jobs(&self) -> u32 {
        self.discover.jobs
    }

    /// The rows of the shelf under its heading; none when there is no list.
    pub(super) fn discover_items(&mut self) -> Vec<Item> {
        if !self.config.home_discover {
            return Vec::new();
        }
        // The place is kept from the first frame, at its final height, while the list is made or checked: when it
        // arrives nothing moves, and the cursor, a key or a click stays on what the listener saw. Lines (the screen
        // reader mode) have no place to keep, and nothing is put into what is being read.
        self.discover.row_shown = self.discover.waiting_row();
        if self.discover.row_shown && !self.reader.on {
            return vec![Item::Heading(crate::lang::t("Discover")), Item::Waiting(if self.discover.late { crate::lang::t("Nothing for Discover yet; it comes by itself") } else { crate::lang::t("Building Discover from your library") })];
        }
        if !self.discover.showable() {
            return Vec::new();
        }
        // A record played lately is never here, whatever list it was in when it was played.
        let lately = self.played_lately();
        let rows: Vec<Item> = self.discover.found.iter().filter(|f| self.discover.visible.contains(&f.album.id) && !lately.contains(&f.album.id)).map(|f| Item::Found { album: f.album.clone(), why: say(&f.reason) }).collect();
        if rows.is_empty() {
            return Vec::new();
        }
        std::iter::once(Item::Heading(crate::lang::t("Discover"))).chain(rows).collect()
    }

    /// `:discover on | off | again`.
    pub(super) fn discover_command(&mut self, rest: &str) -> Result<(), String> {
        match rest {
            "on" | "off" => {
                self.config.home_discover = rest == "on";
                if rest == "on" {
                    self.discover_want(false);
                }
                self.home.dirty = true;
                self.config.save()
            }
            "again" => {
                if !self.config.home_discover {
                    return Err(self.api.t("Discover is off; type :discover on first"));
                }
                if self.discover.busy() {
                    self.notice = self.api.t("Making another list for Discover");
                    return Ok(());
                }
                // The list on the page stays until the new one is ready.
                self.discover.day = None;
                self.discover.dead = false;
                self.discover.giveups = 0;
                self.discover.failed = None;
                self.discover.unkept_at = None;
                self.discover.closed = false;
                self.discover_want(true);
                self.notice = self.api.t("Making another list for Discover");
                Ok(())
            }
            _ => Err(self.api.t("Use :discover on, :discover off or :discover again")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_written_and_read_back_whatever_the_reason() {
        let picks = vec![
            (3, Reason::LikeRecord { title: "Fugue Album 9".into() }),
            (4, Reason::SameGenre { genre: "Garage".into() }),
            (5, Reason::SameDecade { decade: 1990 }),
            (6, Reason::SameArtistNew { artist: "A\tB\nC".into() }),
            (7, Reason::NotPlayedYet),
        ];
        let (day, back) = read(&write(20_000, &picks)).unwrap();
        assert_eq!(day, 20_000);
        assert_eq!(back.len(), 5);
        assert_eq!(back[0], picks[0]);
        assert_eq!(back[3].1, Reason::SameArtistNew { artist: "A B C".into() }, "a tab or a line break cannot split a line");
        assert_eq!(back[4], picks[4]);
    }

    #[test]
    fn a_broken_or_foreign_file_is_no_list() {
        for text in ["", "other\n1\n", "chiltuipa discover 1\nx\n", "chiltuipa discover 1\n5\n1\tnonsense\tx\n", "chiltuipa discover 1\n5\nx\tnew\t\n"] {
            assert!(read(text).is_none(), "{text:?}");
        }
        assert_eq!(read("chiltuipa discover 1\n5\n").map(|l| l.1.len()), Some(0));
    }

    #[test]
    fn the_reasons_are_said_in_words() {
        assert_eq!(say(&Reason::LikeRecord { title: "Fugue Album 9".into() }), "Like Fugue Album 9");
        assert_eq!(say(&Reason::SameGenre { genre: "Garage".into() }), "Same genre: Garage");
        assert_eq!(say(&Reason::SameDecade { decade: 1990 }), "Same decade: the 1990s");
        assert_eq!(say(&Reason::SameArtistNew { artist: "Kinks".into() }), "More by Kinks");
        assert_eq!(say(&Reason::NotPlayedYet), "Not played yet");
    }
}
