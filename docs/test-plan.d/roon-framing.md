order: 410
risk: Roon MOO framing or pairing/reconnection state machine panics, overflows, leaks tokens in Debug or errors, or lets control characters through
test: `crates/chilpa-roon/tests/framing.rs`, `text.rs`, and `registry.rs` (round trips, 20000 random and mutated frames, every prefix, refusals, hostile sizes, escape codes, pairing, timeouts, backoff, 20000 random state-machine events, token not in Debug)
where: `cargo test --locked -p chilpa-roon`
state: partial: framing and registration state machine only; no WebSocket, no simulated core, no real Roon core tested
