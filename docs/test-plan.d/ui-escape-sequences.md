order: 330
risk: Tag text carries terminal escape sequences
test: Tags, notices and names with escape sequences and direction characters are drawn, and every cell is checked; `tests/terminal_escapes.rs` parses the pseudo-terminal byte stream for hostile tags and pastes
where: `cargo test --locked`; `terminals.yml`
state: exists: `ui::fit`, drawn cells, reader line, playlist questions (`tests/deep_pure.rs`, `tests/questions.rs`, `tests/reader.rs`) and pseudo-terminal byte stream (`tests/terminal_escapes.rs`) hold no foreign control or direction character
