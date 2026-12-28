order: 71
risk: A playlist is made, filled, played or deleted wrongly; a delete without the question; a name that breaks the screen
test: `chilpa-chiltuipa-playlists`: unit and property tests of names, command words and the picker, and a fuzz target (`fuzz/`); `tests/playlists.rs`: the user scenario on the test backend and in a `tmux` pane, with the terminal cursor on the selected row; which playlist may be deleted is a pure function (`delete_refusal`, unit-tested); the playlists of servers (offline play, refusal text) were proven against a live Navidrome only (screen text in #140), because the test backend has no server
where: `cargo test --locked`
state: exists; playlists of servers are not in CI yet
