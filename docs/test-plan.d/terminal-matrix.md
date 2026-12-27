order: 210
risk: A terminal draws wrongly or reads keys differently
test: A matrix of terminals (sizes, `NO_COLOR`, `TERM=dumb`/`linux`/`xterm-mono`, ssh, tmux, kitty, xterm, foot, VTE) in `tests/terminal_matrix.rs` and on real emulators (`.github/scripts/terminal-session.sh`)
where: CI (`terminals.yml`: pseudo-terminal tests, xterm and VTE required; kitty and foot experimental)
state: partial: iTerm2, WezTerm and a real Linux console are not tested; the emulator job checks termios, exit status and log only, not modes or screen content
