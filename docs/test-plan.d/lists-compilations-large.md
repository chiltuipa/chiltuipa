order: 72
risk: A large library finds its compilations late or never, the list waits for the reading, or the cursor jumps when a compilation joins or the library changes
test: `torn::tests` (a group beyond the old 3,000 songs is found, slices of any size give one answer, the order of arrival does not matter), `tests/compilations_slices.rs` and `tests/compilations_join.rs` (list shown before the reading ends, the cursor on an album behind a compilation that joins, same list for any slice, a library that changes keeps its compilations joined), `tests/compilations_bench.rs` (100,000 songs on a real Navidrome)
where: `cargo test --locked`; the bench by hand
state: exists
