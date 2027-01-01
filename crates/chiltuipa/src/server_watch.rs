//! Handling a music server that is slow, syncing, or away (#294, #206, #207, #296).
//!
//! Pure helpers and a small state machine shared by the window (`app/tick.rs`)
//! and the headless background player (`player/engine.rs`):
//! - Names the server when Chilpa skips unavailable tracks from it (#206).
//! - When playback came to its end because the last songs of the queue all failed on
//!   one server, waits for that server instead of leaving silence (#294). Music that
//!   still plays, a pause and a stop by the listener never start a wait.
//! - Probes the server off-thread with bounded backoff and signals when to
//!   resume with the first song that was passed over (#294).
//! - Formats a plain progress sentence while Chilpa reads a server's catalogue (#296).
//!
//! Only the server's display name is ever put into user-facing text. Its
//! address is used for the TCP reachability check and goes nowhere else.

use crate::reach;
use chilpa_api::{Chilpa, ServerRow, TrackEntry};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// First wait between reachability checks while a server is away.
pub const PROBE_FIRST: Duration = Duration::from_secs(2);
/// Upper bound on the wait between reachability checks.
pub const PROBE_MAX: Duration = Duration::from_secs(10);
/// How many songs of the same server must have failed at the end of the queue before it is waited for.
pub const FAIL_THRESHOLD: usize = 2;

/// What a tick of [`ServerWatch`] asks the caller to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// The server is away and nothing else is left to play; wait here and show this notice.
    Wait { notice: String },
    /// The server answers again; play the queue on from this song, the first one that was passed over.
    Resume { path: String, notice: String },
}

/// The songs of one server that failed at the end of the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    /// The first of them, which was next when the server went away.
    pub path: String,
    pub count: usize,
}

/// Maximum length of a sanitized server display name in notices.
const MAX_SERVER_NAME: usize = 80;
/// Maximum length of a sanitized server sync state string in notices.
const MAX_SERVER_STATE: usize = 160;

fn clean_name(name: &str) -> String {
    chilpa_chiltuipa_open::plain(name, MAX_SERVER_NAME)
}

fn clean_state(state: &str) -> String {
    chilpa_chiltuipa_open::plain(state, MAX_SERVER_STATE)
}

/// Active wait state for one unreachable server.
struct Waiting {
    name: String,
    address: String,
    resume_path: String,
    /// Nothing is said yet: the same songs failed after the server had answered, so it is asked first.
    quiet: bool,
    backoff: Duration,
    next_probe: Instant,
    probe: Option<Receiver<bool>>,
}

/// Looks at the end of playback and probes a server that went away until it returns.
#[derive(Default)]
pub struct ServerWatch {
    /// The notice playback stands still with, once it was looked at: each is handled once.
    seen: Option<String>,
    waiting: Option<Waiting>,
    /// The song the music was last started again with.
    tried: Option<String>,
    /// Chilpa's notice, the song and the number of servers it was put into words for, and the words: the library is
    /// asked once and not at every look.
    named: Option<(String, String, usize, String)>,
}

/// The number of tracks in Chilpa's "Skipped N unavailable track(s)" notice, in the language Chilpa says it in.
pub fn parse_skipped_unavailable(error: &str) -> Option<usize> {
    let error = error.trim();
    let digits: String = error.chars().filter(char::is_ascii_digit).collect();
    let count: usize = digits.parse().ok().filter(|&n| n > 0)?;
    let number = count.to_string();
    let said = chilpa_i18n::tf("Skipped {} unavailable track", "Skipped {} unavailable tracks", count as i64, &[&number]);
    let english = format!("Skipped {number} unavailable track{}", if count == 1 { "" } else { "s" });
    (error == said || error == english).then_some(count)
}

/// Whether nothing plays, is paused or is on its way because the queue ran out. A stop by the listener, or a
/// "stop after this song", keeps the song in view and is not this.
pub fn stands_still(api: &Chilpa) -> bool {
    let now = api.now_playing();
    !now.playing && !now.paused && !now.loading && now.path.is_empty() && api.cast_destination().is_none()
}

