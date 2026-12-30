order: 53
risk: A folder of the library cannot be listed, opened, added, read again or taken out; a file is changed or moved by it; a folder leaves the library without a real answer; a reading that was cut off blocks every other one
test: `tests/folders.rs`: the page by `T` and `:folders`, a record opened and left, a song played, a second folder added with `a`, a rescan refused while one runs, `r` reading one folder and `R` reading all, `s` cycling a folder's scan schedule (shared via `library.scanPolicies`), missing song wording and Enter notice, replacing a file under another extension keeps marks on the original row, the question before a folder is taken out (early, held and mouse answers), every file with its bytes and time as before, a program ended in the middle of a reading, an unreachable or empty mount point drops nothing; `tests/pages_together.rs`; part E of the everyday script
where: `cargo test --locked`
state: exists
