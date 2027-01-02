risk: Four bars of a song pass as sure for laying two drum tracks over each other although one of their beats is wrong
test: `chilpa-chiltuipa-beats`: unit tests of `stretch.rs` (one beat 60 ms late, one doubtful or one left out takes the certainty from every stretch it is in and from no other; fewer than sixteen beats are none), `tests/made_up.rs` (even drums are sure, a loose drummer is not), `tests/properties.rs` and `tests/network.rs` (always within its limits). By hand: the example `measure` counts right and wrong stretches in music marked by people, figures in the README
where: `cargo test --locked`; the figures by hand
state: partial: real music is not in the repository, so the figures are made by hand; in salsa a sure stretch is still wrong
