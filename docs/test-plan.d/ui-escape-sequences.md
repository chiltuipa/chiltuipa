order: 330
risk: Tag text carries terminal escape sequences
test: Tags, notices and names with escape sequences and direction characters are drawn, and every cell is checked
where: `cargo test --locked`
state: exists: `ui::fit` and every drawn cell, the reader line and the question of a playlist hold no control or direction character (`tests/deep_pure.rs`, `tests/questions.rs`, `tests/reader.rs`); the paste filter (`app/input.rs`) has no test of its own (a paste is covered in `tests/typed_keys.rs`)
