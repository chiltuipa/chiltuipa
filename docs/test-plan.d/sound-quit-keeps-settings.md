order: 72
risk: A setting changed just before quitting (volume, infinite play) is lost because Chilpa writes it from a thread of its own (#208)
test: `tests/quit_keeps_settings.rs`: the real program in a terminal (tmux), a new profile for each round; a volume and infinite play are set, then the program ends by `:q`, Ctrl+Q, a closed terminal (SIGHUP) and a stop from outside (SIGTERM); a shim makes every fsync take 250 ms so the result does not depend on the speed of the machine; the next start must show the volume and the file must hold the switch. Needs a C compiler (`cc`) and tmux, and fails without them
where: `cargo test --locked` (the test job of CI)
state: exists
