# `chilpa-chiltuipa-dj-models`

Finds the packaged model files of DJ mode, in one order of folders per system, and checks size and SHA-256 before it hands one out. For DJ mode, used by `chiltuipa` (`:dj`). No terminal code, no network; [README](../../crates/chilpa-chiltuipa-dj-models/README.md).

## Dependencies

`chilpa-chiltuipa-dj-models` uses `sha2` 0.10 (already in Chilpa's `Cargo.lock`) and nothing else to find and verify the packaged DJ model files without network access. The model binaries are never committed to git; `packaging/models.toml` lists each file's source, licence, expected size and SHA-256, `packaging/models/fetch-models.sh` fetches/converts and verifies them, and `packaging/models/build-asset.sh` bundles them into a checksummed release asset (`chiltuipa-dj-models-v1.tar.gz`).

All four model licences are MIT, and their full texts and credits sit in `packaging/licenses/models/` and are installed with the packages:

| Model id | File | Size | Licence | Upstream | Notes |
| --- | --- | --- | --- | --- | --- |
| `beats` | `small0.ckpt` | 8,451,101 B (~8.1 MiB) | MIT | [CPJKU/beat_this](https://github.com/CPJKU/beat_this) | Authors note some training music is under copyright ([text](../../packaging/licenses/models/LICENSE-BEAT-THIS.md)). |
| `voices` | `frame_mn10_strong_1.pt` | 15,537,114 B (~14.8 MiB) | MIT | [fschmid56/PretrainedSED](https://github.com/fschmid56/PretrainedSED) | Trained with AudioSet: labels CC BY 4.0, public video audio ([text](../../packaging/licenses/models/LICENSE-PRETRAINEDSED.md)). |
| `separator` | `scformer-4stem-8s-int8.onnx` | 49,535,987 bytes (~47.2 MiB) | MIT | [ZFTurbo/Music-Source-Separation-Training](https://github.com/ZFTurbo/Music-Source-Separation-Training) | Trained on MUSDB18-HQ train + MoisesDB (non-commercial research collections). Optimized by `scripts/convert-scformer.py` (`--optimize int8-loop7`, SHA-256 `d4b5e9ee3d59fa6cc438e7384174de4a8d77df413047b083a1d1bbafd2034af0`; repeatability verified from `--in-onnx`, and checkpoint export verifies the same pinned sum; [text](../../packaging/licenses/models/LICENSE-SCFORMER.md)). |
| `separator-small` | `spleeter-2stems-f16.bin` | 39,305,036 B (~37.5 MiB) | MIT | [deezer/spleeter](https://github.com/deezer/spleeter) | For computers with little memory (#526). Converted by `scripts/convert-spleeter.py` (comes with #526); both published licence statements are recorded ([text](../../packaging/licenses/models/LICENSE-SPLEETER.md)). |

On rpm and deb systems, `beats`, `voices` and `separator` ship in the separate `chiltuipa-dj-models` package, recommended by `chiltuipa` so it is installed by default once a repository carries it (COPR leaves it off until a published model release asset exists) and can be left out or removed. Arch, AppImage, Flatpak and Homebrew packages carry them inside or beside the program; the macOS and Windows downloads are made by workflows, which still need their step for it. `MIT` is already part of the licence expressions of the packages.
