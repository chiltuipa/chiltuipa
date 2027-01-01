order: 72
risk: Tidying up a playlist takes out a song that is no double or not gone, loses a song between two playlists, or cannot be undone
test: `chilpa-chiltuipa-playlists::tidy`: unit tests (songs with and without a library number, two numbers for one file, the order as places) and property tests (every song stays once, the order is reached by the single moves); `tests/playlist_tidy.rs`: doubles marked, taken out and put back, gone files listed without the songs of a server, the order shown kept and undone, a merge that leaves the other playlist alone, names that are missing or not clear, a split at the cursor and by marks, refusals without an open playlist or in another order, a playlist too long to sort
where: `cargo test --locked`
state: exists; playlists of a music server were not tried
