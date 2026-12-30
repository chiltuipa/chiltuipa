//! A short client of the player: the menu bar, the tray and the media keys ask it to pause or end.
//!
//! It does not change the player's thread layout: it connects, says `Hello`, sends one command
//! and leaves. The command loop of the host takes it as it takes a window.

use std::time::Duration;

use chilpa_chiltuipa_remote::local::{connect, Policy};
use chilpa_chiltuipa_remote::{write_frame, ClientKind, Cmd, Message, CURRENT};

use super::process::PROFILE;

/// Pause or play, as the tray and the media keys ask.
pub fn toggle() {
    let _ = send(Message::Command { req: 1, cmd: Cmd::Toggle });
}

/// End the player, as `:qa` and `chiltuipa player --stop` do.
pub fn stop() {
    let _ = send(Message::Shutdown { save: true });
}

fn send(then: Message) -> Result<(), ()> {
    let paths = chilpa_chiltuipa_remote::local::SocketPaths::from_env(PROFILE).map_err(|_| ())?;
    let mut stream = connect(&paths, Policy::current()).map_err(|_| ())?;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let hello = Message::Hello { protocol: CURRENT, build: super::identity().0, client: ClientKind::Cli };
    write_frame(&mut stream, &hello).map_err(|_| ())?;
    write_frame(&mut stream, &then).map_err(|_| ())?;
    Ok(())
}
