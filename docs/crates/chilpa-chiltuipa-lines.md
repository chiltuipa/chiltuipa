# `chilpa-chiltuipa-lines`

Which sung or rapped lines of a separated song (voice and music) are worth lifting, and where a line fits over the next song ending 0.4 to 1 s before the next singer starts. Adapted from ClubCraft (MIT OR Apache-2.0). For DJ mode, not used yet. No terminal code, no external dependency (uses `chilpa-chiltuipa-beats`; `proptest` for tests only); [README](../../crates/chilpa-chiltuipa-lines/README.md).

## Dependencies

`chilpa-chiltuipa-lines` depends on `chilpa-chiltuipa-beats` (workspace path) and on no external runtime crate; `proptest` is for its tests only. Its analysis modules (`src/dsp.rs`, `src/vocals.rs`, `src/mashup.rs`) are adapted from [ClubCraft](https://github.com/beneaze/ClubCraft) (MIT OR Apache-2.0, copyright (c) 2026 The ClubCraft contributors), with both licence texts in `crates/chilpa-chiltuipa-lines/LICENSE-CLUBCRAFT-MIT` and `LICENSE-CLUBCRAFT-APACHE`. It uses an internal radix-2 forward FFT instead of `realfft` and runs sequentially instead of using `rayon`, so nothing is added to the lock beyond the crate's own entry.
