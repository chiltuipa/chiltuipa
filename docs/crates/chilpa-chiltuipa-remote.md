# `chilpa-chiltuipa-remote`

Core crate, no terminal code, no Chilpa crate. The control protocol of the player process of [#38](https://github.com/chiltuipa/chiltuipa/issues/38): JSON messages, length-prefixed frames, limits and the version rule, the state model and the mirror (snapshot plus changes, stable item ids, stale answers; and the Unix socket transport with one writer thread per client). It depends on `serde`, `serde_json`, `base64` and, on Unix, `libc`, all in Chilpa's lock ([README](../../crates/chilpa-chiltuipa-remote/README.md)).

## Dependencies

The protocol crate of #38 reads and writes JSON messages with `serde` (derive) and `serde_json`, and checks the cover pieces, which travel as base64 text, with `base64` 0.22. All three are in Chilpa's `Cargo.lock` (`base64` at 0.22.1, one of its two versions), so they add no package to it. `libc` (0.2.189 in the lock, licence MIT OR Apache-2.0, already there through other crates, Unix only) is used for the uid of the peer of a socket (`SO_PEERCRED` on Linux, `getpeereid` elsewhere), the effective uid of the process and the lock of the tests, which `std` does not offer on stable.

`proptest` is for its tests only (`tests/model.rs`). Its fuzz targets (`crates/chilpa-chiltuipa-remote/fuzz/`, a workspace of its own with its own lock file, as cargo-fuzz wants) use `libfuzzer-sys`; that crate is not in the root lock, is not linked into any program and is not part of the copy-into-Chilpa build.
