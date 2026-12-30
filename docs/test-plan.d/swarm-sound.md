order: 73
risk: Acoustic similarity decoding OOMs on malformed sample rates, channel counts, or packet capacities; the cache DB is created world-readable or ignores busy timeouts; DJ scoring drops metadata or skips steering; or session leveling fails to default on
test: `chilpa-chiltuipa-sound`: decode limit unit tests (`src/decode.rs`), synthetic tone/noise/click-track feature extraction, distance/nearness bounds, and private WAL store round-trip (`tests/sound.rs`), Camelot/BPM/LUFS/skip-steering/reason-formatting DJ tests (`tests/dj.rs`), and session leveling/history/avoid-cap tests (`tests/session.rs`)
where: `cargo test -p chilpa-chiltuipa-sound --tests`
state: exists (`chilpa-chiltuipa-sound` tested; full app wiring tracked under #312)
