//! Is a track's server answering right now? Asked when a track is played or
//! queued, because Chilpa checks its servers once a minute and so still says
//! "reachable" for a while after a server went away, and "unreachable" for a
//! while after it came back.
//!
//! The question is asked on a thread of its own, so keys stay live. Only the
//! server's display name, the label the user gave it, is ever shown. Its
//! address is used to connect and goes nowhere else.

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver};
use crate::app::{App, Item};
use chilpa_api::navigation::Route;
use std::time::{Duration, Instant};

/// How long a server gets to accept a connection.
pub const WAIT: Duration = Duration::from_millis(1500);

/// How long the whole question may take, name lookup included, before the answer is no.
pub const DEADLINE: Duration = Duration::from_secs(3);

/// The provider and instance of a track on a server (`remote:provider/instance/id`).
pub fn provider_of(path: &str) -> Option<(String, String)> {
    let rest = path.strip_prefix("remote:")?;
    let mut parts = rest.splitn(3, '/');
    let provider = parts.next().filter(|p| !p.is_empty())?;
    let instance = parts.next().filter(|p| !p.is_empty())?;
    parts.next().filter(|p| !p.is_empty())?;
    Some((provider.to_string(), instance.to_string()))
}

/// Host and port of a server's address, with the scheme's default port.
pub fn host_port(address: &str) -> Option<(String, u16)> {
    let (scheme, rest) = address.split_once("://").unwrap_or(("http", address));
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let default = if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 };
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let (host, tail) = inner.split_once(']')?;
        (host, tail.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(default))
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host, port.parse().ok()?)
    } else {
        (authority, default)
    };
    (!host.is_empty()).then(|| (host.to_string(), port))
}

/// True when something accepts a connection at `host:port` within `wait`.
pub fn answers(host: &str, port: u16, wait: Duration) -> bool {
    let Ok(found) = (host, port).to_socket_addrs() else { return false };
    found.into_iter().any(|addr| TcpStream::connect_timeout(&addr, wait).is_ok())
}

/// What a held action is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    Play,
    Queue,
    /// The playlist that is open or under the cursor, from its start.
    Playlist,
    /// The same playlist, at the end of the queue.
    QueuePlaylist,
}

/// The question to one server, and the action that waits for its answer.
pub struct Pending {
    name: String,
    again: Again,
    route: Route,
    cursor: usize,
    paths: Vec<String>,
    started: Instant,
    answer: Receiver<bool>,
}

/// The state of the gate: one field of the app.
#[derive(Default)]
pub struct Reach {
    pending: Option<Pending>,
    /// Set while a held action runs again after a yes.
    passed: bool,
}

/// What names a track row: its path, which is what its server is read from, and on the queue page its key too, so
/// that a held Enter is dropped when the queue changed or was closed meanwhile. Empty for any other row.
pub fn track_names(item: &Item) -> Vec<String> {
    match item {
        Item::Track { row, key } if !key.is_empty() => vec![row.path.clone(), key.clone()],
        Item::Track { row, .. } | Item::Pick { row, .. } => vec![row.path.clone()],
        _ => Vec::new(),
    }
}

/// Starts the question on its own thread. `None` when the address cannot be read.
fn ask(address: &str) -> Option<Receiver<bool>> {
    let (host, port) = host_port(address)?;
    let (tell, answer) = channel();
    std::thread::spawn(move || {
        let _ = tell.send(answers(&host, port, WAIT));
    });
    Some(answer)
}

impl Pending {
    /// `None` while the answer is not in; `Some(up)` once it is, or no once the
    /// deadline has passed.
    fn poll(&self, now: Instant) -> Option<bool> {
        match self.answer.try_recv() {
            Ok(up) => Some(up),
            Err(std::sync::mpsc::TryRecvError::Empty) => (now.duration_since(self.started) >= DEADLINE).then_some(false),
            Err(_) => Some(false),
        }
    }

    /// Whether what the user sees is still what was asked about: the same
    /// page, the same row and the same tracks. Otherwise the action is dropped.
    fn still_wanted(&self, route: &Route, cursor: usize, paths: &[String]) -> bool {
        self.route == *route && self.cursor == cursor && self.paths == paths
    }
}

