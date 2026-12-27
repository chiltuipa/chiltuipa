order: 364
risk: A record blocked on the Discover shelf stays there on a busy machine, because the library was read just before the blacklist change was written
test: `tests/home_discover.rs` `what_chilpa_hides_by_album_or_genre...`, started 24 times at once in 9 rounds: 37 of 216 failed before the repair, 0 of 216 after
where: `cargo test --locked`
state: exists
