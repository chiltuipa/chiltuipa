order: 245
risk: Radio streams, playlist files (.m3u/.pls), saved stations file, and Radio Browser search
test: URL validation (scheme, length, controls, credentials, SSRF guard including IPv4-mapped IPv6, trailing dots, DNS and redirect hops), query redaction, .m3u/.pls fallback and HLS rejection, error wording, reconnect backoff, saved stations persistence, player bar Live/sign/screen reader output, directory search parsing, CLI validation, radio start while a library track plays
where: crates/chilpa-radio/src/lib.rs, crates/chilpa-tui-radio/src/tests.rs, crates/chiltuipa/tests/radio.rs, crates/chiltuipa/tests/reader.rs
state: exists
