order: 90
risk: The whole program fails in a real terminal, or plays the wrong thing
test: `tests/end_to_end.rs`: the program in a `tmux` pane, keys in, screen out, plays to Chilpa's file output; the played samples are compared with the file
where: `cargo test --locked` (needs `tmux`)
state: exists
