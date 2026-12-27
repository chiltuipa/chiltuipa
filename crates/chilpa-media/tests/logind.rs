//! A fake logind on a private bus of its own, asked as the player asks the real one: every rule of the
//! end of the login, one case each. The player's own bus address is the one thing set (the system bus).
#![cfg(target_os = "linux")]

use chilpa_media::{presence, when_login_ends, Presence};
use mpris_server::zbus::{self, interface, zvariant::OwnedObjectPath};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command as Process, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The process environment is one: the cases run one after the other.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
const UID: u32 = 4711;
const EVERY: Duration = Duration::from_millis(100);

struct Bus {
    child: Child,
    address: String,
}

impl Bus {
    fn start() -> Bus {
        let mut child = Process::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon is needed for these tests");
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Bus {
            child,
            address: address.trim().to_string(),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Debug)]
struct Sess {
    class: &'static str,
    state: &'static str,
    /// The session is listed but logind has no object for it (it vanished between the list and the question).
    vanished: bool,
}

fn sess(class: &'static str, state: &'static str) -> Sess {
    Sess {
        class,
        state,
        vanished: false,
    }
}

#[derive(Default)]
struct World {
    user_known: bool,
    linger: bool,
    sessions: Vec<Sess>,
}

type Shared = Arc<Mutex<World>>;

#[derive(zbus::DBusError, Debug)]
#[zbus(prefix = "org.freedesktop.login1", crate = "mpris_server::zbus")]
enum Login1Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    NoSuchUser(String),
}

struct Manager(Shared);
struct User(Shared);
struct Session(Shared, usize);

#[interface(name = "org.freedesktop.login1.Manager", crate = "mpris_server::zbus")]
impl Manager {
    fn get_user(&self, uid: u32) -> Result<OwnedObjectPath, Login1Error> {
        if uid == UID && self.0.lock().unwrap().user_known {
            Ok(OwnedObjectPath::try_from("/org/freedesktop/login1/user/_4711").unwrap())
        } else {
            Err(Login1Error::NoSuchUser("no such user".into()))
        }
    }
}

#[interface(name = "org.freedesktop.login1.User", crate = "mpris_server::zbus")]
impl User {
    #[zbus(property)]
    fn linger(&self) -> bool {
        self.0.lock().unwrap().linger
    }
    #[zbus(property)]
    fn sessions(&self) -> Vec<(String, OwnedObjectPath)> {
        let world = self.0.lock().unwrap();
        (0..world.sessions.len())
            .map(|i| {
                (
                    format!("{i}"),
                    OwnedObjectPath::try_from(format!("/org/freedesktop/login1/session/_3{i}"))
                        .unwrap(),
                )
            })
            .collect()
    }
}

#[interface(name = "org.freedesktop.login1.Session", crate = "mpris_server::zbus")]
impl Session {
    #[zbus(property)]
    fn class(&self) -> String {
        self.0.lock().unwrap().sessions[self.1].class.to_string()
    }
    #[zbus(property)]
    fn state(&self) -> String {
        self.0.lock().unwrap().sessions[self.1].state.to_string()
    }
}

/// The fake logind, serving until dropped. `slots` session objects exist (the vanished ones are left out).
struct Fake {
    world: Shared,
    _bus: zbus::blocking::Connection,
}

fn serve(address: &str, world: Shared, slots: usize) -> Fake {
    let vanished: Vec<bool> = world
        .lock()
        .unwrap()
        .sessions
        .iter()
        .map(|s| s.vanished)
        .collect();
    let mut builder = zbus::blocking::connection::Builder::address(address)
        .unwrap()
        .name("org.freedesktop.login1")
        .unwrap()
        .serve_at("/org/freedesktop/login1", Manager(world.clone()))
        .unwrap()
        .serve_at("/org/freedesktop/login1/user/_4711", User(world.clone()))
        .unwrap();
    for i in 0..slots {
        if !vanished.get(i).copied().unwrap_or(false) {
            builder = builder
                .serve_at(
                    format!("/org/freedesktop/login1/session/_3{i}"),
                    Session(world.clone(), i),
                )
                .unwrap();
        }
    }
    Fake {
        world,
        _bus: builder.build().unwrap(),
    }
}

fn world(linger: bool, sessions: Vec<Sess>) -> Shared {
    Arc::new(Mutex::new(World {
        user_known: true,
        linger,
        sessions,
    }))
}

/// Looks with a fast clock until `how_long`; true when the end was reported.
fn reported_within(how_long: Duration) -> (Arc<AtomicBool>, bool) {
    let ended = Arc::new(AtomicBool::new(false));
    let flag = ended.clone();
    when_login_ends(
        UID,
        EVERY,
        || true,
        move || flag.store(true, Ordering::Relaxed),
    );
    let until = Instant::now() + how_long;
    while Instant::now() < until && !ended.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let said = ended.load(Ordering::Relaxed);
    (ended, said)
}

const LONG: Duration = Duration::from_secs(5);
const SHORT: Duration = Duration::from_millis(1500);

