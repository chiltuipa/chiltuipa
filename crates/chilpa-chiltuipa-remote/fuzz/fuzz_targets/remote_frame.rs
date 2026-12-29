//! A byte stream cut anywhere: frames or an error, never a panic, and the same answer from the
//! incremental decoder and from the reader.
#![no_main]

use chilpa_chiltuipa_remote::{read_frame, FrameDecoder};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // The first byte picks the size of the pieces the stream arrives in.
    let Some((&step, wire)) = data.split_first() else { return };
    let step = usize::from(step % 31) + 1;
    let mut d = FrameDecoder::new();
    let mut pushed = Vec::new();
    for piece in wire.chunks(step) {
        d.push(piece);
        loop {
            match d.next_message() {
                Ok(Some(m)) => pushed.push(m),
                Ok(None) => break,
                Err(_) => return,
            }
        }
    }
    // With no error the reader gives the same messages from the whole stream.
    let mut r = wire;
    let mut read = Vec::new();
    while let Ok(Some(m)) = read_frame(&mut r) {
        read.push(m);
    }
    assert_eq!(pushed, read);
});
