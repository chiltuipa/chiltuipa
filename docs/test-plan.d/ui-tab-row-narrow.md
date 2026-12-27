order: 362
risk: A narrow window cuts a tab in the middle or hides the chosen tab (#149)
test: `tests/tab_name.rs` (every width from 20 to 80 columns with each tab chosen: only whole names and the chosen one in brackets; the screen reader's words at 40 columns) and the unit test of `tab_window` in `ui.rs`
where: `cargo test --locked`
state: exists
