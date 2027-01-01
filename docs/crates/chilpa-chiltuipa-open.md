# `chilpa-chiltuipa-open`

Core crate, no terminal code; depends on `url` only. What a launch or `:open` asks to open, files and folders or an https music link, checked before anything is read, and `plain`, which cleans a text from outside for a notice ([README](../../crates/chilpa-chiltuipa-open/README.md)). The terminal part is `crates/chiltuipa/src/app/open.rs`; the files are read and the link resolved through `chilpa-api`.

## Dependencies

`chilpa-chiltuipa-open` reads a pasted or launched music link with `url` 2, the crate Chilpa's own `Cargo.lock` holds (2.5.8 there; this repository's lock may be newer), so it adds no package to Chilpa's lock. The parser also gives the link back in plain ASCII, which is why it is used and not a hand-written check. Its fuzz target (`crates/chilpa-chiltuipa-open/fuzz/`) uses `libfuzzer-sys` in a workspace of its own, like the one of `chilpa-chiltuipa-remote`.
