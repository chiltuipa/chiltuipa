order: 323
risk: The player's engine on Chilpa's facade loses an entry's key when the queue is moved, shuffled or has one of two equal songs removed, starts at the wrong place, pretends to move or remove the entry that plays, reads a queue of 10 000 entries again at every look, loses the queue on a save, or cannot play a file that is not in the library
test: `crates/chiltuipa/tests/player_engine.rs` on a real facade in a temporary profile with generated WAV files and the file output (no sound device): `PlayTracks` starts where told, keys stay over remove, move, shuffle, enqueue next and later, next and later with nothing playing do not start it, the entry that plays is refused, the queue and place survive a save and a new engine, a `path:` file outside the library plays and has text, and a 10 000-entry queue is read once and not again while nothing changes
where: CI (`cargo test -p chiltuipa --test player_engine --locked`)
state: exists
