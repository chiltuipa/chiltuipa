# Testing

A change is merged only when the 18 required checks of `main` and `pre-launch` are green on its exact commit (16 are the workflow checks marked "required" below, two are the review statuses `review/security` and `review/general`). A release is a commit that passed those checks and `ci`, and that also had the screen reader bench, the package proofs and a release candidate, run by hand ([releasing](releasing.md)).

The two review statuses come from two independent review agents, one for security and one for everything else. They see only the code, not the author's opinion, and each approves one exact commit.

This page says what each check proves, in plain words, and what it does not. The exact list per risk is [docs/test-plan.md](test-plan.md). The code was written by AI agents; see [docs/models.md](models.md).

## Every workflow

"Merge" is read from the branch protection of `main`, not from the workflow files. A check that is not required runs and can be red, but does not stop a merge. Where a run has never happened on GitHub, the table says so.

| Workflow (its runs) | What it proves | Runs | Merge | Release |
| --- | --- | --- | --- | --- |
| [ci](https://github.com/chiltuipa/chiltuipa/actions/workflows/ci.yml) | The program builds without warnings; the whole test suite passes (keys, pages, a real terminal, playing to a file); it builds with the oldest Rust it claims (1.96); no dependency has a known advisory or a refused licence; the workflows pass `actionlint` and `zizmor`; the Chilpa version is named the same everywhere; the program builds and its unit tests pass the way the packages build it, in Chilpa's tree at the pin inside the AlmaLinux 9 image of the packages, which lacks the Opus development files, so a lost `bundled-opus` default fails here and not in a release (`package build (chiltuipa)`, not required) | pull request, push to `main` and `pre-launch`, daily | required (6 checks) | yes: the COPR build refuses a tag whose commit has no green `ci` |
| [sound](https://github.com/chiltuipa/chiltuipa/actions/workflows/sound.yml) | Sound that must not change comes out bit for bit; music files and the library survive a scan, a play session and a kill | pull request (x86-64), push (also ARM64) | required (2 checks, x86-64) | no |
| [audioproof](https://github.com/dsd-toolbox/audioproof) in [audioproof.yml](https://github.com/chiltuipa/chiltuipa/actions/workflows/audioproof.yml) | Where the sound is calculated (DSD to PCM, volume below 100 %), the figures are not worse than the stored limits | pull request that touches the sound path, push, nightly, release tags | no | its figures go into the release notes |
| `memory` (`.github/workflows/memory.yml`, `actions/workflows/memory.yml`) | Counting allocator peak heap and heap left at the end across seven scenes (1,000 and 100,000 tracks, album scroll, search, 100,000-track queue, 100 covers, an hour of playback ticks) against `crates/chiltuipa/tests/memory_limits.toml` | pull request, push to `main` and `pre-launch`, by hand | no | no |
| `small-machine` (`.github/workflows/small-machine.yml`, `actions/workflows/small-machine.yml`) | Real release binary in capped containers (`scripts/small-machine.sh`: 0.25 CPU / 512 MiB and 1 CPU / 1 GiB, no swap) on a 100,000-track library and pretend server | nightly, by hand | no | no |
| [deep](https://github.com/chiltuipa/chiltuipa/actions/workflows/deep.yml) | Odd input (any text, key, terminal answer, config, cover, command line) never panics | pull request | no | no |
| [nightly](https://github.com/chiltuipa/chiltuipa/actions/workflows/nightly.yml) | The same tests with 5000 cases each. No scheduled run has happened yet | daily | no | no |
| [platforms](https://github.com/chiltuipa/chiltuipa/actions/workflows/platforms.yml) | macOS and Windows: build, tests, start in a real terminal; optional Intel Mac, Linux ARM64, Homebrew and archive jobs | pull request and push to `main`/`pre-launch` (source, packaging or workflow paths), keywords (`[mac]`, `[win]`, `[intel]`, `[arm]`, `[arm-packages]`, `[brew]`, `[linux]`, `[package]`), by hand | no | no |
| [mac-sign](https://github.com/chiltuipa/chiltuipa/actions/workflows/mac-sign.yml) | The macOS program is signed and notarised, passes `spctl` with a browser quarantine mark, starts afterwards, carries the notarisation and exactly the entitlements of `packaging/macos/entitlements.plist`; on pull requests, pushes and manual runs a rehearsal without keys | pull request and push to `main`/`pre-launch` (signing, packaging or platform paths), tags (`v*`, `mac-windows-test*`), by hand | no | no |
| [drop-in](https://github.com/chiltuipa/chiltuipa/actions/workflows/drop-in.yml) | Our crates build, test and pass Chilpa's own lints and licence rules inside Chilpa's tree, together and each alone | every pull request (the crates are built only when a file they use changed), push, nightly | required (the job `drop-in`) | no |
| [navidrome-live](https://github.com/chiltuipa/chiltuipa/actions/workflows/navidrome-live.yml) | Our `:servers` flow, album and song lists, playback to Chilpa's file output, search, stop notice and restart playback, and a cut sync against real Navidrome and Jellyfin containers with generated songs and throwaway users (plus torn compilation order, queue order and `:playlists` on Navidrome) | pull request that touches the server, page or test paths, nightly, by hand | no | no |
| [lock-compare](https://github.com/chiltuipa/chiltuipa/actions/workflows/lock-compare.yml) | No dependency is on an older version than Chilpa tested | pull request, push | required | no |
| [chilpa-watch](https://github.com/chiltuipa/chiltuipa/actions/workflows/chilpa-watch.yml) | Early warning: the code still builds against Chilpa's newest tag and `main`; a break opens an issue here, never in Chilpa's repositories. No scheduled run has happened yet | daily | no | no |
| [coverage](https://github.com/chiltuipa/chiltuipa/actions/workflows/coverage.yml) | Line coverage of the tests does not fall below the floor in `.github/coverage-floor` (81.0 %) | pull request, push | required | no |
| [codeql](https://github.com/chiltuipa/chiltuipa/actions/workflows/codeql.yml) | GitHub's code scanning finds nothing in the Rust code or the workflows | pull request, push, weekly | required (2 checks) | no |
| [dependency-review](https://github.com/chiltuipa/chiltuipa/actions/workflows/dependency-review.yml) | A pull request adds no dependency with a moderate or worse advisory or a licence outside `deny.toml` | pull request | required | no |
| [docs-check](https://github.com/chiltuipa/chiltuipa/actions/workflows/docs-check.yml) | Spelling and unused dependencies (required); links inside the repository, fragments of the changelog, this page naming every workflow (not required); links to other sites (informative) | pull request, push, weekly | partly | no |
| [roadmap](https://github.com/chiltuipa/chiltuipa/actions/workflows/roadmap.yml) | A pull request that closes a roadmap issue ticks its line | pull request | no | no |
| [screen-reader](https://github.com/chiltuipa/chiltuipa/actions/workflows/screen-reader.yml) | What Orca speaks for each page and key (see below). Not run on GitHub yet; run by hand | nightly, by hand | no | yes, by rule, on the exact build |
| [copr](https://github.com/chiltuipa/chiltuipa/actions/workflows/copr.yml) | Not a test: starts the Fedora package build for a release tag, after checking that the commit is on `main` and `ci` passed | release tag | no | it is the step |
| [beta](https://github.com/chiltuipa/chiltuipa/actions/workflows/beta.yml) | Not a test: nightly beta pre-release of `main` when it changed and `ci` passed; replaces only the `beta` pre-release (never `Latest`, Homebrew or release signing secrets) and starts `aclater/chiltuipa-beta` when `COPR_BETA_WEBHOOK` is configured in environment `copr-beta` | daily, by hand | no | no |
| [install-page](https://github.com/chiltuipa/chiltuipa/actions/workflows/install-page.yml) | The install page builds from stored release answers (a whole one, one without a file, one without a checksum) and passes axe for WCAG 2.1 AA in light and dark; then, not on a pull request, it is made from the newest release and published (red when the release lacks a file) | pull request (page files only), release published, daily | no | no |
| [lab](https://github.com/chiltuipa/chiltuipa/actions/workflows/lab.yml) | Not a test: a way to run `ci` jobs on our own machines. No workflow calls it at this commit | none | no | no |

## What is proved, by question

**Does it change my sound?** For FLAC (16/44.1, 24/96, 24/192 and a gapless pair), the samples played to Chilpa's file output equal the source samples byte for byte (`tests/sound_path.rs`, `sound`). The first seconds of a track are compared again on each installed package (`packaging/proof/prove.sh`). Where the engine calculates, the result is measured, not compared: DSD64 to PCM, and the volume at 50 % and 23 % (also 10 % in the full set), against stored limits (`audioproof`, `tools/sound/limits`); a worse figure fails. DSD is compared for its announced path and length only. Latest figures are on the workflow's page. DSD64 to PCM measured a dynamic range of 126 dB (A-weighted), THD+N of -128 dB (A-weighted) and noise of -147 dBFS (20 Hz to 20 kHz, A-weighted; `noise.a_weighted_dbfs` in the stored result). These are limited by the DSD64 test signal; the measuring chain itself could show about 25 dB more. The gain at 50 % and 23 % follows the volume curve (percent cubed) to within a millionth of a dB ([#113](https://github.com/chiltuipa/chiltuipa/issues/113)). Limit: this measures the calculation. Not covered: WAV, MP3, Opus, native DSD, DoP, equaliser, sample-rate changes, ReplayGain, surround, and every real sound device, DAC and loudspeaker.

**Can it damage my library or my music files?** The real engine is killed with SIGKILL at random moments of a scan; the database must pass SQLite's `integrity_check`, open, and scan again (`tests/library_safety.rs`, 10 kills; the test fails if too few kills landed inside the scan). The SHA-256 of every music file and the list of files must be the same after a scan and a play session. A rating is kept out of the music file (the file is compared byte for byte). A library of another version, an empty, a cut or a version-0 one is refused with its bytes unchanged (`overlay` tests). Limit: an unreadable folder, a file removed during play, a power cut and a full disk are not tested. The checks are `sound`'s, which does not stop a merge.

**Does it work with a screen reader?** A container runs Orca 51 with a virtual display, a VTE terminal and speech written to a text file. Keys are sent for real, and the spoken text and the terminal cursor are checked page by page: the page name, the row under the cursor after `j`, `k` and the arrows, errors and hints as sentences, nothing spoken when nothing is pressed (`tools/tests/screen_reader/run.sh`, [how it works](screen-reader-bench.md)). Unit tests of what is written for each key run in `ci` (`tests/reader.rs`). Limit: only Orca 51 in a VTE terminal; no braille; the text of the speech, not its sound; no blind user has tested it. One known fault is marked in the bench ([#210](https://github.com/chiltuipa/chiltuipa/issues/210)).

**Does it work beside desktop Chilpa?** Two programs on one data folder: links and write logs beside each other, a second chiltuipa refused by the profile lock, a killed lock holder (`overlay` tests, `tests/overlay.rs`, in `ci`). The run of both programs with kills, ratings, queue, locks and the schema refusal is done by hand with the real desktop Chilpa and is not in any workflow. Limit: no workflow starts desktop Chilpa.

**Do our crates fit into Chilpa?** Every crate is put into a clean Chilpa checkout at the pinned commit, built and tested there with Chilpa's lints and `cargo deny`, and a check shows that only the allowed files changed (`drop-in`). `ci` checks that one commit of Chilpa is named everywhere and that our patch still applies to it. Limit: it runs Chilpa's lint, not Chilpa's whole test suite.

**Do the packages install, update and go away cleanly?** On fresh Fedora, Debian and Ubuntu, each package is installed, started, plays one track and is removed, and what is left is listed (`packaging/proof/prove.sh`, `prove-flatpak.sh`). The order of versions is proved with the package managers (`packaging/prove-versions.sh`, including a real `dnf upgrade`). `ci` runs the test of the version script. The Homebrew formula is installed, tested and checked for its signature and notarisation on macOS 15 by the workflow of the [tap](https://github.com/chiltuipa/homebrew-tap), not of this repository, before it takes over a release. Limit: the proofs run by hand before a release, not in a workflow; x86_64 only for Linux. The macOS and Windows programs are built, signed (macOS) and started in a real terminal on GitHub's machines, and play a song to a file bit for bit.

**What happens with broken or hostile input?** Tag text, file names, key sequences, pasted text, terminal answers, cover pictures, config files and command lines end in a refusal or a drawing inside its room, never a panic (`deep`, `nightly`). Escape sequences and direction marks in titles, notices and playlist names do not get into the drawn window as control characters, and a key typed ahead cannot answer a question (`tests/questions.rs`, `tests/typed_keys.rs`). `chilpa-chiltuipa-remote` has golden files, limits at the cap and one past it, and five fuzz targets. Limit: fuzz targets run by hand; no scheduled fuzzing, sanitizers or Miri yet.

**How is it known that the tests can fail?** Mostly by hand, and said so. The screen reader bench is run with the reader mode switched off (`BENCH_READER=off`) and against a program that shows nothing (`BENCH_CMD="sleep 9999"`); both must fail. In the runs for 0.2.0 the first failed 58 checks and the second 117; an earlier silent run had still passed 28 checks, and the bench was corrected. A known fault is marked `BUG=#N`: if it starts to pass, the run fails. The kill test fails when too few kills hit the scan, and a test shows that the integrity check fails on a damaged database. The scripts of the roadmap, the changelog, the version and this page have tests on saved examples. Limit: no mutation testing; the silent-program runs are not in a workflow.

## Not proved

Worst first:

- macOS and Windows: built, tested and played to a file on GitHub's machines, and on a MacBook's speakers by hand; not proved: VoiceOver, NVDA or Narrator, and plugins on Windows (on macOS one was turned on and ran). ARM64 runs only `sound`, on pushes (the full ARM64 suite runs on request with `[arm]`).
- Screen readers other than Orca 51, braille, other terminals than VTE for speech, and real users.
- Music servers and plugins that stream: real Navidrome and Jellyfin containers are exercised by `navidrome-live` with generated songs; Plex, DLNA, streaming plugins and remote servers are not covered.
- Libraries of 100,000 tracks beyond the grouping of albums (`chilpa-chiltuipa-copies`) and one measurement by hand (see [known limits](known-limits.md)), long play (leaks), memory checks, fuzzing on a schedule, many terminals, and unreadable folders or full disks (next, in progress: [#30](https://github.com/chiltuipa/chiltuipa/issues/30)).
- Chilpa itself. Its faults are Chilpa's.
- A change can be merged while a check marked "no" under Merge is red. `roadmap` is one of them.

## Run it yourself

Each command was run on a clean checkout of this commit, in the builder image (`packaging/containers/ci.Containerfile`). `cargo test` needs the libraries of `.github/scripts/install-deps.sh`, `tmux` and `sqlite3`, and about 12 GB of memory to link the test programs (the link failed with 6 GB). The bench passed 178 checks with 1 known fault.

    cargo test --locked                                                      # the suite of ci
    cargo test --locked --test sound_path --test library_safety -- --ignored --test-threads=1   # sound and library safety
    cargo test --locked -p chiltuipa --test deep_pure --test deep_app --test deep_cli   # odd input
    CHILTUIPA_MEMORY_GUARD=1 cargo test --locked --release -p chiltuipa --test memory_guard   # heap and growth guard
    cargo build --locked --release -p chiltuipa --bin chiltuipa --example small_machine_probe && scripts/small-machine.sh   # 0.25 CPU / 512 MB and 1 CPU / 1 GB container rounds
    tools/tests/screen_reader/run.sh                                               # Orca, about 20 minutes, needs podman
    .github/scripts/tests/testing-md-check-test.sh                           # the check of this page
    .github/scripts/tests/lost-texts-test.sh                                 # the drop-in's check that no text of Chilpa's is lost

To change a memory guard limit after an intentional improvement or trade-off, measure first:

    CHILTUIPA_MEMORY_GUARD=1 cargo test --locked --release -p chiltuipa --test memory_guard -- --measure

This prints the measured `peak_bytes` and `end_bytes` and suggested `measured + 10 %` values. Update `crates/chiltuipa/tests/memory_limits.toml` with the new limits in the same pull request (if a figure drops well below the stored limit, `memory_guard` fails until the limit is lowered to match).

For `scripts/small-machine.sh`, pass `-t SECONDS` to shorten the run duration (default `300`), `-d DIR` to keep the generated 100,000-track fixture across runs, or `--generous` for a 2-CPU / 4 GB manual smoke run.

The full list per risk, with the state of each test, is [docs/test-plan.md](test-plan.md).
