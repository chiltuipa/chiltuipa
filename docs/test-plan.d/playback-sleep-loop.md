order: 122
risk: The sleep timer does not stop playback (a record started after it was set plays on all night), `:sleep off` leaves it running, `:stopafter` or `:sleep end` drops the queue, fails to reset, loses to repeat, or is silent to screen readers, the time left is redrawn every second or not shown, or a loop mark is not shown or not cleared
test: `chilpa-chiltuipa-timers` unit and property tests (a timer that was set always ends in one stop, minutes round up, quiet within a minute, clocks never wrap), `chilpa-chiltuipa-tui-player` `envelope` (`Cmd::StopAfter`), `tests/timers.rs` (another record after `:sleep`, the end while a command is typed, 40 columns, a loop without a song, `:stopafter` and `:sleep end` toggle/status/queue preservation/repeat interaction/auto-reset, the toggle said once to a screen reader), `tests/timers_terminal.rs` (`:sleep 30`, `:loop a`, `:loop off`, `:sleep off` in a tmux pane)
where: `cargo test --locked`
state: exists
