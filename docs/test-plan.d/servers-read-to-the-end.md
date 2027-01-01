order: 206
risk: Closing the window in the middle of a music server's sync throws the sync away, or leaves a player behind that never ends
test: `crates/chiltuipa/tests/double_sync.rs`: a pretend Subsonic server that holds its second record while `:q` closes a window of its own and then a window of the player; the player outlives the quiet period, reads each record once and ends by itself after it; `quit_stops_music = on` ends everything, and a window of the player says then that the reading starts over; a reading that cannot be handed over is named in the shell. `player/engine.rs` unit test: a sync keeps the player six hours at most
where: `cargo test --locked` (Linux)
state: exists
