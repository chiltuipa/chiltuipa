# Dependencies

This page describes the root workspace: `Cargo.toml`, `Cargo.lock` and `deny.toml` at the
repository root. `scripts/setup.sh` and `scripts/patches/` do the same job inside a Chilpa clone and are still
used by the packaging. The CI job `pin agrees` checks that the commit named below is the same in
every place that names it (see [Moving the pin](#moving-the-pin)).

## chilpa-api, pinned

Chiltuipa uses one crate of [Chilpa](https://github.com/vicrodh/chilpa): `chilpa-api`, the
facade that decides what plays and what each key means. It is not published on crates.io, so it
is a git dependency in the root `Cargo.toml`, at one commit (`rev`), with its version named as a
check:

    chilpa-api = { git = "https://github.com/vicrodh/chilpa", rev = "67dfb086", version = "0.1.6" }

Two more crates of the same commit are named, `chilpa-i18n` and `chilpa-stream`: the first for the texts, the second for the one value that holds the listener's network choices (`network::Policy`), which `crates/chiltuipa/src/services.rs` uses to keep the program away from Chilpa's own online services. They are the crates `chilpa-api` already builds, at the same `rev`.

Chiltuipa's default feature `bundled-opus` builds Chilpa's Opus decoder from source, as Chilpa's own crates do, so no system libopus is needed; a packager who wants the system's builds with `--no-default-features`.

A commit, not a branch, so that a build is the same tomorrow and a change in Chilpa does not
reach this project unseen. The commit is the one the packages are built against.
`deny.toml` allows exactly one git source, Chilpa's repository.

## The five `[patch.crates-io]` lines

Chilpa vendors patched copies of five crates and names them in its own `[patch.crates-io]`:
`oxideav-core`, `symphonia-format-isomp4`, `symphonia-format-ogg`, `rupnp` and `ureq-proto`.
Cargo reads `[patch]` only from the root of the workspace being built, not from a dependency, so
the same five lines are in this repository's root `Cargo.toml`, pointing at the same Chilpa
commit. They mirror Chilpa's and must be kept in step: when the pin moves, compare them with
Chilpa's `Cargo.toml` at the new commit, and add, drop or move lines to match. A missing line
builds with the unpatched crate from crates.io, which may compile and behave differently, so check
the list on every move.

## Cargo.lock

`Cargo.lock` is committed and every build and test uses `--locked`. It started from Chilpa's own
lock file at the pinned commit, so the crates are the versions Chilpa builds and tests with, with
this crate's own dependencies added. Crates that could move inside the version range chilpa-api
asks for were updated for advisories; the rest are in `deny.toml`.

## Moving the pin

The CI job `pin agrees` fails unless the same commit is named everywhere below and the patch
still applies, so all of these move together:

1. Choose the Chilpa commit. Read what changed in `chilpa-api` since the old one.
2. Change the `rev` in the root `Cargo.toml`: on the `chilpa-api`, `chilpa-i18n` and `chilpa-stream` lines and on each of the five
   `[patch.crates-io]` lines (eight in all), and the `version` if it changed.
3. Change the commit in `scripts/setup.sh` (`git checkout --quiet <rev>`).
4. Update the lock file from Chilpa's lock at the new commit, then run `cargo update` only for
   the crates `cargo deny` names. The `chilpa-api` entry in `Cargo.lock` must read
   `chilpa?rev=<rev>#<rev>`.
5. Check that the patch in `scripts/patches/` still applies to the new commit
   (`git apply --check` in a Chilpa clone at that commit); refresh it if not.
6. Remove from `deny.toml` every advisory the new lock no longer has.
7. Update the commit named in the README's last lines (the line ``Chilpa commit `<rev>` ``).
7a. The number of the library version in `crates/chiltuipa/src/overlay.rs` (`SCHEMA_WE_NEED`) is Chilpa's `chilpa_library::schema::VERSION` at the new commit (`crates/chilpa-library/src/schema.rs`); the job `pin agrees` fails when they differ. chiltuipa does not depend on `chilpa-library` directly (the drop-in rule), so the number is kept here and checked there.
8. Build, run `cargo test --locked` and `cargo deny check`, and run the packaging proof.
9. One pull request, with the old and new commit in the description.

## Why deny.toml ignores some advisories

`cargo deny` checks the RustSec database on every pull request. Chilpa's own lock holds some
crate versions with advisories that cannot be moved inside the version range `chilpa-api` asks
for (for example a major version of a decompression or database crate), or that have no fix yet.
Each is ignored by its identifier in `deny.toml`, with the reasons in the comment above the list.
Chiltuipa installs plugins through `chilpa-api`: a local ZIP (`install_local`) and catalogue
downloads. Chilpa's `plugin_package.rs` at the pin checks every file name, applies size limits,
and does not call `ZipArchive::extract`. For a local file the checksum is computed and is not
compared with a catalogue. The zip advisories wait for a newer Chilpa. Every ignore is
removed when the pin moves to a Chilpa that has moved off that version. A new advisory that is
not in the list fails the check; it is not added to the list without a reason written beside it.

## `serde`, `serde_json`, `base64` and `libc`, for `chilpa-chiltuipa-remote`

The protocol crate of #38 reads and writes JSON messages with `serde` (derive) and `serde_json`, and checks the cover pieces, which travel as base64 text, with `base64` 0.22. All three are in Chilpa's `Cargo.lock` (`base64` at 0.22.1, one of its two versions), so they add nothing to the patch. `libc` (0.2.189 in the lock, licence MIT OR Apache-2.0, already there through other crates, Unix only) is used for the uid of the peer of a socket (`SO_PEERCRED` on Linux, `getpeereid` elsewhere), the effective uid of the process and the lock of the tests, which `std` does not offer on stable; it adds one line to the crate's entry in the lock and in the patch. The tests use `proptest`, as `chilpa-chiltuipa-copies` does, so the patch adds nothing for them either.

## `serde` and `serde_json`, for `chilpa-chiltuipa-dj`

The notes of a song and the sheet of the mixer are JSON, read and written with `serde` (derive) and `serde_json`, both in Chilpa's `Cargo.lock` already. The crate switches on the feature `float_roundtrip` of `serde_json`, which brings no further crate: without it a time can come back one step of a 64-bit number beside the one that was written, and the same sheet has to give the same samples. The feature makes reading numbers slower, in every crate that is built together with this one; today no program is. `proptest` is a dev-dependency, as for `chilpa-chiltuipa-copies`. The patch gets the crate's own lock entry and nothing else.

## `chilpa-chiltuipa-tui-player`

The player host depends on `chilpa-chiltuipa-remote` (this repository) and on nothing else: no crate of Chilpa's, not even `chilpa-api`, so it adds nothing to Chilpa's lock and only its own entry to the patch. Its tests use the standard library and the fake engine in `tests/common`.

## `chilpa-chiltuipa-tui-player` and `chilpa-chiltuipa-remote`, for `chiltuipa`

The engine of the player (`crates/chiltuipa/src/player`) puts Chilpa's facade behind the host's `Engine` trait, so `chiltuipa` now depends on the two crates of this repository. They are workspace paths: nothing is downloaded, nothing of Chilpa's lock changes except the two lines in the `chiltuipa` entry of the patch (and of this repository's lock). The test of the engine uses the crates `chiltuipa` has already.

## `proptest`, for the tests of `chilpa-chiltuipa-copies`, `chilpa-chiltuipa-playlists`, `chilpa-chiltuipa-ratings`, `chilpa-chiltuipa-mouse`, `chilpa-chiltuipa-timers` and `chilpa-chiltuipa-remote`

`chilpa-chiltuipa-copies`, `chilpa-chiltuipa-playlists`, `chilpa-chiltuipa-ratings` and `chilpa-chiltuipa-mouse` have no dependency, but their property tests use `proptest` 1 (a dev-dependency). Chilpa's `Cargo.lock` does not hold it. It enters this repository's `Cargo.lock` with the crates it needs that Chilpa does not lock (see the `Cargo.lock` diff of the pull request), and the patch in `scripts/patches/` adds the same packages to Chilpa's lock in the copy-into-Chilpa build. It is kept in the patch because the crate's tests must run there as well (the drop-in job runs `cargo test` for the crate). It is a dev-dependency only: it is not linked into any program. If Chilpa refuses it, the property tests go and the crate stays; the other tests do not need it. The licences are MIT or Apache-2.0, checked by `cargo deny` in CI.

`chilpa-chiltuipa-mix` has no dependency; it uses `proptest` as a dev-dependency only, as `chilpa-chiltuipa-copies` does, so it adds nothing to the patch but its own lock entry.

`chilpa-chiltuipa-beats` uses `proptest` for its tests only, too. Its Fourier transform is 50 lines of its own; `sha2` is explained below.

`chilpa-chiltuipa-dj-plan` too: no dependency, and `proptest` for its tests only.

`chilpa-chiltuipa-tempo` too: no dependency, and `proptest` for its tests only. Signalsmith Stretch, `timestretch` and Bungee were measured against it; why none of them was taken is in its [README](../crates/chilpa-chiltuipa-tempo/README.md#why-not-a-library).

`chilpa-chiltuipa-dj-judge` reads three times from a mix sheet with `serde_json` 1, which Chilpa's lock holds already. For its tests it uses `proptest`, and `chilpa-chiltuipa-mixer` as one of the candidates it judges. It plays the clips of the blind test through a program that is on the computer (`pw-play`, `aplay` and so on), so no crate for sound comes with it.

`chilpa-chiltuipa-remote` uses `proptest` in the same way (dev-dependency, `tests/model.rs`), already in the lock and the patch through `chilpa-chiltuipa-copies`. Its fuzz targets (`crates/chilpa-chiltuipa-remote/fuzz/`, a workspace of its own with its own lock file, as cargo-fuzz wants) use `libfuzzer-sys`; that crate is not in the root lock, is not linked into any program and is not part of the copy-into-Chilpa build.

## `sha2`, and the model of `chilpa-chiltuipa-voices`

`chilpa-chiltuipa-voices` checks the model file it is handed with `sha2` 0.10 (RustCrypto, MIT OR Apache-2.0), which is in Chilpa's `Cargo.lock` through Chilpa's own crates, so the patch adds only the crate's own entry. `proptest` is for its tests only. The Fourier transform, the change of the sample rate and the network are a few hundred lines of its own; a library that runs any model would bring many crates for this one.

The model itself, `frame_mn10` of [PretrainedSED](https://github.com/fschmid56/PretrainedSED) (15.5 MB, code and weights MIT), is **not** in this repository or in a package, and nothing here fetches it. It was taught with AudioSet: labels CC BY 4.0, the sound from public videos, much of it under copyright. Whoever builds the download asks the listener first.

`chilpa-chiltuipa-beats` uses `sha2` in the same way, for `small0` of [Beat This!](https://github.com/CPJKU/beat_this) (8.5 MB, code and weights MIT; some of the music it was taught with is under copyright, as its authors say). It is not in this repository, and the crate neither brings nor fetches it. `rten`, `tract`, `ort` and `candle` were measured with this model; the figures and the choice are in the [README of the crate](../crates/chilpa-chiltuipa-beats/README.md#the-model).

## `chilpa-i18n`, for the settings page

`chilpa-chiltuipa-settings` and `chiltuipa` call `chilpa_i18n::t()` and `t_args()` for their texts, as Chilpa's own crates do. It is a git dependency on the same Chilpa commit as `chilpa-api` (the pin check counts it), it is in Chilpa's `Cargo.lock`, and its licence is MIT, the same as Chilpa's.

## `url`, for `chilpa-chiltuipa-open`

`chilpa-chiltuipa-open` reads a pasted or launched music link with `url` 2, the crate Chilpa's own `Cargo.lock` holds (2.5.8 there; this repository's lock may be newer), so the patch adds only the `chilpa-chiltuipa-open` entry. The parser also gives the link back in plain ASCII, which is why it is used and not a hand-written check. Its fuzz target (`crates/chilpa-chiltuipa-open/fuzz/`) uses `libfuzzer-sys` in a workspace of its own, like the one of `chilpa-chiltuipa-remote`.

## `mpeg2ts-reader`, for `chilpa-chiltuipa-radio`

`chilpa-chiltuipa-radio` extracts ADTS AAC and MP3 audio from HLS MPEG-TS segments (PAT, PMT, PES) with `mpeg2ts-reader` 0.18.2 (`#![forbid(unsafe_code)]`, zero-copy, MIT/Apache-2.0, active upstream with no open bug or data-loss issues). It adds `fixedbitset` 0.5.9, `smptera-format-identifiers-rust` 0.4.0, and `four-cc` 0.3.0 (all MIT or Apache-2.0); `encoding_rs` 0.8 and `log` 0.4 are already in the lock. The lock patch `scripts/patches/0002-lock.patch` carries the same four packages for the copy-into-Chilpa build.

## `rusty_aac`, for `chilpa-chiltuipa-radio`

`chilpa-chiltuipa-radio` decodes HE-AAC v1 (SBR), HE-AAC v2 (PS), and multi-frame ADTS AAC packets in the loopback relay with `rusty_aac` 2.3.1 (`default-features = false`, pure Rust with SIMD kernels disabled, Apache-2.0, zero transitive crates, active upstream with no open decoder or data-loss issues). Its fuzz target (`crates/chilpa-chiltuipa-radio/fuzz/`) uses `libfuzzer-sys` in its own workspace, like `chilpa-chiltuipa-remote` and `chilpa-chiltuipa-open`. The lock patch `scripts/patches/0002-lock.patch` carries `rusty_aac` 2.3.1 for the copy-into-Chilpa build.

## `ogg_pager`, `rusty_vorbis`, `oxideav-opus`, `rusty_flac`, and `mp4-atom`, for `chilpa-chiltuipa-radio`

- `ogg_pager` 0.7.2 (MIT OR Apache-2.0, already in the workspace lock) parses Ogg page headers and verifies CRC-32 checksums for chained Ogg radio streams.
- `rusty_vorbis` 0.6.0 (`default-features = false`, Apache-2.0, zero transitive crates), `oxideav-opus` 0.1.4 (`default-features = false`, MIT, zero transitive crates, active `OxideAV/oxideav-opus` repo with 0 open issues), and `rusty_flac` 0.7.1 (`default-features = false`, `features = ["libm"]`, Apache-2.0, `libm` already in lock) decode chained Ogg Vorbis, Opus, and Ogg FLAC logical bitstreams in pure Rust (`chiltuipa` uses the same four pure-Rust crates as dev-dependencies for E2E fixture generation).
- `mp4-atom` 0.18.0 (MIT OR Apache-2.0, zero new transitive crates; `pastey`, `thiserror`, `num`, `tracing`, `derive_more` already at exact versions in lock) parses fragmented MP4 (`moov`/`moof`/`mp4a`/`fLaC`/`dfLa`) boxes over bounded slice views for HLS fMP4 AAC and lossless FLAC streams.

## Package licence fields and MPL-2.0 source files

The root workspace manifest (`Cargo.toml`) sets `license = "MIT"` for this repository's own source files. Shipped packages link crates under additional licences, so every package licence field carries the SPDX expression computed from `Cargo.lock` across the shipped targets (normal dependencies only; dev-dependencies, build-dependencies and proc-macros are excluded):

- `.github/scripts/package-licences.sh expr` prints the expression; `platforms` prints each target triple separately; `mpl` lists every linked `MPL-2.0` crate with its source or repository URL; `check` fails in CI (`pin agrees`) if any packaging field or MPL-2.0 source entry is missing or differs.
- Checked fields: `packaging/rpm/chiltuipa.spec` (`crate_licenses_default`), `packaging/aur/PKGBUILD` (`license`), `packaging/aur/.SRCINFO` (`license`), `packaging/flatpak/io.github.chiltuipa.Chiltuipa.metainfo.xml` (`project_license`, shared with the AppImage and plain Linux archive), `packaging/homebrew/chiltuipa.rb` (`license all_of:`), and `packaging/inside/deb.sh` (the `Files: *` DEP-5 `License:` line, using lowercase `and`).
- Windows and macOS plain archives have no manifest licence field. `packaging/inside/licenses.sh`, `packaging/rpm/chiltuipa.spec`, and `.github/workflows/mac-sign.yml` verify that `THIRD-PARTY-LICENSES.txt` contains the full MPL-2.0 text, and `packaging/licenses/about.hbs` prints `crate.source` alongside `crate.repository` so patched git dependencies show their exact source URL; `licenses.sh` and `chiltuipa.spec` also append the Chilpa `vendor/` URLs for `symphonia-format-isomp4` and `symphonia-format-ogg`.
- Private libraries bundled only in legacy Linux packages are recorded separately in `packaging/inside/deb.sh` (`usr/lib/chiltuipa/sqlite/*` under `blessing`, `usr/lib/chiltuipa/pipewire/*` under `MIT`).

### Standalone MPL-2.0 files from `mixless`

From 0.5.2 onward, source files from the MPL-2.0 project `mixless` may be placed in this tree as files of their own:

1. **Separate files.** Keep each copied file as its own file; do not paste code from an MPL-2.0 file into an MIT-licensed file.
2. **File header.** Begin each file with a header naming the SPDX identifier, upstream project, upstream path, repository URL, exact commit or tag, and modification status. For Rust files:

       // SPDX-License-Identifier: MPL-2.0
       // Origin: mixless (<upstream repository URL>, commit <sha>), <upstream path>
       // Changes: unmodified copy | <short list of changes made here>

3. **Standing table.** Add one row per file to the table below:

   | Local path | Project | Upstream path | Commit | Licence | Modified |
   | --- | --- | --- | --- | --- | --- |
   | *(none yet)* | | | | | |

4. **Package licence text and fields.** Keep `MPL-2.0` in the package licence expression (already present via Symphonia, `avif-parse`, and `mpris-server` on Linux) and ensure `THIRD-PARTY-LICENSES.txt` carries the full MPL-2.0 text and lists both the upstream repository URL/commit and this repository's URL for modified files.
5. **Workspace manifest.** Keep `license = "MIT"` on this repository's own crates in `Cargo.toml`; the per-file SPDX header marks the MPL-2.0 files.
