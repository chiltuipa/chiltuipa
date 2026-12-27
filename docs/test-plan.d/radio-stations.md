order: 245
risk: Radio streams, playlist files (.m3u/.pls), saved stations file, and Radio Browser search
test: URL validation (scheme, length, controls, credentials, Chilpa services refused, SSRF guard with resolve-once pinning, IPv4-mapped IPv6, trailing dots, and redirect hops), query redaction and log non-UTF-8 resilience, .m3u/.pls fallback, >64 KiB live stream probe, single-fetch playlist, relay token check and non-blocking drop, reconnect 3-retry exhaustion, saved stations persistence and error reporting, player bar Live/sign/screen reader output, :detach and re-attached window controls, directory search filtering and host display, CLI validation, radio start while a library track plays
where: crates/chilpa-radio/src/lib.rs, crates/chilpa-radio/src/relay.rs, crates/chilpa-tui-radio/src/tests.rs, crates/chiltuipa/src/app/radio.rs, crates/chiltuipa/src/log.rs, crates/chiltuipa/tests/radio.rs, crates/chiltuipa/tests/reader.rs
state: exists
