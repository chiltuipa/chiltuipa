order: 131
risk: A launched or typed path or link opens something it should not (a link that is not https, a name and password in a link, a control character or a line break in a path, a missing file), a file given to open is written, a wrong word starts the terminal
test: `chilpa-chiltuipa-open` tests (limits both ways, bidi and control characters in a link, odd text) and the fuzz target `open_text`; `tests/open.rs` (the program in a tmux pane: a wrong path is refused on the plain screen, a folder opens as media and is not changed byte for byte)
where: `cargo test -p chilpa-chiltuipa-open --locked`; `cargo test --locked --test open` (needs `tmux`); `cd crates/chilpa-chiltuipa-open/fuzz && cargo +nightly fuzz run open_text`
state: exists (running one chiltuipa; handing files to a running one planned)
