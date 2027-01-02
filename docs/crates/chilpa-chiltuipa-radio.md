# `chilpa-chiltuipa-radio`

Core crate, no terminal code. Internet radio as data: station addresses, `.m3u` / `.pls` lists, saved stations, reconnect backoff, and Radio Browser search. Every hop of a public address is checked so a playlist cannot send the client to a loopback or private host ([README](../../crates/chilpa-chiltuipa-radio/README.md)). The terminal part is `chilpa-chiltuipa-tui-radio`.

## Dependencies

`chilpa-chiltuipa-radio` extracts ADTS AAC and MP3 audio from HLS MPEG-TS segments (PAT, PMT, PES) with `mpeg2ts-reader` 0.18.2 (`#![forbid(unsafe_code)]`, zero-copy, MIT/Apache-2.0, active upstream with no open bug or data-loss issues). It adds `fixedbitset` 0.5.9, `smptera-format-identifiers-rust` 0.4.0, and `four-cc` 0.3.0 (all MIT or Apache-2.0); `encoding_rs` 0.8 and `log` 0.4 are already in the lock.

`chilpa-chiltuipa-radio` decodes HE-AAC v1 (SBR), HE-AAC v2 (PS), and multi-frame ADTS AAC packets in the loopback relay with `rusty_aac` 2.3.1 (`default-features = false`, pure Rust with SIMD kernels disabled, Apache-2.0, zero transitive crates, active upstream with no open decoder or data-loss issues). Its fuzz target (`crates/chilpa-chiltuipa-radio/fuzz/`) uses `libfuzzer-sys` in its own workspace, like `chilpa-chiltuipa-remote` and `chilpa-chiltuipa-open`.

- `ogg_pager` 0.7.2 (MIT OR Apache-2.0, already in the workspace lock) parses Ogg page headers and verifies CRC-32 checksums for chained Ogg radio streams.
- `rusty_vorbis` 0.6.0 (`default-features = false`, Apache-2.0, zero transitive crates), `oxideav-opus` 0.1.4 (`default-features = false`, MIT, zero transitive crates, active `OxideAV/oxideav-opus` repo with 0 open issues), and `rusty_flac` 0.7.1 (`default-features = false`, `features = ["libm"]`, Apache-2.0, `libm` already in lock) decode chained Ogg Vorbis, Opus, and Ogg FLAC logical bitstreams in pure Rust (`chiltuipa` uses the same four pure-Rust crates as dev-dependencies for E2E fixture generation).
- `mp4-atom` 0.18.0 (MIT OR Apache-2.0, zero new transitive crates; `pastey`, `thiserror`, `num`, `tracing`, `derive_more` already at exact versions in lock) parses fragmented MP4 (`moov`/`moof`/`mp4a`/`fLaC`/`dfLa`) boxes over bounded slice views for HLS fMP4 AAC and lossless FLAC streams.
