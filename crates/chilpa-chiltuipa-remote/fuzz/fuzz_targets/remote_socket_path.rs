//! The profile name is text from the command line or the configuration. Whatever it holds, the
//! socket path is refused or stays inside the runtime directory, within the length `sockaddr_un` takes.
#![no_main]

use std::path::{Component, Path};

use chilpa_chiltuipa_remote::unix::{SocketPaths, MAX_SOCKET_PATH};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&n, rest)) = data.split_first() else { return };
    // The first byte splits the input into a runtime directory and a profile name.
    let at = usize::from(n).min(rest.len());
    let (rt, profile) = rest.split_at(at);
    let (Ok(rt), Ok(profile)) = (std::str::from_utf8(rt), std::str::from_utf8(profile)) else { return };
    let Ok(p) = SocketPaths::new(Some(Path::new(rt)), profile) else { return };
    assert!(p.socket().starts_with(rt));
    assert!(p.socket().as_os_str().len() + 11 <= MAX_SOCKET_PATH);
    let below = p.socket().strip_prefix(rt).unwrap();
    assert!(below.components().all(|c| matches!(c, Component::Normal(_))));
    assert_eq!(below.components().count(), 3);
});
