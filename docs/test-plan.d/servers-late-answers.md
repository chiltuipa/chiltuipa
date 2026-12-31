order: 281
risk: A music server that answers late stops the keys, a cover that comes late or never leaves an empty place without a word or is asked for without end, or a server that went away is not named
test: `tests/late_server.rs`: a small OpenSubsonic server that holds back its list or a cover, has no cover, sends a broken one or fails; the window opens records of the disk meanwhile, shows records and covers without a key when they come, says "no cover", counts how often each cover is asked for over nine syncs, keeps the screen reader's sentence, and names the server that is gone and plays from the disk
where: `cargo test --locked` (Linux and macOS)
state: exists; a server that goes away in the middle of a song is in `navidrome_live.rs`
