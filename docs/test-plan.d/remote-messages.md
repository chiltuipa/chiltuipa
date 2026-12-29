order: 320
risk: A message the player and a window send each other is read wrongly, a hostile peer makes the reader allocate or recurse without bound, or a newer peer's addition breaks an older one
test: `chilpa-chiltuipa-remote`: round-trip and cutting properties, each limit both ways, unknown fields, commands and changes, golden files of protocol 1.0, a 50 000-entry snapshot, the state model and mirror (any run of operations: a mirror from a snapshot at any point plus the changes after it equals the state; a lost or doubled change is found; stale ids; every limit at the cap and one past it), and five fuzz targets (`remote_frame`, `remote_message`, `remote_cover`, `remote_state`, `remote_updates`)
where: `cargo test -p chilpa-chiltuipa-remote --locked`; `cd crates/chilpa-chiltuipa-remote/fuzz && cargo +nightly fuzz run remote_message`
state: exists (messages, frames, state model and mirror)
