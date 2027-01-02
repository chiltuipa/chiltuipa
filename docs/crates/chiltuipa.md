# `chiltuipa`

The program and its library; its modules are in [architecture](../architecture.md#modules).

## Dependencies

The engine of the player (`crates/chiltuipa/src/player`) puts Chilpa's facade behind the host's `Engine` trait, so `chiltuipa` depends on `chilpa-chiltuipa-tui-player` and `chilpa-chiltuipa-remote`. They are workspace paths: nothing is downloaded. The test of the engine uses the crates `chiltuipa` has already.

DJ mode (`src/dj.rs`) uses `chilpa-chiltuipa-dj-stream` to write the mixed songs and `chilpa-chiltuipa-dj-models` to find the model files. Both are workspace paths; what they bring with them (`symphonia`, `same-file`, `rten`) is in the lock already.
