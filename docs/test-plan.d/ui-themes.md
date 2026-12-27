order: 151
risk: A theme paints text that is hard to read, leaves a background in the terminal theme, colors the window under `NO_COLOR`, shows a state by color alone, or is lost after a restart
test: `ui/theme.rs` unit tests (WCAG contrast of every pair at 4.5:1, 7:1 for high contrast, all colors on the 256 cube; names; no background in `terminal`, no color in `none`), `config.rs` (read and write), `tests/themes.rs` (the same words in every theme, the cells of each theme, `NO_COLOR`, the `:theme` command); the colors on a real terminal are shown in the pull request (tmux with attributes) and are not a gate
where: `cargo test --locked`
state: exists
