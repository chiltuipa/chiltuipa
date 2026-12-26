order: 53
risk: The music pauses because its output went away and nobody is told why; or a sentence about a missing output appears when somebody only paused, changed the output, or the list of outputs was slow or empty; or the music starts by itself, or on another output, when the output is back
test: `crates/chiltuipa/src/player/output_watch.rs` unit tests (say it once with the place; wait for a late list; "back"; no sentence after a pause by a command, with the output there, with an empty or unanswered list, for an output never listed, or after another output was chosen); `tests/player_engine.rs` (an empty list proves nothing); `tools/tests/daily/headless.sh` is not changed, the real unplug was run in a container with PipeWire null sinks
where: `cargo test --locked`; by hand: play in the background, remove the sink, open a window
state: exists