/// What the user reads when the server does not accept a connection.
pub fn down_notice(name: &str) -> String {
    format!("{name} does not accept a connection; nothing was played or added. Check it and try again")
}

impl App {
    /// Shows a reachability notice without letting a stale player error hide it (#207).
    fn show_notice(&mut self, text: String) {
        let raw = if matches!(self.playback, crate::app::Playback::Remote(_)) { self.now.error.clone() } else { self.api.now_playing().error.clone() };
        if !raw.is_empty() {
            self.chilpa_said = raw;
            self.now.error.clear();
        }
        self.notice = text;
    }

    /// The one enabled server of `provider` that owns the tracks of `again`, read from their records when more
    /// than one server of that provider is enabled.
    fn server_for_reach(&mut self, again: Again, provider: &str, servers: &[chilpa_api::ServerRow]) -> Option<chilpa_api::ServerRow> {
        if let [server] = servers {
            return Some(server.clone());
        }
        if servers.is_empty() {
            return None;
        }
        let rows = match again {
            Again::Play => {
                let cursor = self.page().cursor;
                match self.item(cursor) {
                    Some(Item::Track { row, .. } | Item::Pick { row, .. }) => vec![row],
                    _ => Vec::new(),
                }
            }
            Again::Queue => self.chosen_rows(),
            Again::Playlist | Again::QueuePlaylist => self.playlist_rows_now(),
        };
        let mut chosen: Option<(String, String)> = None;
        for row in rows {
            if !provider_of(&row.path).is_some_and(|(p, _)| p == provider) {
                continue;
            }
            let mut album_id = row.album_id;
            if album_id <= 0 && row.id > 0 {
                album_id = self.api.track_rows(&[row.id]).into_iter().flatten().next().map_or(0, |t| t.album_id);
            }
            let (key, label, _) = self.server_of_album(album_id, &row.path)?;
            match &chosen {
                None => chosen = Some((key, label)),
                Some((prev_key, _)) if *prev_key != key => return None,
                Some(_) => {}
            }
        }
        let (key, label) = chosen?;
        servers.iter().find(|s| format!("{}:{}", s.provider, s.id) == key).cloned().or_else(|| {
            let mut named = servers.iter().filter(|s| !label.is_empty() && s.name == label);
            named.next().filter(|_| named.next().is_none()).cloned()
        })
    }

    /// True when the action is held: the server is being asked first, or an
    /// earlier question is still out and this key is ignored. The held action
    /// runs from [`App::reach_tick`] on a yes.
    pub fn hold(&mut self, paths: &[String], again: Again) -> bool {
        if std::mem::take(&mut self.reach.passed) {
            return false;
        }
        if self.reach.pending.is_some() {
            return true;
        }
        let Some((provider, _)) = paths.iter().find_map(|p| provider_of(p)) else { return false };
        let servers: Vec<_> = self.api.servers().into_iter().filter(|s| s.enabled && s.provider == provider).collect();
        let Some(server) = self.server_for_reach(again, &provider, &servers) else { return false };
        let Some(answer) = ask(&server.address) else { return false };
        self.show_notice(format!("Checking {}…", server.name));
        self.reach.pending = Some(Pending {
            name: server.name.clone(),
            again,
            route: self.tabs.current(),
            cursor: self.page().cursor,
            paths: paths.to_vec(),
            started: Instant::now(),
            answer,
        });
        true
    }

    /// The Enter of a row: held when it is a track of a server being asked.
    pub fn hold_row(&mut self, item: &Item) -> bool {
        let names = track_names(item);
        !names.is_empty() && self.hold(&names, Again::Play)
    }

