# `chiltuipa`

The program and its library; its modules are in [architecture](../architecture.md#modules).

## Dependencies

The engine of the player (`crates/chiltuipa/src/player`) puts Chilpa's facade behind the host's `Engine` trait, so `chiltuipa` depends on `chilpa-chiltuipa-tui-player` and `chilpa-chiltuipa-remote`. They are workspace paths: nothing is downloaded. The test of the engine uses the crates `chiltuipa` has already.
