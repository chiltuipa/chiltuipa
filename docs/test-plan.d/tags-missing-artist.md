order: 60
risk: A song with a placeholder artist tag ignores its album's single artist or borrows "Various Artists"
test: `crates/chiltuipa/tests/missing_artist.rs` and `missing_artist::tests` in `crates/chiltuipa/src/missing_artist.rs`
where: `cargo test --locked -p chiltuipa --test missing_artist`
state: exists
