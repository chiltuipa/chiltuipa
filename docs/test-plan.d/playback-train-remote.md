order: 90
risk: A song started from a search result, a home tile, a playlist shown in another order or a Song Swarm sounds from the window's own facade while the window is attached to a background player (two players, or the player does not get the queue)
test: `tests/train_remote.rs` and `tests/train_remote_swarm.rs`: each of the four in a window attached to a real player host (temporary profile, generated songs, file output), and the window's own facade neither plays nor queues
where: `cargo test --locked`
state: exists; the blacklist's skip and the artist ban are not covered there
