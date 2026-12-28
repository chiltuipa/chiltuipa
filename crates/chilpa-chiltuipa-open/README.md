# chilpa-chiltuipa-open

What a launch (`chiltuipa album/ song.flac`) or the command `:open` asks to open: files and
folders, or a music link. It checks the text and says which kind it is; it reads no file and
touches no network.

- **Needs:** the `url` crate and nothing from Chilpa.
- **Wiring:** a frontend calls `parse(text, home)` for one typed text, or `check_paths` for the
  words of a command line, then gives `launch_text(paths)` to `chilpa_api::open_media::read("launch", ..)`
  or the link to `Chilpa::open_link`.
- **`plain(text, max)`** drops control and invisible or direction-changing characters from any text of outside origin before it goes into a notice, and cuts it.
- **Limits:** a link is `https` only, with a host, no name or password, at most 2048 bytes; at most
  500 paths of at most 4096 bytes, with no control character (a line break would split a path in
  the text Chilpa takes).
- **Tests:** `cargo test -p chilpa-chiltuipa-open --locked`; fuzz: `cd crates/chilpa-chiltuipa-open/fuzz && cargo +nightly fuzz run open_text`.
