//! Many programs ask the server at once, on a private session bus, while the track and the volume
//! change: a desktop has a panel, a lock screen and a headset daemon that do so. Every call gets its
//! answer, and no button is lost. A service that stops answering fails here by the time limit of a call.
#![cfg(target_os = "linux")]

use chilpa_chiltuipa_media::{Command, Identity, Status, Track};
use mpris_server::zbus::{self, blocking::connection::Builder, blocking::Connection, zvariant::OwnedValue};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command as Process, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const NAME: &str = "org.mpris.MediaPlayer2.chilpa_media_busy";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const CLIENTS: usize = 8;
const ROUNDS: usize = 25;
/// Far above what an answer takes, also on a loaded machine.
const ANSWER: Duration = Duration::from_secs(30);

/// A bus of its own, ended with the test.
struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn connect(address: &str) -> Connection {
    Builder::address(address).unwrap().method_timeout(ANSWER).build().unwrap()
}

/// One program of the desktop: reads, looks at the tree of objects and presses "next", `ROUNDS` times.
fn client(address: &str) -> zbus::Result<()> {
    let bus = connect(address);
    for _ in 0..ROUNDS {
        bus.call_method(Some(NAME), PATH, Some(PROPERTIES), "GetAll", &(PLAYER,))?;
        let said = bus.call_method(Some(NAME), PATH, Some(PROPERTIES), "Get", &("org.mpris.MediaPlayer2", "Identity"))?;
        let said: OwnedValue = said.body().deserialize()?;
        assert_eq!(String::try_from(said).unwrap(), "Busy Program");
        bus.call_method(Some(NAME), "/", Some("org.freedesktop.DBus.Introspectable"), "Introspect", &())?;
        bus.call_method(Some(NAME), PATH, Some(PLAYER), "Next", &())?;
    }
    Ok(())
}

#[test]
fn many_callers_at_once_all_get_their_answers() {
    let mut child = Process::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("dbus-daemon is needed for this test");
    let mut address = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
    let address = address.trim();
    let _bus = Bus(child);
    // One test in this program, so the environment is nobody else's.
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address);

    let (told, commands) = mpsc::channel();
    let identity = Identity { name: "chilpa_media_busy".into(), identity: "Busy Program".into(), desktop_entry: "io.example.BusyProgram".into() };
    let handle = chilpa_chiltuipa_media::start(identity, move |command| {
        let _ = told.send(command);
    })
    .expect("the thread starts");
    let first = connect(address);
    let until = Instant::now() + ANSWER;
    while let Err(why) = first.call_method(Some(NAME), PATH, Some("org.freedesktop.DBus.Peer"), "Ping", &()) {
        assert!(Instant::now() < until, "the server never came: {why}");
        std::thread::sleep(Duration::from_millis(20));
    }

    std::thread::scope(|scope| {
        let clients: Vec<_> = (0..CLIENTS).map(|_| scope.spawn(|| client(address))).collect();
        // Songs change meanwhile, so the server sends signals between its answers.
        let mut song = 0;
        while clients.iter().any(|client| !client.is_finished()) {
            song += 1;
            handle.set_track(&Track { title: format!("Song {song}"), artist: "Anna Bell".into(), album: String::new(), length: None, art_url: None });
            handle.set_status(if song % 2 == 0 { Status::Paused } else { Status::Playing }, Some(Duration::ZERO));
            handle.set_volume(f64::from(song % 10) / 10.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        for client in clients {
            client.join().unwrap().expect("every call is answered");
        }
    });

    // The answer to "Next" comes after the callback, so all of them are here by now.
    let pressed: Vec<Command> = commands.try_iter().collect();
    assert_eq!(pressed.len(), CLIENTS * ROUNDS);
    assert!(pressed.iter().all(|command| *command == Command::Next));
    first.call_method(Some(NAME), PATH, Some("org.freedesktop.DBus.Peer"), "Ping", &()).expect("it still answers afterwards");
}
