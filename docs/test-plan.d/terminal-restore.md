order: 250
risk: The terminal is left in raw mode or the alternate screen
test: Exit by quit command, SIGTERM, SIGHUP, SIGINT, panic (`CHILTUIPA_PANIC` with feature `terminal-tests`) and stop/continue (`Ctrl+Z`, SIGTSTP, `fg`) in `tests/terminal_restore.rs`
where: CI (`terminals.yml`)
state: partial: killed child (SIGKILL) and `bg` are not tested
