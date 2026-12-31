order: 54
risk: A music folder on a network share that stops answering leaves startup on an empty screen, ignores Ctrl+Q and `:q`, and makes the next start say only "already running" without naming the process
test: `tests/hung_share.rs` (waiting target extraction without touching the track path, waiting screen shown quickly naming the folder, Ctrl+Q, `:q` and stop signal exit while startup stays blocked, fast startup does not flash the screen, already-running message names the holder PID); `overlay::lock_tests` (multi-process flock records and reports holder PID, killed holder releases lock)
where: `cargo test --locked`
state: partial (FUSE hang test still to be added)
