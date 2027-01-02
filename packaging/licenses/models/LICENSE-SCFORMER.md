# SC-Former Small (4 stems) licence and attribution

Source release: `https://github.com/ZFTurbo/Music-Source-Separation-Training/releases/tag/v1.0.24`
Checkpoint: `scformer_fp16_musdb_moises_sdr_9.3759.ckpt` (SHA-256 `34e1d65708d77491012aeeda3c0a84a6e8da67bc967c75bc2fabcb7ed541f3cb`)
Config: `scformer_fp16_musdb_moises_sdr_9.3759.yaml` (SHA-256 `b266174fc1333a3335f9808293d896df8878e7a73c0435b8bd1ea85e8f77de17`)
Model key: `scnet_roformer` (alias of `sc_former`)
Packaged output: `scformer-4stem-8s-int8.onnx` (49,535,987 bytes / ~47.2 MiB, SHA-256 `d4b5e9ee3d59fa6cc438e7384174de4a8d77df413047b083a1d1bbafd2034af0`, pinned in `packaging/models.toml`)

## What the author states

From the `v1.0.24` release page ("SC-Former Small Weights"):

- **Licence**: MIT
- **Training data**: `MUSDB18HQ train + MoisesDB (340 tracks)`
- **Params**: `20.0M`
- **Size (fp16)**: `40 MB`
- **Notes**: `No test-time augmentation, inference with chunk 352800 samples (8 s), overlap 2.`

MUSDB18-HQ and MoisesDB are non-commercial research collections. Chiltuipa is free and non-commercial. Builds that avoid non-commercial training music can package `separator-small` (Spleeter 2-stems) instead.

## MIT License (ZFTurbo/Music-Source-Separation-Training)

Copyright (c) 2024 Roman Solovyev (ZFTurbo)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
