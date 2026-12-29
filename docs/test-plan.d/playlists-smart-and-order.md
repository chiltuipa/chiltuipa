order: 72
risk: A smart playlist is missing from the list, run only to draw the list, or deleted without the question; the order of the list or of a playlist's songs is lost, not shown, or changes the playlist itself or what plays
test: `tests/smart_playlists.rs` (list, page with rules in words, play, queue, keep as a playlist, delete after y/n, the orders and that they are kept); `chilpa-chiltuipa-playlists` unit tests of the orders and the command words
where: `cargo test --locked`
state: exists; rules are not edited here (Chilpa's window does that)
