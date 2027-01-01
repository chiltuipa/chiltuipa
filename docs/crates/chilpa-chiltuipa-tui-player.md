# `chilpa-chiltuipa-tui-player`

Frontend crate, no terminal drawing, no `chilpa-api`. The player host of [#38](https://github.com/chiltuipa/chiltuipa/issues/38). One process owns sound and queue and windows are clients on the Unix socket of `chilpa-chiltuipa-remote`: accept loop, `Hello`/`Welcome`/`Refused` with the version rule, one reader thread and one writer per client, one command loop that checks ids against the model, asks an `Engine` (a trait, made on the loop thread by a factory so that it need not be `Send`; `crates/chiltuipa/src/player` puts the facade behind it) and sends the changes it observes, takes `path:` track references and `PlayTracks`, the limits (16 windows, 200 commands a second each) and the quiet period. It depends on `chilpa-chiltuipa-remote` only ([README](../../crates/chilpa-chiltuipa-tui-player/README.md)).

## Dependencies

The player host depends on `chilpa-chiltuipa-remote` (this repository) and on nothing else: no crate of Chilpa's, not even `chilpa-api`, so it adds no package to Chilpa's lock. Its tests use the standard library and the fake engine in `tests/common`.
