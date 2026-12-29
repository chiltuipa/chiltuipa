order: 120
risk: The star key or a digit rates the wrong track, rates while ratings are off, does nothing in a keymap, goes into a music file, or is not heard by a screen reader; the star prompt is hidden at 40 columns; a failed save is silent
test: `tests/ratings.rs` (keys on a track row and on what plays, the off switch, the file compared byte for byte, the three keymaps, the prompt at 40 and 80 columns, the cursor on the prompt), `tests/ratings_terminal.rs` (the star key, Esc and another key in a tmux pane at 80 and 40 columns), the "Ratings" section of `tools/tests/screen_reader/scenarios.sh` (spoken outcome), `chilpa-chiltuipa-ratings` unit and property tests
where: `cargo test --locked`; the screen-reader scenario runs with the screen-reader job
state: exists
