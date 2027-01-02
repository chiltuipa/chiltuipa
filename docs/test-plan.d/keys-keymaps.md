order: 40
risk: A key does the wrong thing in one of the three keymaps
test: `tests/keys.rs`: every action with a key is reached in each keymap; the keys Chilpa has for what is not here leave this program's own keys as they are, also when the desktop has written them down
where: `cargo test --locked`
state: exists
