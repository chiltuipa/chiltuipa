# chilpa-chiltuipa-tui-player

The player host of [#38](https://github.com/chiltuipa/chiltuipa/issues/38): one process owns sound and
queue, and windows are clients on the Unix socket of [`chilpa-chiltuipa-remote`](../chilpa-chiltuipa-remote/README.md).
No terminal drawing and no user text. It does not depend on `chilpa-api`: the engine is the trait
`Engine` (made on the loop thread by a factory, so it need not be `Send`), and Chilpa's facade is put behind it by `crates/chiltuipa/src/player`. Tests use a fake engine
over real sockets in a temporary folder.

- **Needs:** `chilpa-chiltuipa-remote` only.
- **Entry points:** `Host::start(listener, factory, config) -> Result<Host, HostError>`, `Host::handle()`,
  `Host::has_ended()`, `Host::wait() -> HostEnd`; `HostHandle::shutdown(save)` and `HostHandle::model()`.
  `Config::new(build, player_run)` has the quiet period (`quiet`, zero is never), the limits and the poll
  times.
- **The loop:** one thread owns the engine and the state model. Frames of all windows come through one
  bounded channel, so commands run in the order they arrive. For a command it observes the engine, checks
  the ids it names against the model (a gone or no longer current id answers `Stale` and does nothing; two
  windows' `Next` for one entry move on once), calls the engine, observes again, sends the changes to every
  subscribed window, then answers the one who asked. `Query`, `Cover` and `AddLocal`
  answer `unsupported` in this version (`SetOutput` goes to the engine); topics are accepted and ignored.
- An error of `accept` (no free descriptors, no memory, a broken socket) never ends the host or the music: it is logged once and tried again after a pause of 100 ms growing to 5 s. The end saves first and then wakes the accept thread through a pipe, not through the socket path, so a path that is gone (a logout clears the runtime directory) cannot hold it up; the wait for that thread is bounded (2 s).
- A change that cannot be put on the wire is never skipped: every subscribed window gets a fresh snapshot instead, so `seq` has no gap.
- After a command that starts playing (`Play`, `Toggle`, `Next`, `Previous`, `PlayFrom`) the engine is asked every 250 ms for 3 s, also while it still says stopped.
- **Limits:** a connection has 5 seconds in all for its hello; a window that leaves 256 answers unread is closed;
  16 windows (a 17th gets `Refused` and is closed), 200 commands a second for each (`RateLimited`
  beyond), a window that sends something that is not a message, or something other than `Hello` first, or
  nothing for 5 seconds, is closed and the host goes on. A window that does not read is the writer's
  problem (fresh snapshot or cut off) and slows nobody.
- **Sleeping:** the loop waits on the channel with a timeout. The engine is asked every 250 ms while something
  plays and at most once a second otherwise; the quiet-period timer (`idle`, pure, times as arguments) says how
  long it may sleep at most. Paused counts as not playing.
- **End:** `Shutdown` from a window, `HostHandle::shutdown`, or the quiet period. The socket is removed first (no
  new window), then the engine saves (if asked), every window is told `Shutdown` and its queue is written.
- **Tests:** unit tests of `idle` and the rate limit; `tests/host.rs` (two windows in a key storm end equal to
  the host, `Next` twice advances once, a window killed in the middle of a snapshot, versions, a window that
  does not read, rubbish, the rate limit, 16 windows, the quiet period, shutdown, the polling rate).
