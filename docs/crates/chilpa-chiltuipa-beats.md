# `chilpa-chiltuipa-beats`

Beats, the first beat of the bar and phrases of a piece of a song, each with a certainty measured on music marked by people; for DJ mode, not used yet. Calculates a small open model whose file the caller hands in, or does without one. No terminal code, no files, no network; depends on `sha2` only; [README](../../crates/chilpa-chiltuipa-beats/README.md).

## Dependencies

It checks the model file it is handed with `sha2`, as [`chilpa-chiltuipa-voices`](chilpa-chiltuipa-voices.md) does: here `small0` of [Beat This!](https://github.com/CPJKU/beat_this) (8.5 MB, code and weights MIT; some of the music it was taught with is under copyright, as its authors say). It is **not** committed to this repository, and the crate neither brings nor fetches it. How it comes into the packages: [`chilpa-chiltuipa-dj-models`](chilpa-chiltuipa-dj-models.md). `rten`, `tract`, `ort` and `candle` were measured with this model; the figures and the choice are in the [README of the crate](../../crates/chilpa-chiltuipa-beats/README.md#the-model).

`proptest` is for its tests only. Its Fourier transform is 50 lines of its own.
