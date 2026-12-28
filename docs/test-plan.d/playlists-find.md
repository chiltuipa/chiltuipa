order: 72
risk: A playlist cannot be found among many; a name from a server with control characters reaches the screen; a key on the narrowed list is slow with a thousand playlists; the exact name does not come first, or beats a song of the same name
test: `chilpa-chiltuipa-rank` unit tests (words, hyphens, case, beginnings of words, Japanese, the exact name against a song and a record, a thousand names under 5 ms); `app/find_playlist.rs` unit tests (own, server and plugin names, control characters cleaned, a thousand playlists under 5 ms, Japanese); `tests/find_playlist.rs`: the search group, Enter, `:playlists WORDS`, `F`, Esc, the count in the heading and the notice a screen reader hears
where: `cargo test --locked`
state: exists; the search of a server's own playlists was not tested against a live server