/// What failed at the end of the queue, from its songs in playing order with whether each can be played: the songs
/// after the last one that can, of the first server among them.
pub fn failed_end(songs: &[(String, bool)]) -> Option<Failed> {
    let from = songs.iter().rposition(|(_, available)| *available).map_or(0, |at| at + 1);
    let mut of_servers = songs[from..].iter().filter_map(|(path, _)| Some((path, reach::provider_of(path)?)));
    let (path, server) = of_servers.next()?;
    Some(Failed { path: path.clone(), count: 1 + of_servers.filter(|(_, other)| *other == server).count() })
}

/// The songs of the active queue from the place it stands at, with whether this run could play them, and their keys.
fn queue_from_here(api: &mut Chilpa) -> Vec<((String, bool), String)> {
    let (rows, keys) = api.listen_rows(0, "", false);
    rows.into_iter()
        .zip(keys)
        .filter_map(|(row, key)| match row {
            TrackEntry::Track(track) => Some(((track.path, track.available), key)),
            _ => None,
        })
        .collect()
}

/// What failed at the end of the active queue, and the servers it can be from.
pub fn look_at_end(api: &mut Chilpa) -> (Option<Failed>, Vec<ServerRow>) {
    let songs: Vec<(String, bool)> = queue_from_here(api).into_iter().map(|(song, _)| song).collect();
    let (failed, servers) = (failed_end(&songs), api.servers());
    let servers = match &failed {
        Some(failed) => servers_of_song(api, &failed.path, servers),
        None => servers,
    };
    (failed, servers)
}

/// `servers`, or the song's own alone when several of its kind are enabled and its record in the library names it (#304).
pub fn servers_of_song(api: &mut Chilpa, path: &str, servers: Vec<ServerRow>) -> Vec<ServerRow> {
    let Some((provider, _)) = reach::provider_of(path) else { return servers };
    if servers.iter().filter(|s| s.enabled && s.provider == provider).count() < 2 {
        return servers;
    }
    match own_server(api, path, &servers) {
        Some(server) => vec![server],
        None => servers,
    }
}

fn own_server(api: &mut Chilpa, path: &str, servers: &[ServerRow]) -> Option<ServerRow> {
    let id = api.reader()?.catalog_facts(&[path.to_string()])?.into_keys().find(|id| *id != 0)?;
    let album = api.track_rows(&[id]).into_iter().flatten().next()?.album_id;
    let source = source_of_song(api, album, path)?;
    let (provider, _) = reach::provider_of(path)?;
    let mut named = servers.iter().filter(|s| s.enabled && s.provider == provider && s.name == source.label);
    named.next().filter(|_| named.next().is_none()).cloned()
}

/// The source of the record `album` that the song's address names: both carry the same key. A record that several
/// servers have lists each of them.
pub fn source_of_song(api: &mut Chilpa, album: i64, path: &str) -> Option<chilpa_api::AlbumSource> {
    let (provider, instance) = reach::provider_of(path).filter(|_| album > 0)?;
    let key = format!("{provider}:{instance}");
    api.album_sources(album).into_iter().find(|s| !s.local && s.key == key)
}

/// The row of the song `path` that was passed over in the active queue, for the caller to play the queue on from; none
/// when it is no longer there. Nothing is started here (`tests/one_way_in.rs`).
pub fn passed_over(api: &mut Chilpa, path: &str) -> Option<String> {
    queue_from_here(api).into_iter().find(|((song, available), _)| !available && song == path).map(|(_, key)| key)
}

/// The unique enabled server matching a track's `remote:<provider>/...` path.
pub fn server_of_path(path: &str, servers: &[ServerRow]) -> Option<ServerRow> {
    let (provider, _) = reach::provider_of(path)?;
    let matching: Vec<&ServerRow> = servers.iter().filter(|s| s.enabled && s.provider == provider).collect();
    // Two enabled servers of the same provider cannot be told apart from the path alone (`servers_of_song` can).
    let [server] = matching.as_slice() else { return None };
    Some((*server).clone())
}

