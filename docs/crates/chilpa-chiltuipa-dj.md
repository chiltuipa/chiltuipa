# `chilpa-chiltuipa-dj`

The two texts the parts of DJ mode share: `SongNotes` (what was found out about a song) and `MixSheet` (what the mixer shall do), JSON with a version, checked when read and when written. No files, no sound, no terminal code; [README](../../crates/chilpa-chiltuipa-dj/README.md). Used by [`chilpa-chiltuipa-dj-stream`](chilpa-chiltuipa-dj-stream.md).

## Dependencies

The notes of a song and the sheet of the mixer are JSON, read and written with `serde` (derive) and `serde_json`, both in Chilpa's `Cargo.lock` already. The crate switches on the feature `float_roundtrip` of `serde_json`, which brings no further crate: without it a time can come back one step of a 64-bit number beside the one that was written, and the same sheet has to give the same samples. The feature makes reading numbers slower, in every crate that is built together with this one; today that is `chiltuipa-dj` only.

`proptest` is for its tests only.
