order: 52
risk: Playing a playlist, album or artist directly from a list, paging keys in the servers page and playlist picker, Tab/BackTab group jumps, live refresh of an open playlist list, and server playlist refusal/late notices
test: `tests/list_keys.rs`, `tests/player_window.rs`, `chilpa-chiltuipa-serverlist`, `chilpa-chiltuipa-tui-serverlist`, `chilpa-chiltuipa-playlists`: `y` plays playlists, smart playlists, albums and artists and appears in the key line; arrows, Page Up/Down, Home and End work across lists and keymaps and in the servers page and playlist picker; Tab/BackTab jump groups in search; an open playlist manager refreshes on external playlist creation without idle redraws; deleting or adding to a server playlist shows the refusal or late notice
where: `cargo test --locked`
state: exists
