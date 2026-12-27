order: 410
risk: Roon MOO framing panics, overflows, leaks tokens in Debug or errors, or lets control characters through
test: `crates/chilpa-roon/tests/framing.rs` and `text.rs` (round trips, 20000 random and mutated frames, every prefix, 21 refusals, hostile sizes, escape codes, token not in Debug)
where: `cargo test --locked -p chilpa-roon`
state: partial: framing only; no WebSocket, no simulated core, no real Roon core tested