fn with_bus<T>(f: impl FnOnce(&Bus) -> T) -> T {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    let bus = Bus::start();
    std::env::set_var("DBUS_SYSTEM_BUS_ADDRESS", &bus.address);
    f(&bus)
}

fn ends(linger: bool, sessions: Vec<Sess>) -> bool {
    with_bus(|bus| {
        let slots = sessions.len();
        let _fake = serve(&bus.address, world(linger, sessions), slots);
        reported_within(LONG).1
    })
}

fn stays(linger: bool, sessions: Vec<Sess>) -> bool {
    with_bus(|bus| {
        let slots = sessions.len();
        let _fake = serve(&bus.address, world(linger, sessions), slots);
        !reported_within(SHORT).1
    })
}

#[test]
fn the_only_session_closing_ends_it() {
    assert!(ends(false, vec![sess("user", "closing")]));
}

#[test]
fn a_user_with_no_session_at_all_ends_it() {
    assert!(ends(false, vec![]));
}

#[test]
fn an_open_session_keeps_it() {
    assert!(stays(false, vec![sess("user", "active")]));
}

#[test]
fn another_session_still_open_keeps_it_while_the_first_closes() {
    assert!(stays(
        false,
        vec![sess("user", "closing"), sess("user", "online")]
    ));
}

#[test]
fn linger_keeps_it_though_the_session_is_closing() {
    assert!(stays(true, vec![sess("user", "closing")]));
    assert!(stays(true, vec![]));
}

#[test]
fn manager_and_background_sessions_are_nobody() {
    assert!(ends(
        false,
        vec![
            sess("manager", "active"),
            sess("background", "online"),
            sess("user", "closing")
        ]
    ));
    assert!(ends(false, vec![sess("manager", "active")]));
}

#[test]
fn a_session_that_is_locked_or_switched_away_is_still_somebody() {
    // logind says "online" for a login that is not in the foreground, "active" for the locked one too.
    assert!(stays(false, vec![sess("user", "online")]));
    assert!(stays(false, vec![sess("user", "active")]));
}

#[test]
fn it_ends_when_the_last_session_starts_closing_and_not_before() {
    with_bus(|bus| {
        let fake = serve(&bus.address, world(false, vec![sess("user", "active")]), 1);
        let ended = Arc::new(AtomicBool::new(false));
        let flag = ended.clone();
        when_login_ends(
            UID,
            EVERY,
            || true,
            move || flag.store(true, Ordering::Relaxed),
        );
        std::thread::sleep(SHORT);
        assert!(
            !ended.load(Ordering::Relaxed),
            "it ended with the user still there"
        );
        fake.world.lock().unwrap().sessions[0].state = "closing";
        let until = Instant::now() + LONG;
        while Instant::now() < until && !ended.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            ended.load(Ordering::Relaxed),
            "it did not end when the session closed"
        );
    });
}

#[test]
fn a_user_logind_never_knew_is_not_an_end() {
    with_bus(|bus| {
        let _fake = serve(&bus.address, Arc::new(Mutex::new(World::default())), 0);
        assert!(!reported_within(SHORT).1);
    });
}

#[test]
fn a_user_logind_forgets_after_it_knew_them_is_an_end() {
    with_bus(|bus| {
        let w = world(false, vec![sess("user", "active")]);
        let _fake = serve(&bus.address, w.clone(), 1);
        let ended = Arc::new(AtomicBool::new(false));
        let flag = ended.clone();
        when_login_ends(
            UID,
            EVERY,
            || true,
            move || flag.store(true, Ordering::Relaxed),
        );
        std::thread::sleep(SHORT);
        assert!(!ended.load(Ordering::Relaxed));
        w.lock().unwrap().user_known = false;
        let until = Instant::now() + LONG;
        while Instant::now() < until && !ended.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(ended.load(Ordering::Relaxed));
    });
}

#[test]
fn a_session_that_vanished_between_the_list_and_the_question_is_not_an_end() {
    assert!(stays(
        false,
        vec![Sess {
            class: "user",
            state: "closing",
            vanished: true
        }]
    ));
}

#[test]
fn no_logind_on_the_bus_is_not_an_end() {
    with_bus(|_| assert!(!reported_within(SHORT).1));
}

#[test]
fn no_system_bus_at_all_is_not_an_end() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent/no-bus");
    assert!(!reported_within(SHORT).1);
    assert_eq!(presence(UID), None);
}

#[test]
fn the_one_look_for_the_farewell_line() {
    with_bus(|bus| {
        let fake = serve(&bus.address, world(false, vec![sess("user", "active")]), 1);
        assert_eq!(presence(UID), Some(Presence::Here));
        fake.world.lock().unwrap().linger = true;
        assert_eq!(presence(UID), Some(Presence::Lingers));
        fake.world.lock().unwrap().linger = false;
        fake.world.lock().unwrap().sessions[0].state = "closing";
        assert_eq!(presence(UID), Some(Presence::Gone));
        assert_eq!(presence(UID + 1), None);
    });
}
