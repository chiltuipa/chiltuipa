//! The named-pipe transport on Windows: the name, the user-only pipe, and a round trip.
#![cfg(windows)]

use std::io::{Read, Write};
use std::time::Duration;

use chilpa_chiltuipa_remote::pipe::{HoldsProfileLock, Listener, Policy, SocketPaths, TransportError};

struct Held;
impl HoldsProfileLock for Held {}

#[test]
fn a_profile_name_that_does_not_fit_is_refused() {
    assert_eq!(SocketPaths::new(None, ""), Err(TransportError::BadProfile));
    assert_eq!(SocketPaths::new(None, ".hidden"), Err(TransportError::BadProfile));
    assert!(SocketPaths::new(None, "default").is_ok());
}

#[test]
fn the_same_user_can_talk_and_the_pipe_name_holds_the_profile() {
    let paths = SocketPaths::new(None, "default").unwrap();
    let name = paths.socket().to_string_lossy();
    assert!(name.starts_with(r"\\.\pipe\chiltuipa-"), "{name}");
    assert!(name.ends_with("-default") || name.contains("-default-"), "{name}");
    let listener = Listener::bind(&paths, Policy::current(), Held).unwrap();
    let client = std::thread::spawn({
        let paths = paths.clone();
        move || {
            let mut s = chilpa_chiltuipa_remote::pipe::connect(&paths, Policy::current()).unwrap();
            s.write_all(b"ping").unwrap();
            let mut buf = [0u8; 4];
            s.read_exact(&mut buf).unwrap();
            buf
        }
    });
    let mut server = listener.accept().unwrap();
    server.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut buf = [0u8; 4];
    server.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"ping");
    server.write_all(b"pong").unwrap();
    assert_eq!(&client.join().unwrap(), b"pong");
}
