order: 151
risk: A terminal resize (or the start) swallows keys typed while the terminal is asked its cell size, or a paste there runs as keys
test: `typed` unit tests (keys before, between and after the answers, lone Escape before the reply, Alt+P and Alt+] not opening a string, a paste with a forged answer inside, cut sequences), the property test `keys_typed_among_the_answers_are_all_kept`, the read loop over a pipe in `term` (late reply, lone Escape, reply cut at the deadline, paste in the window) and `tests/typed_keys.rs` (the window gets the kept keys and pastes in order); no tmux or pty test: a terminal that answers late needs a timed emulator
where: `cargo test --locked`
state: exists
