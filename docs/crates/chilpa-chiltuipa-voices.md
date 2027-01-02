# `chilpa-chiltuipa-voices`

Where somebody sings or raps in a song, when each line begins and ends, and where a change touches no word; for DJ mode, used by [`chilpa-chiltuipa-dj-stream`](chilpa-chiltuipa-dj-stream.md). Calculates a small open model whose file the caller hands in, and checks lyrics with times against the sound. No terminal code, no files, no network; depends on `sha2` only; [README](../../crates/chilpa-chiltuipa-voices/README.md).

## Dependencies

`chilpa-chiltuipa-voices` checks the model file it is handed with `sha2` 0.10 (RustCrypto, MIT OR Apache-2.0), which is in Chilpa's `Cargo.lock` through Chilpa's own crates, so it adds no package to it. `proptest` is for its tests only. The Fourier transform, the change of the sample rate and the network are a few hundred lines of its own; a library that runs any model would bring many crates for this one.

The model itself, `frame_mn10` of [PretrainedSED](https://github.com/fschmid56/PretrainedSED) (15.5 MB, code and weights MIT), is **not** committed to this repository; the crate neither brings nor fetches it. How it comes into the packages: [`chilpa-chiltuipa-dj-models`](chilpa-chiltuipa-dj-models.md). It was taught with AudioSet: labels CC BY 4.0, the sound from public videos, much of it under copyright.
