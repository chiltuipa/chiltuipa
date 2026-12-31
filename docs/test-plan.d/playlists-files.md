order: 72
risk: A playlist file from outside freezes the window, reaches another computer, puts control characters on the screen or a wrong song into a playlist; a song that is not found is dropped without a word; an export writes over a file
test: `chilpa-chiltuipa-playlists::m3u`: unit tests (code pages, sizes, addresses and shares, ways to write a path, artist, title and length, a title without an artist, titles that differ in a number), property tests of any bytes and a fuzz target (`fuzz/`, by hand); `tests/playlist_files.rs`: import by path and by words, the report, repeats, a file outside the library, a song that was moved or deleted after a scan, files that are no list, export, read back, `export!`; `tests/shell_control.rs`: `--import-playlist` with its exit codes
where: `cargo test --locked`
state: exists; a library of a music server and a list of thousands of missing songs were not tried
