order: 230
risk: Contrast, colour-only meaning, motion
test: Contrast of the theme colours at 4.5:1 and 7:1 (`ui/theme.rs`) and that no state is told by colour alone (`tests/themes.rs`, `tests/tab_name.rs`)
where: `cargo test --locked`
state: partial: the colours of the themes are measured; the colours a terminal shows, and motion, are not
