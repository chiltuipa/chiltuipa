order: 265
risk: A library with odd covers, several editions, missing or broken tags, or long and unusual names crashes a page, never comes to rest, shows a row or a tile without a name, leaves the place of a cover empty without a word, or is read out with gaps
test: `tests/untidy.rs` over the generated "untidy" library (`tests/common/untidy_files.rs`): home, albums, artists and tracks at three sizes with every cell looked at for control characters, every record opened, covers that are missing, broken, odd or only inside the audio file, three editions with the cover on the hidden one, songs without a title, number, year or artist, every song by `j` in the screen reader mode, and a song with a blank title played; `tests/untidy_covers.rs`; unit tests in `untitled.rs`
where: `cargo test --locked`
state: partial: the screen reader bench and the pictures before a release do not use it yet
