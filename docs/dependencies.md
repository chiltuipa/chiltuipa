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
5. Check that the patches in `scripts/patches/` still apply to the new commit
   (`git apply --check` in a Chilpa clone at that commit); refresh them if not, and run `.github/scripts/drop-in-lock.sh --check`.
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

## The dependencies of each crate

Why a crate of ours needs what it depends on is in its own file in [`docs/crates/`](crates/). Two hold for many crates:

- `proptest` 1 is for property tests only (a dev-dependency), and is not linked into any program. Chilpa's `Cargo.lock`
  does not hold it, so it comes into Chilpa's tree with the packages it needs: the tests of our crates must run there as well
  (the drop-in job runs `cargo test` for each). If Chilpa refuses it, the property tests go and the crates stay; the
  other tests do not need it. The licences are MIT or Apache-2.0, checked by `cargo deny` in CI.
- `chilpa-i18n` is for the texts (`chilpa_i18n::t()`, `t_args()`), as in Chilpa's own crates. It is a git dependency on the
  same Chilpa commit as `chilpa-api` (the pin check counts it), it is in Chilpa's `Cargo.lock`, and its licence is MIT, the
  same as Chilpa's.

## The lock of Chilpa's tree

In a Chilpa clone `scripts/setup.sh` adds to Chilpa's `Cargo.lock` the packages our crates need and it lacks, in the versions
of our own `Cargo.lock`; what Chilpa locks stays at Chilpa's version. The result is not committed. The drop-in workflow
makes it and fails when cargo would change a line of it (`.github/scripts/drop-in-lock.sh --check`).
