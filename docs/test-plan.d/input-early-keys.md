order: 152
risk: A key typed before the first frame is lost (#149)
test: `tests/end_to_end.rs`, `a_key_pressed_before_the_first_frame_is_not_lost`: the program in a `tmux` pane, a key typed while the shell waits before the start, the help it opens; it fails when the kept keys are not given to the window
where: `cargo test --locked` (needs `tmux`)
state: partial: the key is typed before the program starts; a key typed while a large library is read is not tested apart
