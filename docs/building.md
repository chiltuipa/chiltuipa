# Building, testing and how the code is made

What is in this repository:

- `crates/`: the crates, laid out as in Chilpa's workspace (`crates/chiltuipa`, `crates/chilpa-*`).
- `scripts/patches/`: the whole change to Chilpa: a folder for each crate with what it adds to Chilpa's shared files (texts, its entry in the list of the layers), patches for the workspace's members and the word list, and one change to its code, `0004-speakers-next-song.patch`: a network speaker is told the next song before the one that plays is over. A build in this repository's own workspace does not have that change.
- `packaging/`: the recipes for the .deb, .rpm and Flatpak, and the script that builds them.

## Built the way Chilpa is built

Chiltuipa is developed by Chilpa's own rules for structure, style, tests and texts. **The rule is that whatever is added drops into Chilpa as it is:** what a feature does lives in a crate of its own without any terminal code, uses the same dependencies, and reaches the engine only through `chilpa-api`; the terminal part stays separate.

Code that does not fit into Chilpa without rework is a bug, and [is reported](https://github.com/chiltuipa/chiltuipa/issues?q=label%3Adrop-in) like any other. Today most of the code is still one crate with its own terminal dependencies, so this describes where the project is going, not where it is. The code is MIT, as Chilpa's is.

The rules are in [CONVENTIONS.md](CONVENTIONS.md). The places where the code differs are listed in [docs/conventions-deviations.md](conventions-deviations.md) and tracked as issues with the `drop-in` label.

## How it is tested

- **Sound:** compared bit for bit with the source file where nothing may change, and measured with [audioproof](https://github.com/dsd-toolbox/audioproof) where the engine calculates (DSD to PCM, the volume below 100 %). A worse figure fails the check (not a required check yet).
- **Packages:** each is installed, used and removed on a fresh Fedora, Debian and Ubuntu before it is published.
- **Interface:** tested in a real pseudo-terminal, with a real screen reader (Orca) in a container (run by hand so far), and every crate of ours is built and tested again inside Chilpa's own workspace.
- **Every change** goes through a pull request and merges only when the required checks are green and two independent review agents have approved that exact commit.
- What each check proves and what it does not is in [docs/testing.md](testing.md); the full list per risk is in [docs/test-plan.d/](test-plan.d/), explained in [docs/test-plan.md](test-plan.md).

## What still needs testing

- Large libraries, beyond first use with one. The tests use a small synthetic library.
- The Flatpak and the packages on anything but the systems named above, and on any architecture but x86_64.

## Build

Against the Chilpa commit pinned in `scripts/setup.sh` (the README names it too):

    ./scripts/setup.sh /path/to/a/chilpa/clone      # needs git and python3 (3.11 or newer)
    cd /path/to/a/chilpa/clone && cargo build --release -p chiltuipa

Qt is not needed. The tests are `cargo test --locked` (or `cargo test --release -p chiltuipa` inside a Chilpa clone); they need `tmux`, make their own library and play to a file.

Programs that `cargo` starts here have no way to the internet: `.cargo/config.toml` sends their HTTPS requests to a proxy that is not there, so that no test reaches a real service. For `cargo run` with streaming services, start it as `HTTPS_PROXY= cargo run --release`, or start the built program itself.

To build all three packages from a clean clone of this repository, with git, python3 (3.11 or newer) and podman and nothing else installed on the host:

    packaging/build.sh

The deb and the archive are built on AlmaLinux 9 so that their glibc (2.34) is the oldest of the systems they have to run on. The Flatpak build fetches the Rust crates at build time, as `Cargo.lock` names them. `packaging/proof/prove.sh` is the install, run and remove check used for the release.