    /// Collects the answer. True when something drawn changed.
    pub fn reach_tick(&mut self) -> bool {
        let Some(up) = self.reach.pending.as_ref().and_then(|p| p.poll(Instant::now())) else { return false };
        let Some(pending) = self.reach.pending.take() else { return false };
        if !up {
            self.show_notice(down_notice(&pending.name));
            return true;
        }
        self.notice.clear();
        let cursor = self.page().cursor;
        let now = match pending.again {
            Again::Play => self.item(cursor).as_ref().map(track_names).unwrap_or_default(),
            Again::Queue => self.chosen_paths(),
            Again::Playlist | Again::QueuePlaylist => self.playlist_paths_now(),
        };
        // The user may have moved on while it was asked: then it is not what they meant.
        if pending.still_wanted(&self.tabs.current(), cursor, &now) {
            self.reach.passed = true;
            match pending.again {
                Again::Play => self.list("play"),
                Again::Queue => self.list("queue"),
                Again::Playlist => self.play_playlist_again(),
                Again::QueuePlaylist => self.queue_playlist_again(),
            }
            self.reach.passed = false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chilpa_api::navigation::Screen;
    use std::net::TcpListener;

    fn route(id: i64) -> Route {
        Route { screen: Screen::Album, id, key: String::new() }
    }

    fn pending(answer: Receiver<bool>, started: Instant) -> Pending {
        Pending { name: "Music".into(), again: Again::Play, route: route(1), cursor: 2, paths: vec!["remote:a/b/c".into()], started, answer }
    }

    #[test]
    fn a_track_path_names_provider_and_instance() {
        assert_eq!(provider_of("remote:subsonic/abc/42"), Some(("subsonic".into(), "abc".into())));
        assert_eq!(provider_of("/music/a.flac"), None);
        assert_eq!(provider_of("remote:subsonic//42"), None);
        assert_eq!(provider_of("remote:subsonic/abc"), None);
    }

    #[test]
    fn an_address_gives_host_and_port() {
        assert_eq!(host_port("http://nas.example:4533/rest"), Some(("nas.example".into(), 4533)));
        assert_eq!(host_port("https://nas.example"), Some(("nas.example".into(), 443)));
        assert_eq!(host_port("http://u:p@nas.example/"), Some(("nas.example".into(), 80)));
        assert_eq!(host_port("http://[::1]:8096/x"), Some(("::1".into(), 8096)));
        assert_eq!(host_port("nas.example:9"), Some(("nas.example".into(), 9)));
        assert_eq!(host_port("http://"), None);
    }

    #[test]
    fn a_listener_answers_and_a_closed_port_does_not() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(answers("127.0.0.1", port, WAIT));
        drop(listener);
        // Tests run side by side and another one may bind the freed port at once: a closed port is one of a few.
        let mut closed = !answers("127.0.0.1", port, WAIT);
        for _ in 0..5 {
            if closed {
                break;
            }
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let p = l.local_addr().unwrap().port();
            drop(l);
            closed = !answers("127.0.0.1", p, WAIT);
        }
        assert!(closed);
    }

    #[test]
    fn the_answer_arrives_without_blocking() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let answer = ask(&format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())).unwrap();
        let held = pending(answer, Instant::now());
        let start = Instant::now();
        let mut up = None;
        while up.is_none() && start.elapsed() < Duration::from_secs(5) {
            up = held.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(up, Some(true));
    }

    #[test]
    fn no_answer_in_time_is_a_no() {
        let (_keep, answer) = channel::<bool>();
        let started = Instant::now();
        let held = pending(answer, started);
        assert_eq!(held.poll(started + DEADLINE - Duration::from_millis(1)), None);
        assert_eq!(held.poll(started + DEADLINE), Some(false));
    }

    #[test]
    fn an_action_for_a_page_or_row_that_changed_is_dropped() {
        let (_keep, answer) = channel::<bool>();
        let held = pending(answer, Instant::now());
        let paths = vec!["remote:a/b/c".to_string()];
        assert!(held.still_wanted(&route(1), 2, &paths));
        assert!(!held.still_wanted(&route(9), 2, &paths), "another page");
        assert!(!held.still_wanted(&route(1), 3, &paths), "another row");
        assert!(!held.still_wanted(&route(1), 2, &["remote:a/b/d".to_string()]), "another track");
        assert!(!held.still_wanted(&route(1), 2, &[]), "nothing under the cursor");
    }

    #[test]
    fn the_message_has_the_name_and_a_next_step_and_no_address() {
        let said = down_notice("Home Navidrome");
        assert!(said.starts_with("Home Navidrome "));
        assert!(said.ends_with("Check it and try again"));
        assert!(!said.contains("://") && !said.contains('/'));
    }
}
