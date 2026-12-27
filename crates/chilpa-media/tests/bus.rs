//! The server on a private session bus, called from another process as the desktop calls it.
#![cfg(target_os = "linux")]

use chilpa_media::{Command, Identity, Status, Track};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command as Process, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const NAME: &str = "chilpa_media_test";

/// A bus of its own, ended with the test.
struct Bus {
    child: Child,
    address: String,
}

impl Bus {
    fn start() -> Option<Bus> {
        let mut child = Process::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let mut address = String::new();
        BufReader::new(child.stdout.take()?)
            .read_line(&mut address)
            .ok()?;
        Some(Bus {
            child,
            address: address.trim().to_string(),
        })
    }

    /// `dbus-send` against the server; the printed reply, or the error.
    fn send(&self, path: &str, method: &str, args: &[&str]) -> Result<String, String> {
        let out = Process::new("dbus-send")
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            .args([
                "--print-reply",
                &format!("--dest=org.mpris.MediaPlayer2.{NAME}"),
                path,
                method,
            ])
            .args(args)
            .output()
            .map_err(|why| why.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    }

    fn get(&self, interface: &str, property: &str) -> Result<String, String> {
        self.send(
            "/org/mpris/MediaPlayer2",
            "org.freedesktop.DBus.Properties.Get",
            &[
                &format!("string:{interface}"),
                &format!("string:{property}"),
            ],
        )
    }

    /// Asks until `done` likes the answer: the server thread works on its own time.
    fn until(&self, interface: &str, property: &str, done: impl Fn(&str) -> bool) -> String {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let said = self.get(interface, property);
            if let Ok(said) = &said {
                if done(said) {
                    return said.clone();
                }
            }
            assert!(
                Instant::now() < until,
                "{property} never came right: {said:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn the_name_the_identity_the_track_and_the_buttons_are_the_callers() {
    let Some(bus) = Bus::start() else {
        eprintln!("skipped: dbus-daemon is not here, and there is no bus to try the server on");
        return;
    };
    if Process::new("dbus-send").arg("--version").output().is_err() {
        eprintln!("skipped: dbus-send is not here");
        return;
    }
    // One test in this program, so the environment is nobody else's.
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &bus.address);
    let (told, commands) = mpsc::channel();
    let identity = Identity {
        name: NAME.into(),
        identity: "Test Program".into(),
        desktop_entry: "io.example.TestProgram".into(),
    };
    let handle = chilpa_media::start(identity, move |command| {
        let _ = told.send(command);
    })
    .expect("the thread starts");

    let said = bus.until("org.mpris.MediaPlayer2", "Identity", |said| {
        said.contains("Test Program")
    });
    assert!(!said.contains("Chilpa"), "{said}");
    bus.until("org.mpris.MediaPlayer2", "DesktopEntry", |said| {
        said.contains("io.example.TestProgram")
    });

    handle.set_track(&Track {
        title: "Dew".into(),
        artist: "Anna Bell".into(),
        album: "Morning Field".into(),
        length: Some(Duration::from_secs(30)),
        art_url: None,
    });
    bus.until("org.mpris.MediaPlayer2.Player", "Metadata", |said| {
        said.contains("Dew") && said.contains("Anna Bell") && said.contains("Morning Field")
    });
    handle.set_status(Status::Playing, Some(Duration::from_secs(3)));
    bus.until("org.mpris.MediaPlayer2.Player", "PlaybackStatus", |said| {
        said.contains("Playing")
    });
    handle.set_status(Status::Paused, None);
    bus.until("org.mpris.MediaPlayer2.Player", "PlaybackStatus", |said| {
        said.contains("Paused")
    });

    // A headset's button: a call on the bus from another process.
    bus.send(
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2.Player.Pause",
        &[],
    )
    .unwrap();
    assert_eq!(
        commands.recv_timeout(Duration::from_secs(5)),
        Ok(Command::Pause)
    );
    bus.send(
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2.Player.Next",
        &[],
    )
    .unwrap();
    assert_eq!(
        commands.recv_timeout(Duration::from_secs(5)),
        Ok(Command::Next)
    );
    bus.send(
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2.Player.PlayPause",
        &[],
    )
    .unwrap();
    assert_eq!(
        commands.recv_timeout(Duration::from_secs(5)),
        Ok(Command::PlayPause)
    );

    // The name is the caller's alone: Chilpa's is not on this bus.
    assert!(Process::new("dbus-send")
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .args([
            "--print-reply",
            "--dest=org.mpris.MediaPlayer2.app.chilpa.Chilpa",
            "/org/mpris/MediaPlayer2",
            "org.freedesktop.DBus.Peer.Ping"
        ])
        .output()
        .map(|out| !out.status.success())
        .unwrap_or(true));
    drop(handle);
}
