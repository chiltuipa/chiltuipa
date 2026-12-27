order: 245
risk: Radio streams, playlist files (.m3u/.pls), saved stations file, and Radio Browser search
test: URL validation (scheme, length, controls, credentials, SSRF guard), query redaction, .m3u/.pls fallback and HLS rejection, error wording, reconnect backoff, saved stations persistence, player bar Live/sign/screen reader output, directory search parsing, CLI validation
where: crates/chiltuipa/src/radio.rs, crates/chiltuipa/tests/radio.rs
state: exists
