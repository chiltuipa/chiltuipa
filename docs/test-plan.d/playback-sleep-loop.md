order: 122
risk: The sleep timer does not stop playback (a record started after it was set plays on all night), `:sleep off` leaves it running, the time left is redrawn every second or not shown, or a loop mark is not shown or not cleared
test: `chilpa-chiltuipa-timers` unit and property tests (a timer that was set always ends in one stop, minutes round up, quiet within a minute, clocks never wrap), `tests/timers.rs` (another record after `:sleep`, the end while a command is typed, 40 columns, a loop without a song), `tests/timers_terminal.rs` (`:sleep 30`, `:loop a`, `:loop off`, `:sleep off` in a tmux pane)
where: `cargo test --locked`
state: exists
