order: 20
risk: Logic errors in the window state, lists, search, queue, command line
test: `tests/views.rs`, `tests/state.rs` and `tests/editions.rs` drive `app/`; it has no unit tests of its own (unit tests are in `ui`, `art`, `term`, `cells`, `keys`, `scale`, `editions`, `config`)
where: `cargo test --locked`
state: exists
