order: 57
risk: A live radio station shows the wrong cover or a late picture on the next song, shows a wrong artist photo for a homonym, keeps asking online when offline or online lookups are off, fetches an unsafe station logo, or announces drawings to a screen reader
test: `crates/chilpa-chiltuipa-radio/src/now_playing.rs` unit tests, `crates/chiltuipa/src/app/radio_cover.rs` unit tests, and `crates/chiltuipa/tests/radio_cover.rs` (local `127.0.0.1` server for directory `favicon` and logo fetch: fetches once and caches, rejects SVG and unsafe URLs, refuses offline; exact library lookup via real `QueryWorker`; late answers tied to song key never land on next song; misses remembered; ads/news/jingles force radio; `h`/`l` cycling and album+year display in immersive view; screen reader output unchanged)
where: `cargo test --locked`
state: exists
