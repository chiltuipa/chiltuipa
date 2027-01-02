# `chilpa-chiltuipa-separate`

Voice and music separator behind an exchangeable `Separator` trait, with Spleeter 2-stems as its first model (fp16 weights, pure-Rust U-Net, exact `voice + music = input`, cancellation); for DJ mode, not used yet. No terminal code, no files, no network, no GPU, no Python; [README](../../crates/chilpa-chiltuipa-separate/README.md).

## Dependencies

It runs Spleeter 2-stems' two 12-layer 2D U-Nets using `matrixmultiply` 0.3.11 (MIT OR Apache-2.0, pure Rust BLIS-style GEMM, MSRV 1.75.0, single transitive dependency `rawpointer` 0.2.1, active upstream with no open crash or data-loss issues) and verifies the converted fp16 model file with `sha2` 0.10 (already in Chilpa's lock). `gemm` 0.19.0 was rejected due to open runtime panic issues on CPUs without matching AVX2/F16C features and heavier transitive dependencies (`paste`, `raw-cpuid`, `dyn-stack`, `num-complex`). ONNX Runtime (`ort`) was rejected because it adds 15-25 MB of C++ runtime libraries per platform and complicates offline builds.

The converted fp16 weight file (37.5 MiB) is not committed to git; see the [README](../../crates/chilpa-chiltuipa-separate/README.md) and [LICENSE-SPLEETER.md](../../crates/chilpa-chiltuipa-separate/LICENSE-SPLEETER.md).

`proptest` is for its tests only.
