# `chilpa-chiltuipa-dj-stream`

Turns a list of songs into one continuous DJ stream: the program `chiltuipa-dj` (`look`, `plan`, `play`, `run`, `pairs`, `pass`) and its library, which joins the shared format, the planner, the mixer, the beats, the voices and the speed of a song behind one `AudioSource` trait. `chiltuipa` uses its `set` module for `:dj`: it writes a set song by song as files that a player plays one behind the other. No window, no sound card, no network, no terminal code, no Chilpa crate; depends on `symphonia` and `same-file` beside our own crates; [README](../../crates/chilpa-chiltuipa-dj-stream/README.md).

## Dependencies

`chilpa-chiltuipa-dj-stream` decodes local files with `symphonia` 0.5.5 (MPL-2.0), the decoder crate of Chilpa's `chilpa-decode`, with the same codecs and formats (`flac`, `mp3`, `aac`, `adpcm`, `alac`, `pcm`, `vorbis`, `caf`, `isomp4`, `mkv`, `ogg`, `wav`, `aiff`). With `same-file` 1.0.6 (MIT OR Unlicense) it finds out whether an output is one of the input files, also through a hard link and on Windows. Both are in Chilpa's `Cargo.lock` already, so no new package comes with it.

`proptest` is for its tests only.
