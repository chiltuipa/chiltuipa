order: 309
risk: A package metadata field omits a licence carried by a linked crate or an MPL-2.0 crate lacks a source location
test: `.github/scripts/tests/package-licences-test.sh` tests SPDX parsing, dev/build/proc-macro exclusion, platform union, mismatch detection for rpm/Arch/Flatpak/AppImage/Homebrew/deb fields, missing MPL-2.0 source URLs, single-target failures (missing `license`, missing/empty/invalid metadata file) and targets with no MPL-2.0 crates; `.github/scripts/package-licences.sh check` checks the real repository files against `Cargo.lock` across the five shipped targets
where: `.github/workflows/ci.yml` (`pin agrees` job) and `.github/scripts/package-licences.sh`
state: exists (runs in CI on every pull request and push; `THIRD-PARTY-LICENSES.txt` content check runs during package builds and `mac-sign.yml`)
