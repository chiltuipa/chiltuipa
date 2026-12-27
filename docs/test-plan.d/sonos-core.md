order: 420
risk: Sonos speaker discovery, description parsing, SOAP or HTTP client panics, hangs, allows spoofing, or lets control characters through
test: `crates/chilpa-sonos/tests/discovery.rs` and `props.rs` against a simulated loopback speaker (spoofed location, mismatched device, slow/endless/huge replies, chunked answers, random/damaged XML)
where: `cargo test --locked -p chilpa-sonos`
state: partial: loopback simulated speaker only; no real Sonos hardware, no S1, no IPv6