/// Display name of the unique enabled server matching `path`.
pub fn server_name_of(path: &str, servers: &[ServerRow]) -> Option<String> {
    server_of_path(path, servers).map(|s| s.name)
}

/// Names the server when Chilpa skips unavailable remote track(s) (#206).
/// Preserves `"unavailable track"` in the message and leaves non-remote or ambiguous errors unchanged.
pub fn name_skipped_server(error: &str, path: &str, servers: &[ServerRow]) -> String {
    let Some(count) = parse_skipped_unavailable(error) else {
        return error.to_string();
    };
    let Some(raw_name) = server_name_of(path, servers) else {
        return error.to_string();
    };
    let name = clean_name(&raw_name);
    if count == 1 {
        chilpa_i18n::t_args("{} does not accept a connection (skipped 1 unavailable track)", &[&name])
    } else {
        chilpa_i18n::t_args("{} does not accept a connection (skipped {} unavailable tracks)", &[&name, &count.to_string()])
    }
}

/// Status sentence shown while waiting for an unreachable server (#294).
pub fn waiting_notice(name: &str) -> String {
    let name = clean_name(name);
    chilpa_i18n::t_args("The server {} does not answer. Waiting…", &[&name])
}

/// Notice shown when a server answers again and playback resumes (#294).
pub fn resumed_notice(name: &str) -> String {
    let name = clean_name(name);
    chilpa_i18n::t_args("The server {} is back. Playing again.", &[&name])
}

/// Plain progress sentence while a server's catalogue is being read (#296).
/// Returns empty when no server is syncing. `background`: the reading goes on when this window is closed with `:q`.
pub fn sync_progress_line(servers: &[ServerRow], background: bool) -> String {
    let Some(server) = servers.iter().find(|s| s.enabled && s.syncing) else {
        return String::new();
    };
    let name = clean_name(&server.name);
    let state = clean_state(server.state.trim());
    if state.is_empty() {
        if background {
            chilpa_i18n::t_args("Reading the library of {}", &[&name])
        } else {
            chilpa_i18n::t_args("Reading the library of {} (starts over if closed)", &[&name])
        }
    } else if background {
        chilpa_i18n::t_args("Reading the library of {}: {}", &[&name, &state])
    } else {
        chilpa_i18n::t_args("Reading the library of {}: {} (starts over if closed)", &[&name, &state])
    }
}

fn spawn_probe(address: &str) -> Option<Receiver<bool>> {
    let (host, port) = reach::host_port(address)?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(reach::answers(&host, port, reach::WAIT));
    });
    Some(rx)
}

impl ServerWatch {
    /// True while the music waits for a server and says so.
    pub fn is_waiting(&self) -> bool {
        self.waiting.as_ref().is_some_and(|w| !w.quiet)
    }

    /// The current waiting notice, if any.
    pub fn notice(&self) -> Option<String> {
        self.waiting.as_ref().filter(|w| !w.quiet).map(|w| waiting_notice(&w.name))
    }

    /// [`name_skipped_server`] for the song's own server, also where two of a kind are enabled.
    pub fn name_skipped(&mut self, api: &mut Chilpa, error: &str, path: &str, servers: Vec<ServerRow>) -> String {
        let count = servers.len();
        if let Some((.., said)) = self.named.as_ref().filter(|(e, p, n, _)| e == error && p == path && *n == count) {
            return said.clone();
        }
        let said = name_skipped_server(error, path, &servers_of_song(api, path, servers));
        self.named = Some((error.to_string(), path.to_string(), count, said.clone()));
        said
    }

    /// The listener paused or stopped: nothing starts by itself any more.
    pub fn cancel(&mut self) {
        self.waiting = None;
    }

