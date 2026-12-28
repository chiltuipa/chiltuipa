order: 325
risk: A window opens or upgrades Chilpa's library beside a running player that works with another library version (or one that does not say which), or ends the music by asking in a way that "no" does not respect
test: `crates/chiltuipa/tests/library_beside_player.rs` with real processes and a tmux pane (the version is made up only with CHILPA_DEV=1): the player says its version in `Welcome`; a window of another version or of a player that says none gets `Outcome::Library` before its profile is made (`before_threads` is not called); on the plain terminal "no" leaves the player running and the library file byte for byte as it was; `--upgrade-library` beside a player asks first, "no" changes nothing and "yes" ends the player; a `Welcome` without the field reads as none (`crates/chilpa-chiltuipa-remote/tests/roundtrip.rs`)
where: CI (`cargo test -p chiltuipa --test library_beside_player --locked`)
state: exists
