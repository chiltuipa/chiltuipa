//! Handling a music server that is slow, syncing, or away (#294, #206, #207, #296).
//!
//! Pure helpers and a small state machine shared by the window (`app/tick.rs`)
//! and the headless background player (`player/engine.rs`):
//! - Names the server when Chilpa skips unavailable tracks from it (#206).
//! - Turns a string of consecutive failures on the same server into a waiting
//!   state instead of burning through the rest of the queue, while letting
//!   tracks from local folders or other servers keep playing (#294).
//! - Probes the server off-thread with bounded backoff and signals when to
//!   resume playback automatically (#294).
//! - Formats a plain progress sentence while Chilpa reads a server's catalogue (#296).
//!
//! Only the server's display name is ever put into user-facing text. Its
//! address is used for the TCP reachability check and goes nowhere else.

use crate::reach;
use chilpa_api::ServerRow;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// First wait between reachability checks while a server is away.
pub const PROBE_FIRST: Duration = Duration::from_secs(2);
/// Upper bound on the wait between reachability checks.
pub const PROBE_MAX: Duration = Duration::from_secs(10);
/// How many consecutive failures from the same server trigger waiting.
pub const FAIL_THRESHOLD: usize = 2;

/// What a tick of [`ServerWatch`] asks the caller to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// The server is away and no other playable source follows; wait here and show this notice.
    Wait { notice: String },
    /// The server answers again; resume the saved track (or queue index) if playback was active.
    Resume { path: String, index: usize, was_playing: bool, notice: String },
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
    resume_index: usize,
    was_playing: bool,
    backoff: Duration,
    next_probe: Instant,
    probe: Option<Receiver<bool>>,
}

/// Tracks repeated failures on a server and probes it in the background until it returns.
#[derive(Default)]
pub struct ServerWatch {
    streak: Option<(String, String, usize)>,
    last_error: String,
    waiting: Option<Waiting>,
}

/// Extracts the skipped track count from Chilpa's `"Skipped N unavailable track(s)"` error.
pub fn parse_skipped_unavailable(error: &str) -> Option<usize> {
    let rest = error.trim().strip_prefix("Skipped ")?;
    let (num, tail) = rest.split_once(' ')?;
    let count: usize = num.parse().ok().filter(|&n| n > 0)?;
    if tail == "unavailable track" || tail == "unavailable tracks" {
        Some(count)
    } else {
        None
    }
}

