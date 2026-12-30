order: 365
risk: `:boss` leaves chiltuipa branding visible, breaks playback, traps the user, or panics on narrow/`NO_COLOR` terminals (#428)
test: `crates/chiltuipa/src/boss.rs` unit tests (totals, F14 `@SUM` formula, live numeric editing with `Esc` cancel, cursor clamping, exit keys, `Alt+B` strict modifier check) and `tests/boss.rs` (enter, draw 80x24 matching mockup with no player chrome or branding, arrow/`hjkl` movement, live cell edit recalculation and `EDIT`/`READY` pill, narrow and 1x1 terminals, `NO_COLOR`, screen-reader single announcement, `Esc`/`q`/`:boss` exit preserving state, global `Alt+B` toggle ignoring `Ctrl+Alt`)
where: `cargo test --locked -p chiltuipa --lib boss --test boss`
state: exists
