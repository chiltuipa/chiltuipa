order: 205
risk: A window opened on a running background player starts a second music-server sync
test: `crates/chiltuipa/tests/double_sync.rs`: counts requests at a pretend Subsonic server while a player holds an unfinished sync and a pty window opens on it
where: `cargo test --locked`
state: exists
