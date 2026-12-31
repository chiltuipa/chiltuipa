risk: What one part of DJ mode writes another reads differently: a time comes back changed, a misspelt field or a later version is passed over, a time out of order or behind the end of a song reaches the mixer, or a sheet with silence between two songs is taken
test: `chilpa-chiltuipa-dj`: `tests/properties.rs` (any notes and sheets come back as they were written, a field more anywhere, another version, times out of order or behind the end, any numbers, broken texts, no silence in a sheet that is taken), `tests/notes.rs` and `tests/sheet.rs` (each check with its message, the texts of the README), unit tests of the gain and speed lines
where: `cargo test -p chilpa-chiltuipa-dj --locked`
state: exists
