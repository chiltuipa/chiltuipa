order: 51
risk: The mouse does the wrong thing, or is left on in the terminal after the window ends
test: `chilpa-chiltuipa-mouse`: unit and property tests, a fuzz target; `tests/mouse.rs` (on the test backend: click, double click, right-click menu at pointer, menu click/outside/wheel, wheel, tabs, progress line, off); `tests/mouse_pty.rs` (the program in `tmux`: real SGR reports in, the pane's mouse modes read out after quit, SIGTERM, SIGHUP and a stop)
where: `cargo test --locked` (needs `tmux`)
state: exists
