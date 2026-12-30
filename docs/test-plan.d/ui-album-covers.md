order: 74
risk: A record with a cover only in a subfolder or found at playback shows "no cover" beside the list or on tiles, a late music-server cover disappears or never retries, a remembered cover whose file is gone hides the record's picture for good, or lookups without end keep the window busy
test: `crates/chiltuipa/src/app/album_cover.rs`, `crates/chiltuipa/src/whole.rs` unit tests, and `crates/chiltuipa/tests/album_covers.rs` (preferred names `front`/`cover`/`folder`, rejection of `back`/`cd`/`disc`/`disk`/`inlay`/`booklet`, sole-image rule, depth-1 limit, persistence and forget when library gets a cover, a remembered cover that moved or is gone searched anew, also after a restart, lookups in a row not keeping the window busy, `source_cover` keeping last non-empty cover, second kitty frame after 300 ms)
where: `cargo test --locked`
state: partial (kitty over a slow connection, 50-200 KB/s, still to be tested: the second frame comes after 300 ms whatever the line does)
