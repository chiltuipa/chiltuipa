order: 71
risk: A key typed ahead or held says yes to a question; the keys that quit are taken by a page; a tag, a playlist name or a notice steers the terminal
test: `tests/questions.rs`: every yes/no question (delete a playlist, a setting, remove and turn on a plugin) with keys before the frame, held keys and a second question in one batch; every cell of the drawn window with escape sequences and direction marks in title, artist, error, notice and playlist name, with the screen reader mode on and off
where: `cargo test --locked`
state: exists