    /// One look at playback. `still` is [`stands_still`], `error` Chilpa's own notice; `end` reads what failed at the
    /// end of the queue and the servers ([`look_at_end`]) and is only called for a notice that was not handled yet.
    ///
    /// While anything plays, is paused or is on its way there is no wait, and one that ran is over: Chilpa keeps its
    /// notice while later songs play. After the server answered, the same song is not started a second time as long
    /// as the server can be reached: then the song is gone and not the server.
    pub fn observe(&mut self, now: Instant, still: bool, error: &str, end: impl FnOnce() -> (Option<Failed>, Vec<ServerRow>)) -> Action {
        if !still {
            self.waiting = None;
            self.seen = None;
            return Action::None;
        }
        if self.waiting.is_some() {
            return self.poll_waiting(now);
        }
        if self.seen.as_deref() == Some(error) {
            return Action::None;
        }
        self.seen = Some(error.to_string());
        if parse_skipped_unavailable(error).is_none() {
            return Action::None;
        }
        let (failed, servers) = end();
        let Some(failed) = failed.filter(|f| f.count >= FAIL_THRESHOLD) else { return Action::None };
        let Some(server) = server_of_path(&failed.path, &servers) else { return Action::None };
        let quiet = self.tried.as_ref() == Some(&failed.path);
        let notice = waiting_notice(&server.name);
        self.waiting = Some(Waiting {
            probe: spawn_probe(&server.address),
            name: server.name,
            address: server.address,
            resume_path: failed.path,
            quiet,
            backoff: PROBE_FIRST,
            next_probe: now + PROBE_FIRST,
        });
        if quiet { Action::None } else { Action::Wait { notice } }
    }

