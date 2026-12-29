order: 70
risk: One album shown as several, a copy chosen wrongly, an album merged with another, a track lost or shown twice
test: `chilpa-chiltuipa-copies`: unit tests of the spelling and ranking rules, fixtures of tag mess, property tests (input order, each track once, no merge, no split), and a 100,000-track test in three shapes with a time bound
where: `cargo test -p chilpa-chiltuipa-copies --locked`
state: exists
