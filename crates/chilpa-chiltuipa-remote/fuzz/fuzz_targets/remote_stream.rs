//! Bytes from a real socket: whatever a peer writes and however it closes, the reader on the
//! other end gives frames or an error and never panics, hangs or allocates past the frame cap.
#![no_main]

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use chilpa_chiltuipa_remote::read_frame;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // A frame is far below the socket buffer, so the writer never has to wait for the reader.
    if data.len() > 64 * 1024 {
        return;
    }
    let Ok((mut peer, mut ours)) = UnixStream::pair() else { return };
    let _ = ours.set_read_timeout(Some(Duration::from_millis(50)));
    let _ = peer.write_all(data);
    drop(peer);
    while let Ok(Some(_)) = read_frame(&mut ours) {}
});
