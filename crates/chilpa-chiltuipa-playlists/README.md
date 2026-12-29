# chilpa-chiltuipa-playlists

What a playlist screen does apart from drawing it. Plain data in, plain data out: no terminal code, no I/O, no Chilpa crate. Named like Chilpa's core crates so that Chilpa could take it as it is; it is not Chilpa's and is not published (`publish = false`).

- `name::clean`: what a playlist may be called (trimmed, not empty, no control character, at most 200 characters).
- `command::parse`: the playlist words of the command line (`playlists`, `playlist new NAME`, `add`, `play`, `delete`).
- `picker::Picker`: narrowing the playlists by typing, and the offer to make a new one; a playlist that does not take the tracks is shown and cannot be chosen.
- `origin`: the name of the server or plugin that owns a playlist (made plain before it is drawn) and why a playlist does not take tracks (`Why`).
- `confirm::Confirm`: the one question before a delete; only `y` says yes.

The playlists themselves are read and written through `chilpa-api` by the caller, in Chilpa's own storage; this crate keeps no data and changes no format. Errors are enums whose `Display` is the English msgid, which the caller passes through `t()`.

`fuzz/` holds the cargo-fuzz target for the parsers (`cargo fuzz run command`); `tests/properties.rs` runs the same properties under proptest in CI.