    fn poll_waiting(&mut self, now: Instant) -> Action {
        let Some(w) = self.waiting.as_mut() else { return Action::None };
        let Some(probe) = w.probe.take() else {
            if now >= w.next_probe {
                w.probe = spawn_probe(&w.address);
                w.next_probe = now + w.backoff;
            }
            return Action::None;
        };
        match probe.try_recv() {
            Ok(true) => {
                let Some(done) = self.waiting.take() else { return Action::None };
                if done.quiet {
                    return Action::None;
                }
                self.tried = Some(done.resume_path.clone());
                Action::Resume { path: done.resume_path, notice: resumed_notice(&done.name) }
            }
            Ok(false) | Err(TryRecvError::Disconnected) => {
                w.backoff = (w.backoff * 2).min(PROBE_MAX);
                w.next_probe = now + w.backoff;
                // The server is away after all, and not the song alone.
                if std::mem::take(&mut w.quiet) { Action::Wait { notice: waiting_notice(&w.name) } } else { Action::None }
            }
            Err(TryRecvError::Empty) => {
                w.probe = Some(probe);
                Action::None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn server(name: &str, provider: &str, address: &str, syncing: bool, state: &str) -> ServerRow {
        ServerRow {
            id: 1,
            provider: provider.into(),
            name: name.into(),
            product: "Navidrome".into(),
            address: address.into(),
            icon: String::new(),
            reachable: true,
            enabled: true,
            syncing,
            tracks: 100,
            albums: 10,
            orphans: 0,
            state: state.into(),
            unencrypted: false,
        }
    }

    #[test]
    fn parses_chilpa_skipped_unavailable_messages() {
        assert_eq!(parse_skipped_unavailable("Skipped 1 unavailable track"), Some(1));
        assert_eq!(parse_skipped_unavailable("Skipped 3 unavailable tracks"), Some(3));
        assert_eq!(parse_skipped_unavailable("Skipped 0 unavailable tracks"), None);
        assert_eq!(parse_skipped_unavailable("Output device lost"), None);
        assert_eq!(parse_skipped_unavailable(""), None);
    }

    #[test]
    fn names_the_server_for_skipped_remote_tracks_without_leaking_address() {
        let servers = vec![server("Home Nas", "subsonic", "http://127.0.0.1:4533", false, "")];
        let one = name_skipped_server("Skipped 1 unavailable track", "remote:subsonic/abc/1", &servers);
        assert_eq!(one, "Home Nas does not accept a connection (skipped 1 unavailable track)");
        assert!(!one.contains("http") && !one.contains("127.0.0.1"));

        let many = name_skipped_server("Skipped 3 unavailable tracks", "remote:subsonic/abc/2", &servers);
        assert_eq!(many, "Home Nas does not accept a connection (skipped 3 unavailable tracks)");

        // Local file stays unchanged.
        assert_eq!(
            name_skipped_server("Skipped 1 unavailable track", "/music/song.flac", &servers),
            "Skipped 1 unavailable track"
        );
        // Two enabled servers of the same provider cannot be told apart.
        let two = vec![
            server("One", "subsonic", "http://127.0.0.1:1", false, ""),
            server("Two", "subsonic", "http://127.0.0.1:2", false, ""),
        ];
        assert_eq!(
            name_skipped_server("Skipped 1 unavailable track", "remote:subsonic/abc/1", &two),
            "Skipped 1 unavailable track"
        );
    }

    #[test]
    fn sync_progress_formats_foreground_and_background_lines() {
        let s = server("Home", "subsonic", "http://127.0.0.1:4533", true, "Syncing: 21620 tracks read in 5 min");
        let fg = sync_progress_line(std::slice::from_ref(&s), false);
        assert!(fg.contains("Reading the library of Home: Syncing: 21620 tracks read in 5 min"), "{fg}");
        assert!(fg.contains("starts over if closed"), "{fg}");
        let bg = sync_progress_line(std::slice::from_ref(&s), true);
        assert_eq!(bg, "Reading the library of Home: Syncing: 21620 tracks read in 5 min");
        assert!(sync_progress_line(&[server("Home", "subsonic", "http://127.0.0.1:4533", false, "")], false).is_empty());

        let dirty = server("Home\x1b[31m", "subsonic", "http://127.0.0.1:4533", true, "Syncing\x1b[2J: 10 tracks");
        let cleaned = sync_progress_line(std::slice::from_ref(&dirty), true);
        assert!(!cleaned.contains('\x1b'), "{cleaned:?}");
        assert!(!waiting_notice("Bad\x1b[31m").contains('\x1b'));
        assert!(!resumed_notice("Bad\x1b[31m").contains('\x1b'));
        let skipped = name_skipped_server("Skipped 1 unavailable track", "remote:subsonic/abc/1", &[dirty]);
        assert!(!skipped.contains('\x1b'), "{skipped:?}");
    }

    const SKIPPED: &str = "Skipped 2 unavailable tracks";

    fn songs(list: &[(&str, bool)]) -> Vec<(String, bool)> {
        list.iter().map(|(path, available)| (path.to_string(), *available)).collect()
    }

    /// A and then B and C of one server, which both failed.
    fn a_then_two_failed() -> Option<Failed> {
        failed_end(&songs(&[("remote:subsonic/abc/A", true), ("remote:subsonic/abc/B", false), ("remote:subsonic/abc/C", false)]))
    }

    /// Looks until the watch asks for something, or for `long`.
    fn look_for(watch: &mut ServerWatch, long: Duration) -> Action {
        let until = Instant::now() + long;
        while Instant::now() < until {
            let action = watch.observe(Instant::now(), true, SKIPPED, || panic!("one notice is handled once"));
            if action != Action::None {
                return action;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Action::None
    }

    #[test]
    fn what_failed_is_the_end_of_the_queue_and_begins_with_the_song_that_was_next() {
        assert_eq!(a_then_two_failed(), Some(Failed { path: "remote:subsonic/abc/B".into(), count: 2 }));
        // A song after them was played: the queue came to its end in order.
        assert_eq!(failed_end(&songs(&[("remote:subsonic/abc/B", false), ("remote:subsonic/abc/C", false), ("/music/d.flac", true)])), None);
        // A missing file is not a server's, and another server's songs are not counted with the first one's.
        assert_eq!(failed_end(&songs(&[("/music/gone.flac", false)])), None);
        assert_eq!(
            failed_end(&songs(&[("/music/gone.flac", false), ("remote:jellyfin/x/1", false), ("remote:subsonic/abc/C", false)])),
            Some(Failed { path: "remote:jellyfin/x/1".into(), count: 1 })
        );
        // Nor are those of another server of the same kind.
        assert_eq!(
            failed_end(&songs(&[("remote:subsonic/abc/B", false), ("remote:subsonic/def/C", false)])),
            Some(Failed { path: "remote:subsonic/abc/B".into(), count: 1 })
        );
        assert_eq!(failed_end(&[]), None);
    }

    #[test]
    fn nothing_waits_or_starts_while_later_songs_play_or_are_paused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let servers = vec![server("Home", "subsonic", &format!("http://{}", listener.local_addr().unwrap()), false, "")];
        let mut watch = ServerWatch::default();
        // Two were skipped, the third plays with the notice still up, then the listener pauses.
        for _ in 0..50 {
            assert_eq!(watch.observe(Instant::now(), false, SKIPPED, || panic!("nothing failed at the end")), Action::None);
            assert!(!watch.is_waiting());
        }
        assert!(listener.accept().is_err(), "the server was asked for no reason");
        // The third played to its end: that is the end of the queue, not a failure.
        assert_eq!(watch.observe(Instant::now(), true, SKIPPED, || (None, servers.clone())), Action::None);
        assert_eq!(look_for(&mut watch, Duration::from_millis(100)), Action::None);
        assert!(!watch.is_waiting());
    }

    #[test]
    fn a_wait_ends_when_the_listener_pauses_or_starts_something() {
        // Nobody listens on this port once the listener is gone.
        let address = format!("http://{}", TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap());
        let servers = vec![server("Home", "subsonic", &address, false, "")];
        let mut watch = ServerWatch::default();
        assert!(matches!(watch.observe(Instant::now(), true, SKIPPED, || (a_then_two_failed(), servers.clone())), Action::Wait { .. }));
        assert!(watch.is_waiting());
        watch.cancel();
        assert_eq!(look_for(&mut watch, Duration::from_millis(100)), Action::None, "the same notice began a second wait");
        // Something plays and the same songs fail again: that is a new notice.
        assert_eq!(watch.observe(Instant::now(), false, "", || panic!("music plays")), Action::None);
        assert!(matches!(watch.observe(Instant::now(), true, SKIPPED, || (a_then_two_failed(), servers.clone())), Action::Wait { .. }));
        assert_eq!(watch.observe(Instant::now(), false, SKIPPED, || panic!("music plays")), Action::None);
        assert!(!watch.is_waiting(), "a song that plays ends the wait");
    }

    #[test]
    fn resumes_at_the_first_skipped_song_and_not_again_when_the_songs_are_gone() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let servers = vec![server("Home", "subsonic", &format!("http://{}", listener.local_addr().unwrap()), false, "")];
        let mut watch = ServerWatch::default();
        let act = watch.observe(Instant::now(), true, SKIPPED, || (a_then_two_failed(), servers.clone()));
        assert_eq!(act, Action::Wait { notice: "The server Home does not answer. Waiting…".into() });
        assert_eq!(
            look_for(&mut watch, Duration::from_secs(5)),
            Action::Resume { path: "remote:subsonic/abc/B".into(), notice: "The server Home is back. Playing again.".into() }
        );
        // B and C are tried and fail again, and the server answers: they are gone, nothing starts a third time.
        assert_eq!(watch.observe(Instant::now(), false, "", || panic!("on its way")), Action::None);
        assert_eq!(watch.observe(Instant::now(), true, SKIPPED, || (a_then_two_failed(), servers.clone())), Action::None);
        assert!(watch.notice().is_none(), "nothing is said while the server is asked");
        assert_eq!(look_for(&mut watch, Duration::from_millis(500)), Action::None);
        // The server goes away for real: the same songs are waited for again.
        drop(listener);
        assert_eq!(watch.observe(Instant::now(), false, "", || panic!("on its way")), Action::None);
        assert_eq!(watch.observe(Instant::now(), true, SKIPPED, || (a_then_two_failed(), servers.clone())), Action::None);
        assert!(matches!(look_for(&mut watch, Duration::from_secs(5)), Action::Wait { .. }));
        assert!(watch.is_waiting());
    }
}
