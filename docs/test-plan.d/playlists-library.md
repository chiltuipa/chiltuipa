order: 71
risk: A playlist is made, filled, played or deleted wrongly; a delete without the question; a name that breaks the screen
test: `chilpa-chiltuipa-playlists`: unit and property tests of names, command words and the picker, and a fuzz target (`fuzz/`); `tests/playlists.rs`: the user scenario on the test backend and in a `tmux` pane, with the terminal cursor on the selected row; which playlist may be deleted is a pure function (`delete_refusal`, unit-tested); `tests/playlist_sources.rs`: a playlist of a small server of the test is deleted there after the question that names it, a server that refuses keeps it, and a plugin's playlist takes a song and is deleted; `tests/double_sync.rs`: the same delete from a window of a player; playing a server's playlist offline was proven against a live Navidrome only (screen text in #140)
where: `cargo test --locked`
state: exists; playing a server's playlist offline is not in CI yet
