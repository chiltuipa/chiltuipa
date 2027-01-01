# DJ model licences and credits

The files in this directory are packaged alongside the DJ models (and listed in `docs/dependencies.md`). The model weights themselves are not committed to git; see `packaging/models.toml`.

| Model id | File | Size | Licence | Upstream | Licence text |
| --- | --- | --- | --- | --- | --- |
| `beats` | `small0.ckpt` | 8,451,101 B (~8.1 MiB) | MIT | CPJKU/beat_this | [LICENSE-BEAT-THIS.md](LICENSE-BEAT-THIS.md) |
| `voices` | `frame_mn10_strong_1.pt` | 15,537,114 B (~14.8 MiB) | MIT | fschmid56/PretrainedSED | [LICENSE-PRETRAINEDSED.md](LICENSE-PRETRAINEDSED.md) |
| `separator` | `scformer-4stem-8s-int8.onnx` | ~49.07 MB (~47 MiB, pending exact pin) | MIT | ZFTurbo/Music-Source-Separation-Training | [LICENSE-SCFORMER.md](LICENSE-SCFORMER.md) |
| `separator-small` | `spleeter-2stems-f16.bin` | 39,305,036 B (~37.5 MiB) | MIT | deezer/spleeter | [LICENSE-SPLEETER.md](LICENSE-SPLEETER.md) |

`beats`, `voices` and `separator` form the default bundle (`chiltuipa-dj-models`). `separator-small` (Spleeter 2-stems, from pull request #526) is for computers with little memory.

Note: pull request #539 updates the Rust crate licence expression fields in `packaging/rpm/chiltuipa.spec`, `packaging/inside/deb.sh`, `packaging/aur/PKGBUILD`, `packaging/aur/.SRCINFO`, `packaging/flatpak/io.github.chiltuipa.Chiltuipa.metainfo.xml` and `packaging/homebrew/chiltuipa.rb`. All four models are under `MIT`, which is already included in those licence expressions.
