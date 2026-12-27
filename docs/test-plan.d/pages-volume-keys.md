order: 54
risk: Volume and mute keys do nothing on `:radio` and other full overlay pages, hijack typed letters or open questions, or override a key the page itself uses
test: `tests/page_volume.rs` (user bindings on radio list and results, vi `J`/`K` change volume on radio list and results without reordering saved stations, `Alt+Up`/`Alt+Down` still reorder, `Ctrl+Up`/`Ctrl+Down`/`m` on settings, outputs, plugins, folders, blacklist and servers, typing and questions stay untouched, held volume repeats and held mute does not strobe)
where: `cargo test --locked`
state: exists
