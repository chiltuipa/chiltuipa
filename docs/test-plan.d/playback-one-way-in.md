risk: A song starts or is queued past the rule that says what may play
test: `crates/chiltuipa/tests/one_way_in.rs`: only `src/app/start.rs` may call a play or queue function of the facade; any other file is named with its line and the call (one call in the beat finder that only has the same name is let through once)
where: every pull request
state: exists
