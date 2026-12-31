order: 63
risk: The first-start animation slows startup, keeps extra cover memory or images, flashes too fast, blocks keys/mouse or first-start priority, or re-uploads Kitty/Sixel covers at every step
test: `crates/chiltuipa/src/intro.rs` (frame rules on all registered animations at 40 and 200 columns), `tests/intro.rs` (fixed clock frames at 0, 0.4, 0.8, 1.2, 1.5 s; Kitty/Sixel single upload; empty library first-start priority; library without covers; 40 and 200 columns; resize, key and mouse click in the middle; exclusions: `intro = off`, seen version, screen reader, reduced motion, `NO_COLOR`, `--art off`, slow line, started to play, repair release; `:intro` and `:intro NAME`), `tests/intro_bench.rs` (100,000 songs before/after measurement); `:intro matrix` over covers: unit tests in `intro_matrix.rs` with kitty and sixel cells, and `tests/home_kitty.rs` with the bytes a terminal gets; manual container recording on kitty (`0.0s`..`1.5s`)
where: `cargo test --locked`
state: exists
