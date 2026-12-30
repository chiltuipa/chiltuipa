order: 74
risk: A record with a cover only in a subfolder or found at playback shows "no cover" beside the list or on tiles, a late music-server cover disappears or never retries, or kitty misses the second frame over a slow connection
test: `crates/chiltuipa/src/app/album_cover.rs`, `crates/chiltuipa/src/whole.rs` unit tests, and `crates/chiltuipa/tests/album_covers.rs` (preferred names `front`/`cover`/`folder`, rejection of `back`/`cd`/`disc`/`disk`/`inlay`/`booklet`, sole-image rule, depth-1 limit, persistence and forget when library gets a cover, `source_cover` keeping last non-empty cover, `Again` query-reply trigger and 300 ms fallback)
where: `cargo test --locked`
state: exists
