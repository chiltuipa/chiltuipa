order: 31
risk: The queue page edits wrongly: a move lands on the wrong row, the playing row moves, a removed row comes back in the wrong place on undo, the cursor leaves the row, the playing time is missing
test: `tests/queue_edit.rs`: plays an album, moves, removes, plays next and undoes on the queue page, and checks order, cursor and the "songs" line; also the refusal notices (empty queue, playing row, already first or last), undo after a replace, and that n, J and K are left to the keymap. Not reached by any test: the notice "The queue could not be changed" (three branches where the facade refuses a row action, which cannot be provoked after the page re-reads the queue) and "Play a song to edit what comes next" (the harness does not play a queue to its end); the tmux proof comment on PR 153 shows the second one on a finished queue, and nothing shows the first
where: `cargo test --locked`
state: exists, two notices untested
