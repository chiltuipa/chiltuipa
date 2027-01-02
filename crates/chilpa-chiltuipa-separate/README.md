# chilpa-chiltuipa-separate

Voice and music separator behind an exchangeable interface (`Separator`), with Spleeter 2-stems as the first model. Stereo samples at any supported sample rate go in; voice and music of the exact same length and rate
come out, with `voice + music == input` (after clamping non-finite samples to silence and finite samples to `[-8, 8]`). A future model in 0.5.3 implements the same `Separator` trait.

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
- Packaging step (still to be done): publishing `spleeter-2stems-f16.bin` as a checksummed release asset verified against `MODEL_FP16_SHA256` and bundling it into every platform package so users need no download and no network is not wired into the release pipeline yet.
- All unit and property tests run completely without the weight file using tiny deterministic synthetic `CSPL` models built in memory.

## Speed and memory

On a 30 s stereo 44.1 kHz made-up signal with fp16 weights (release build, x86-64 baseline):

- 1 thread: 1.237 s
- 4 threads (default): 0.979 s (1.068 s standalone process, peak RSS 241.4 MiB)
- 6 threads: 0.951 s

`music` is computed as `cleaned_input - voice`, guaranteeing `voice + music == input` within float32 rounding (`max_err <= 6e-8`). Inputs longer than one 512-frame U-Net chunk (~11.89 s at 44.1 kHz) overlap adjacent chunks by 32 STFT frames (~0.74 s) and blend masks with a raised-cosine crossfade across the seam; single-chunk inputs run unchanged.

## Licence

See [LICENSE-SPLEETER.md](LICENSE-SPLEETER.md) for Deezer's MIT text, credit, and both published statements about the pre-trained weights.
