# chilpa-chiltuipa-media

A media control server (MPRIS) under a name of its own. Chilpa's `chilpa-mpris` registers one fixed
name and identity, "Chilpa"; a program on top of `chilpa-api` therefore shows up as Chilpa in the
desktop's lock screen and media widget. This crate is the same interface with the bus name, the
identity and the desktop entry given by the caller, with no tray, window or sleep-inhibit code.

- **Needs:** `mpris-server` 0.10, `async-channel` and `pollster` (all in Chilpa's lock already); no
  Chilpa crate. Linux only; elsewhere `start` answers `None`.
- **Wiring:** `start(Identity { name, identity, desktop_entry }, on_command)`; tell the handle about
  the track (`set_track`), the status and position (`set_status`), the volume and seeks; do what
  `Command` says (play, pause, next, seek, volume). The program must not also start Chilpa's own
  media controls, or two names compete for the same buttons.
- **Tests:** `tests/bus.rs` starts a private session bus (`dbus-daemon`), the server on it, and
  reads and calls it with `dbus-send` from another process: the name, the identity and the desktop
  entry are the caller's, the metadata and the status follow the handle, and a Pause on the bus
  arrives as `Command::Pause`. It says so and skips where `dbus-daemon` or `dbus-send` is missing.
  `tests/busy.rs` has eight callers ask at once while the track changes: every call is answered and no
  button is lost.
