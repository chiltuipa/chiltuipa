order: 72
risk: An artist's page repeats the artist's name on every row and says nothing about the records, or the screen reader hears the name on every row (#307)
test: `tests/artist_appears.rs` (the own record without the name and with its number of songs, another artist named, with and without the screen reader mode) and the unit test of `other_artist` in `ui.rs`
where: `cargo test --locked`
state: partial: the best quality of a record is not shown, the library does not give it without a read for each row
