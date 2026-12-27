//! A queue of 50 000 entries as a snapshot: every frame under the cap, the queue comes back whole,
//! and the time is printed (`cargo test -p chilpa-remote --release -- --nocapture`) so that the
//! choice of JSON stays measured. The assertion on time is loose on purpose.

mod common;

use chilpa_remote::*;
use std::time::Instant;

#[test]
fn queue_of_fifty_thousand_in_chunks() {
    let items: Vec<_> = (0..50_000u64).map(common::item).collect();
    let t0 = Instant::now();
    let mut wire = Vec::new();
    for m in message::queue_chunks(&items) {
        write_frame(&mut wire, &m).unwrap();
    }
    let enc = t0.elapsed();
    let t1 = Instant::now();
    let mut r = &wire[..];
    let mut back = Vec::new();
    while let Some(m) = read_frame(&mut r).unwrap() {
        match m {
            Message::QueueChunk { items } => back.extend(items),
            other => panic!("{other:?}"),
        }
    }
    let dec = t1.elapsed();
    assert_eq!(back, items);
    println!(
        "snapshot of 50000 entries: {} bytes, encode {enc:?}, decode {dec:?}",
        wire.len()
    );
    assert!(enc.as_secs() < 30 && dec.as_secs() < 30);
}
