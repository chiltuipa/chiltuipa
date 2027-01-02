# `chilpa-chiltuipa-beats`

Beats, the first beat of the bar and phrases of a piece of a song, each with a certainty measured on music marked by people, and how sure four bars on end are; for DJ mode, used by [`chilpa-chiltuipa-dj-stream`](chilpa-chiltuipa-dj-stream.md). Calculates a small open model whose file the caller hands in, or does without one. No terminal code, no files, no network; depends on `sha2`, on four kernel crates of `rten` and on `rayon`; [README](../../crates/chilpa-chiltuipa-beats/README.md).

## Dependencies

It checks the model file it is handed with `sha2`, as [`chilpa-chiltuipa-voices`](chilpa-chiltuipa-voices.md) does: here `small0` of [Beat This!](https://github.com/CPJKU/beat_this) (8.5 MB, code and weights MIT; some of the music it was taught with is under copyright, as its authors say). It is not in this repository, and the crate neither brings nor fetches it. `rten`, `tract`, `ort` and `candle` as full graph runners were measured with this model; the figures and the choice are in the [README of the crate](../../crates/chilpa-chiltuipa-beats/README.md#the-model).

To multiply matrices and to calculate softmax and GELU on several cores with little memory, it uses the kernel crates `rten-gemm`, `rten-simd`, `rten-tensor` and `rten-vecmath` 0.24.0 (MIT OR Apache-2.0, pulling in `rten-base` 0.24.0 and `typeid` 1.0.3) and `rayon` 1.12.0 (MIT OR Apache-2.0, pulling in `rayon-core` 1.13.0, `crossbeam-deque` 0.8.8 and `crossbeam-epoch` 0.9.21) inside a pool of its own for each call, which is gone when the call returns.

`proptest` is for its tests only. Its Fourier transform is 50 lines of its own.
