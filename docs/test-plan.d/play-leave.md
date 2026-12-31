order: 74
risk: The music runs out hours after the window closed, or leaving takes long on a large library, or a window that comes back queues the theme twice or starts it again, or a song comes twice before all were played, or a blocked song is queued
test: `tests/play_leave.rs` with a real background player as the window's client (a day of a theme queued on leaving, no song twice in a round, a Song Swarm's next lists, also for a window that goes before the library was read for the first one, the window that comes back knows the theme and queues nothing, nothing queued without an endless play); the same test red without the change
where: `cargo test --locked`
state: exists; leaving is measured by hand on a large library (see the pull request); a real logout of a desktop session was not tested
