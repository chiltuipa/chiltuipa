# chilpa-chiltuipa-playlists

What a playlist screen does apart from drawing it. Plain data in, plain data out: no terminal code, no I/O, no Chilpa crate. Named like Chilpa's core crates so that Chilpa could take it as it is; it is not Chilpa's and is not published (`publish = false`).

- `name::clean`: what a playlist may be called (trimmed, not empty, no control character, at most 200 characters).
- `command::parse`: the playlist words of the command line (`playlists`, `playlist new NAME`, `add`, `play`, `delete`, `doubles`, `gone`, `sort`, `merge NAME`, `split NAME`, `import FILE`, `import! FILE`, `export FILE`).
- `m3u::read`: what a playlist file (M3U, M3U8) names, with limits on its size, its songs and its paths; `m3u::asks` and `m3u::best`: how a song whose path is not there is found by artist, title and length, or by its file name and folder. An address in a file is only reported, never contacted.
- `picker::Picker`: narrowing the playlists by typing, and the offer to make a new one; a playlist that does not take the tracks is shown and cannot be chosen.
- `marks::Marks`: the marked songs of an open playlist; when the playlist changed under them they are not trusted.
- `block`: where marked songs go when they move together, and the fewest single moves that take them there.
- `edit::History`: the edits of local playlists that can be taken back or made again, each only while the playlist is as the edit left it.
- `tidy`: which songs stand in a playlist twice, which of another playlist it does not have yet, how it comes into the order that is shown, and which file of this computer a song is in.
- `origin`: the name of the server or plugin that owns a playlist (made plain before it is drawn) and why a playlist does not take tracks (`Why`).
- `confirm::Confirm`: the one question before a delete; only `y` says yes.

The playlists themselves are read and written through `chilpa-api` by the caller, in Chilpa's own storage; this crate keeps no data and changes no format. Errors are enums whose `Display` is the English msgid, which the caller passes through `t()`.

`fuzz/` holds the cargo-fuzz targets for the parsers (`cargo fuzz run command`, `cargo fuzz run m3u`); `tests/properties.rs` runs the same properties under proptest in CI.
