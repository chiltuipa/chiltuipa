# chilpa-chiltuipa-separate

Voice and music separator behind an exchangeable interface (`Separator`), with Spleeter 2-stems as the first model. Stereo samples at any rate between 8 kHz and 768 kHz go in; voice and music of the exact same length, channel count and sample rate come out, with `voice + music == input` (after clamping non-finite input samples to silence). A future model in 0.5.3 implements the same `Separator` trait.

This crate opens no file, asks no server, needs no GPU, carries no Python and runs entirely on the CPU. Callers pass the model bytes to `Spleeter::read`, which checks the SHA-256 before parsing.

```rust
let separator = Spleeter::read(&model_bytes)?;
let cancel = Cancel::new();
let parts = separator.separate_range(sound, start, count, &cancel)?;
// parts.voice.len() == parts.music.len() == count * 2
// parts.voice[i] + parts.music[i] == cleaned_input[i]
```

## Runner choice

Spleeter 2-stems consists of two identical 12-layer 2D U-Nets (6 `Conv2D` 5x5 stride 2, 6 `Conv2DTranspose` 5x5 stride 2, 1 dilated 4x4 `Conv2D` + sigmoid; 19.65M parameters total).

| Runner | Licence | Runtime size added | Build portability (Linux x86-64/arm64, macOS arm64, Windows) | Dependencies added | 30 s audio (4 CPU threads) | Peak RAM |
| --- | --- | --- | --- | --- | --- | --- |
| ONNX Runtime (`ort`) | MIT | ~15-25 MB shared lib | Needs prebuilt C++ binaries or CMake; complicates offline RPM/Flatpak/drop-in builds | `ort`, `ort-sys`, C++ runtime | ~0.7-0.9 s (prior #518 note) | ~1.7 GB (prior #518 note) |
| `tract-onnx` | MIT / Apache-2.0 | ~2-4 MB | Pure Rust | ~40-60 transitive crates | not benchmarked | higher |
| **Pure-Rust U-Net + `matrixmultiply` (chosen)** | MIT / Apache-2.0 | **< 100 KB** | **Pure Rust, offline, zero C/C++** | **`matrixmultiply`, `rawpointer` (+ existing `sha2`)** | **1.068 s** (baseline x86-64 SSE2, no `-C target-cpu=native`) | **241.4 MiB** |

Note: `gemm 0.19.0` was evaluated and rejected after checking its issue tracker (open runtime panic issues on CPUs without matching AVX2/F16C features) and dependency list (pulls in `paste`, `raw-cpuid`, `num-complex`, `dyn-stack`). `matrixmultiply 0.3.11` has one transitive dependency (`rawpointer`), MSRV 1.75.0, no open crash/data-loss issues, and already beats the 3 s budget by nearly 3x on baseline x86-64.

ARM64 speed has not been measured yet; run the `measure` example on ARM64 hardware to collect that figure.

## Model conversion and fp16 quantization

The conversion script `scripts/convert-spleeter.py` (development-time only, Python stdlib only) reads Deezer's release archive `v1.4.0/2stems.tar.gz` directly and writes the `CSPL` binary format:

- Source archive SHA-256 (`2stems.tar.gz`): `f3a90b39dd2874269e8b05a48a86745df897b848c61f3958efc80a39152bd692`
- Converted f32 file: 78,581,836 bytes (74.94 MiB), SHA-256 `53838434b3a1f9c20d8bf0481cefddf951a7a0850abf2f444aa75f184c8921da`
- Converted fp16 file (`spleeter-2stems-f16.bin`): **39,305,036 bytes (37.48 MiB)**, SHA-256 `6def0e6d81b9ac60dee3987112edad06cd5d7b39c338216478ffeee72b57c1f8`
- fp16 conversion stats: max abs weight 3.8665, max abs error `8.62e-4`, RMSE `1.98e-5`, 0 overflows, 7 underflows out of 19.6M weights.

Biases and BatchNorm scale/shift parameters stay in f32 (~32 KB total). Each convolution kernel is unpacked from fp16 to f32 into one reusable scratch buffer (~12.5 MiB for the largest layer).

### Parity vs original TensorFlow v1.4.0 (5 s made-up signal)

| Comparison | max_err | RMSE | SNR |
| --- | --- | --- | --- |
| Rust f32 vs TF vocals mask | `2.03e-5` | `1.81e-6` | 103.31 dB |
| Rust f32 vs TF accompaniment mask | `4.89e-6` | `1.76e-7` | 134.89 dB |
| Rust f32 vs TF soft ratio mask | `6.41e-6` | `1.63e-7` | 128.21 dB |
| Rust fp16 vs TF soft ratio mask | `4.11e-3` | `9.78e-5` | 72.66 dB |
| Rust fp16 vs f32 soft ratio mask | `4.11e-3` | `9.77e-5` | 72.67 dB |
| Rust fp16 vs f32 voice waveform | `3.34e-5` | `2.40e-6` | 95.14 dB |
| Rust fp16 vs f32 music waveform | `3.34e-5` | `2.40e-6` | 96.41 dB |

### Handling frequencies above 11 kHz

Spleeter 2-stems processes bins `0..1024` (0 to ~11.0 kHz at 44.1 kHz). Four made-up 5 s stereo cases compared `HighBand::Mute` (leave >11 kHz out of voice; all of it stays in music) against `HighBand::RepeatTop` (repeat the mean ratio mask of bins `960..1024` upwards):

| Case | Policy | Voice SDR | Music SDR | Reconstruction max err |
| --- | --- | --- | --- | --- |
| `sib_only` (voice + 13.5 kHz sibilance, bass) | `Mute` | 10.21 dB | 10.58 dB | `2.98e-8` |
| `sib_only` | `RepeatTop` | 10.59 dB | 10.96 dB | `2.98e-8` |
| `hat_only` (voice <11 kHz, hi-hat noise bursts) | `Mute` | 32.02 dB | 32.94 dB | `2.98e-8` |
| `hat_only` | `RepeatTop` | 32.02 dB | 32.94 dB | `2.98e-8` |
| `sib_and_hat` (both above 11 kHz) | `Mute` | 10.19 dB | 10.67 dB | `5.96e-8` |
| `sib_and_hat` | `RepeatTop` | 10.19 dB | 10.68 dB | `5.96e-8` |
| `inst_hf` (quiet voice <4 kHz, 14.5 kHz instrument tone) | `Mute` | **36.28 dB** | **45.91 dB** | `2.98e-8` |
| `inst_hf` | `RepeatTop` | 21.00 dB | 30.63 dB | `2.98e-8` |

`HighBand::Mute` is the default: it avoids leaking bright instruments into the voice stem (-15.28 dB penalty with `RepeatTop` on `inst_hf`), while `sib_only` differs by only 0.38 dB and `voice + music == input` holds exactly in both modes.

## Packaging the weights without bloating git

The 37.5 MiB fp16 weight file is **not** committed to git (no binary over 10 MB enters git history). Instead:

- `scripts/convert-spleeter.py` reproducibly generates `spleeter-2stems-f16.bin` from Deezer's v1.4.0 archive with SHA-256 verification.
- The release/packaging pipeline publishes `spleeter-2stems-f16.bin` as a checksummed release asset (or build-input cache) verified against `MODEL_FP16_SHA256`, and bundles it directly into every platform package so users need no download and no network.
- All unit and property tests run completely without the weight file using tiny deterministic synthetic `CSPL` models built in memory.

## Speed and memory

On a 30 s stereo 44.1 kHz made-up signal with fp16 weights (release build, x86-64 baseline):

- 1 thread: 1.237 s
- 4 threads (default): 0.979 s (1.068 s standalone process, peak RSS 241.4 MiB)
- 6 threads: 0.951 s

`music` is computed as `cleaned_input - voice`, guaranteeing `voice + music == input` within float32 rounding (`max_err <= 6e-8`).

## SC-Former Small (four parts)

Optional Cargo features `scformer-rten` (pure Rust `rten` 0.24.0, zero C/C++ libs) and `scformer-ort` (`ort` 2.0.0-rc.15 dynamic loader) run the four-part SC-Former Small checkpoint (`vocals`, `bass`, `drums`, `other`; model key `scnet_roformer`, MSST release `v1.0.24`, MIT licence) behind the same `Separator` interface and `ScFormer::separate_four`.

Export script (development-time only, no Python in the product): `scripts/convert-scformer.py`. It keeps the symmetric-Hann STFT/ISTFT outside the graph and replaces `FeatureConversion`'s `rfft`/`irfft` with exact constant orthogonal DFT matrix multiplications for a fixed chunk size (`8 s` -> `T=348`, `4 s` -> `T=176`, `2 s` -> `T=90`), using only core opset-17 ops.

All ops run natively in `rten` 0.24.0 with no missing operators. `rten` 0.24.0 does not yet load `FLOAT16` ONNX initializers, so it loads the float32 ONNX (~81.5–82.6 MB); `ort` loads the float16-weight ONNX (~41.5–42.6 MB, DFT and RoPE kept in float32).

### Exported ONNX files (not committed to git)

| File | Chunk | Frames `T` | Size | SHA-256 | PyTorch mask SNR |
| --- | --- | --- | --- | --- | --- |
| `scformer-4stem-8s.onnx` | 8 s | 348 | 82.55 MB | `990f728587ae2dea0e446c1458ba6e49b26a3ce3d04d196a3115f17fcccefcbb` | 75.50 dB |
| `scformer-4stem-4s.onnx` | 4 s | 176 | 81.70 MB | `0aaf714c36b0c2aef429031588125a09b420425b92c5233f26e69e565a5adb4a` | 81.83 dB |
| `scformer-4stem-2s.onnx` | 2 s | 90 | 81.45 MB | `92955bb1590f9af4b7f484092c0b197123d05745c7da6317b7921d9d20b967db` | 81.44 dB |
| `scformer-4stem-8s-f16.onnx` | 8 s | 348 | 42.63 MB | `bcfbfc3403425b30a8a5b7c6941d3bf7d689c34bb7f19904ad79136f2723ad5f` | 75.50 dB |
| `scformer-4stem-4s-f16.onnx` | 4 s | 176 | 41.77 MB | `fba46fa7a57a74a2cef77ad94d48c7992b0db57649fdc9196834321e6a231d9b` | 81.83 dB |
| `scformer-4stem-2s-f16.onnx` | 2 s | 90 | 41.52 MB | `c6c5cd7be7124fe153dd678a56cd2c8ce259aa306200efb06f762a2a410dfbe9` | 81.44 dB |

### Measured on 6 real 30 s mixtures (4 CPU threads, x86-64, overlap 2)

| Runner | Chunk | Voice SDR mean (min–max) | Cost vs 8 s | 30 s run (clean 1st mix) | Load | Peak RSS | Shipped executable / lib |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Spleeter 2-stems (`matrixmultiply`) | — | 11.78 dB (8.55–15.22) | — | 0.95–1.07 s | — | 241.4 MiB | < 0.1 MB added |
| `rten` 0.24.0 (fp32 ONNX) | 8 s | **16.87 dB** (13.96–20.55) | baseline | 19.75 s | 0.065 s | 862.4 MiB | **4.36 MB** stripped (5.99 MB raw) |
| `rten` 0.24.0 (fp32 ONNX) | 4 s | **16.48 dB** (13.27–20.19) | -0.39 dB | **15.44 s** (6-mix min 14.88 s) | 0.076 s | **490.6 MiB** (max 597.7) | **4.36 MB** stripped |
| `rten` 0.24.0 (fp32 ONNX) | 2 s | **15.35 dB** (12.14–19.39) | -1.52 dB | **14.33 s** (6-mix mean 15.02 s) | 0.062 s | **362.0 MiB** (max 364.3) | **4.36 MB** stripped |
| `ort` 2.0.0-rc.15 (fp16 ONNX) | 8 s | 17.89 dB (`mix_0`, matches `rten` 17.89 dB) | — | 15.93 s | 0.617 s | 4308.8 MiB (arena off: 2090.9 MiB) | 0.60 MB + 34.82 MB `.so` = 35.43 MB |
| `ort` 2.0.0-rc.15 (fp16 ONNX) | 4 s | — | — | 12.03 s | 0.560 s | 2223.2 MiB | 35.43 MB |
| `ort` 2.0.0-rc.15 (fp16 ONNX) | 2 s | — | — | 11.10 s | 0.512 s | 1263.5 MiB | 35.43 MB |

Rust 2 s core-mask parity vs PyTorch reference: `rten` **109.69 dB SNR** (`max_err 2.25e-5`, 0.461 s), `ort` **81.44 dB SNR** (`max_err 4.39e-4`, 0.372 s fp32 / 0.380 s fp16). End-to-end 2 s waveform parity of the fp16 ONNX vs PyTorch `SCFormer(wav)` is 97.72 dB SNR.

### Command-line WAV example

```sh
cargo run --release -p chilpa-chiltuipa-separate --features scformer-rten \
  --example separate_wav -- --runner rten --model scformer-4stem-4s.onnx \
  --input excerpt.wav --start 10 --duration 30 --out-dir out/ \
  --chunk-samples 176400 --threads 4
```

Writes `vocals.wav`, `bass.wav`, `drums.wav` and `other.wav` (stereo IEEE float32 WAV).

### Optimization findings (`rten` 0.24.0, 4 CPU threads)

Single 8 s chunk baseline profile (`scformer-4stem-8s.onnx`, `RTEN_TIMING=1`, 4 threads): 4108 ops in 1417 ms, max live activations 298 MB, `Conv` 33.3%, `FusedMatMul`+`MatMul` 19.0%, `Transpose` 9.0%, `Slice` 7.0%, `Mul` 6.9%, `TransformInputs` 6.3%, `Gather` 4.2%, `Add` 4.2%, `Concat`+`Split`+`Pad` 4.9%.

| Config (30 s music, 4 threads) | Model size | Voice SDR (6-mix mean) | Load | Median run (load noted) | Peak RSS |
| --- | --- | --- | --- | --- | --- |
| Baseline 8 s (border pad, overlap 2, fp32) | 82.55 MB | 16.87 dB | 0.052 s | 16.72 s (load ~2.0); 23.61 s (load ~12) | 864 MiB |
| Baseline 4 s (border pad, overlap 2, fp32) | 81.70 MB | 16.48 dB | 0.052 s | 13.24 s (load ~2.0) | 491 MiB |
| 8 s `sep_rope` + `Loop(7)` time + int8 `MatMul` (no border, step 323400, Hann fade 11025) | 49.07 MB | **17.05 dB** | 0.035 s | **5.42 s** (load 6.6); **6.62 s** (load 12.0) | 651 MiB |
| 8 s `sep_rope` + `Loop(7)` time + int8 `MatMul` (no border, step 264600, ov 1.33) | 49.07 MB | 18.79 dB (`mix_0`) | 0.038 s | 8.20 s (load 12.0) | 656 MiB |
| 4 s `sep_rope` + `Loop(7)` time + int8 `MatMul` (no border, step 163800, Hann fade 11025) | 48.56 MB | 16.43 dB | 0.050 s | **5.22 s** (load 7.6); **6.47 s** (load 12.0) | **400 MiB** |

Notes:
- **What helped:** dropping redundant border padding (10→7 chunks), overlap 1.09 with 0.25 s Hann cross-fade (7→4 chunks on 8 s), separating RoPE into even/odd linear projections (removes `Slice`/`Gather` pair-swaps; 132 dB SNR vs baseline), wrapping `dp_modules.{0..5}/time_layer` in an ONNX `Loop` over 7 frequency slices (stops `rten`'s `sort_plan` from keeping all 326 MB of attention scores live; drops peak activations 425→234 MB and RSS 921→641 MiB), int8 dynamic quantization on static-weight `MatMul` (`MatMulIntegerToFloat`, 82→49 MB; same-chunking vs fp32: vocals 42.68 dB, bass 36.78 dB, drums 38.70 dB), stage-contiguous FFT twiddles (-108 ms per 8 s chunk), skipping `resample_stereo` and `sound.cleaned()` copies when finite 44.1 kHz, direct unit-sum cross-fades without a `counter` buffer, and skipping silent chunks (`peak < 1e-6`). Running 4 chunks × 1 thread in parallel was 1.65× faster than 4× (1 chunk × 4 threads) at higher RSS; vocals-only output cuts 1-chunk runtime by ~21% (1.59 s → 1.26 s).
- **What did not help:** wrapping `decoder.2.0` conv+GLU in a frequency-sliced `Loop` (activations 234→200 MB but RSS 608→843 MiB and slower); `rten` weight prepacking on 4 s (`prepack=true` added 12–15 MiB and was slower); `MALLOC_ARENA_MAX=1` (saved ~10 MiB on 4 s to 390 MiB but slowed 5.2→8.3 s under lock contention); `ConvInteger` in `rten` 0.24.0 (2.27× faster than fp32 `Conv`, but produced ~134× scaled output / -42 dB SNR vs +13.4 dB in ONNX Runtime).
- **Open gap:** On 8 s chunks (`17.05 dB` voice SDR, 3.1–3.6× faster), peak RSS is 651 MiB rather than under 400 MiB because `rten`'s `BufferPool` retains ~234 MB peak activations plus allocator slack. On 4 s chunks, peak RSS reaches 400 MiB (390 MiB with `MALLOC_ARENA_MAX=1`) at 3.2–3.6× speed, with voice SDR 16.43 dB (-0.44 dB vs baseline 16.87 dB).

## Licence

See [LICENSE-SPLEETER.md](LICENSE-SPLEETER.md) for Deezer's MIT text, credit, and both published statements about the pre-trained weights, and [LICENSE-SCFORMER.md](LICENSE-SCFORMER.md) for Roman Solovyev's (ZFTurbo) MIT text and the author's training-data notes for SC-Former Small.