/// The unique enabled server matching a track's `remote:<provider>/...` path.
pub fn server_of_path(path: &str, servers: &[ServerRow]) -> Option<ServerRow> {
    let (provider, _) = reach::provider_of(path)?;
    let matching: Vec<&ServerRow> = servers.iter().filter(|s| s.enabled && s.provider == provider).collect();
    // Two enabled servers of the same provider cannot be told apart from the path alone.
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
/// Returns empty when no server is syncing.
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

/// True when `paths[from..]` contains any track that does not belong to `provider`.
pub fn queue_has_other_source(paths: &[String], from: usize, provider: &str) -> bool {
    paths.iter().skip(from).any(|p| !p.is_empty() && reach::provider_of(p).is_none_or(|(prov, _)| prov != provider))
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
    /// True while waiting for a server to return.
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// The current waiting notice, if any.
    pub fn notice(&self) -> Option<String> {
        self.waiting.as_ref().map(|w| waiting_notice(&w.name))
    }

    /// Cancels waiting and resets the failure streak (for example on manual stop or new play).
    pub fn clear(&mut self) {
        self.streak = None;
        self.waiting = None;
        self.last_error.clear();
    }

    /// Feeds the latest playback state and checks any in-flight reachability probe.
    ///
    /// When `error` is a new skipped-unavailable notice on a remote server and no
    /// tracks from other sources follow in `queue_paths[resume_index..]`, repeated
    /// failures (or a multi-track skip) put the watcher into waiting mode.
    #[allow(clippy::too_many_arguments)]
    pub fn observe(
        &mut self,
        now: Instant,
        error: &str,
        remote_path: &str,
        queue_paths: &[String],
        resume_index: usize,
        was_playing: bool,
        servers: &[ServerRow],
    ) -> Action {
        if let Some(action) = self.poll_waiting(now) {
            return action;
        }
        if error.is_empty() {
            self.last_error.clear();
            return Action::None;
        }
        if error == self.last_error {
            return Action::None;
        }
        self.last_error = error.to_string();
        let Some(skipped) = parse_skipped_unavailable(error) else {
            return Action::None;
        };
        let Some(server) = server_of_path(remote_path, servers) else {
            return Action::None;
        };
        let count = match &mut self.streak {
            Some((prov, name, c)) if prov == &server.provider && name == &server.name => {
                *c = c.saturating_add(skipped);
                *c
            }
            _ => {
                self.streak = Some((server.provider.clone(), server.name.clone(), skipped));
                skipped
            }
        };
        // If tracks from local folders or another server follow in the queue, let playback go on with those.
        if queue_has_other_source(queue_paths, resume_index, &server.provider) {
            return Action::None;
        }
        if count < FAIL_THRESHOLD {
            return Action::None;
        }
        self.begin_waiting(now, server, remote_path.to_string(), resume_index, was_playing)
    }

    fn begin_waiting(
        &mut self,
        now: Instant,
        server: ServerRow,
        resume_path: String,
        resume_index: usize,
        was_playing: bool,
    ) -> Action {
        let notice = waiting_notice(&server.name);
        let probe = spawn_probe(&server.address);
        self.waiting = Some(Waiting {
            name: server.name,
            address: server.address,
            resume_path,
            resume_index,
            was_playing,
            backoff: PROBE_FIRST,
            next_probe: now + PROBE_FIRST,
            probe,
        });
        Action::Wait { notice }
    }

    fn poll_waiting(&mut self, now: Instant) -> Option<Action> {
        let w = self.waiting.as_mut()?;
        if let Some(rx) = w.probe.take() {
            match rx.try_recv() {
                Ok(true) => {
                    let done = self.waiting.take()?;
                    self.streak = None;
                    self.last_error.clear();
                    return Some(Action::Resume {
                        path: done.resume_path,
                        index: done.resume_index,
                        was_playing: done.was_playing,
                        notice: resumed_notice(&done.name),
                    });
                }
                Ok(false) | Err(TryRecvError::Disconnected) => {
                    w.backoff = (w.backoff * 2).min(PROBE_MAX);
                    w.next_probe = now + w.backoff;
                }
                Err(TryRecvError::Empty) => {
                    w.probe = Some(rx);
                }
            }
        } else if now >= w.next_probe {
            w.probe = spawn_probe(&w.address);
            w.next_probe = now + w.backoff;
        }
        Some(Action::None)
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

    #[test]
    fn queue_with_other_sources_does_not_wait() {
        let queue = vec![
            "remote:subsonic/abc/1".to_string(),
            "/music/local.flac".to_string(),
        ];
        assert!(queue_has_other_source(&queue, 1, "subsonic"));
        let only_server = vec![
            "remote:subsonic/abc/1".to_string(),
            "remote:subsonic/abc/2".to_string(),
        ];
        assert!(!queue_has_other_source(&only_server, 1, "subsonic"));

        let mut watch = ServerWatch::default();
        let servers = vec![server("Home", "subsonic", "http://127.0.0.1:9", false, "")];
        let act = watch.observe(Instant::now(), "Skipped 3 unavailable tracks", &queue[0], &queue, 1, true, &servers);
        assert_eq!(act, Action::None);
        assert!(!watch.is_waiting());
    }

    #[test]
    fn waits_after_consecutive_failures_and_resumes_when_server_returns() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let addr = format!("http://127.0.0.1:{port}");
        let servers = vec![server("Home", "subsonic", &addr, false, "")];
        let queue = vec![
            "remote:subsonic/abc/1".to_string(),
            "remote:subsonic/abc/2".to_string(),
        ];
        let mut watch = ServerWatch::default();
        let now = Instant::now();
        let act = watch.observe(now, "Skipped 2 unavailable tracks", &queue[1], &queue, 1, true, &servers);
        assert_eq!(act, Action::Wait { notice: "The server Home does not answer. Waiting…".into() });
        assert!(watch.is_waiting());

        let start = Instant::now();
        let mut resumed = None;
        while start.elapsed() < Duration::from_secs(5) {
            if let Action::Resume { path, index, was_playing, notice } =
                watch.observe(Instant::now(), "", "", &queue, 1, true, &servers)
            {
                resumed = Some((path, index, was_playing, notice));
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            resumed,
            Some((
                "remote:subsonic/abc/2".into(),
                1,
                true,
                "The server Home is back. Playing again.".into()
            ))
        );
        assert!(!watch.is_waiting());
    }
}
