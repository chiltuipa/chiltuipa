order: 220
risk: A screen reader says nothing, or garbage, for a page or a key
test: `tools/tests/screen_reader/run.sh`: Orca, speech-dispatcher writing to a file, a VTE terminal and AT-SPI in a rootless container; keys by `xdotool`, the spoken text and the terminal caret asserted for the home page, library, album, search, queue, help, command line, errors, settings, outputs, plugins, themes, lyrics, ratings, play and a list longer than the window; `tests/reader.rs` and the unit tests of `reader.rs` (what is written for each key, that all of it counts as new text, no drawing characters on any page, the usual look unchanged by `tests/views.rs`) ([screen-reader-bench.md](https://github.com/chiltuipa/chiltuipa/blob/main/docs/screen-reader-bench.md))
where: `screen-reader.yml`, nightly (not yet run on GitHub); by hand with `tools/tests/screen_reader/run.sh`
state: exists; required to pass before a release
