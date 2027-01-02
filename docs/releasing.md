# Releasing

What a release is, and how it is made. Where a step has no workflow yet, it says so: today the
packages are built and proved by hand with `packaging/build.sh` and the proof scripts, and
published as GitHub releases (release candidates as pre-releases). Everything marked planned is not done by anything.

## Version numbers

Before 0.2.0 every build had the version `0.1.N`, and the rpm and the deb were `0.1.N-1`; from the release tags on, see Release tags below. N is the number of
commits in the history of the commit that is built (`git rev-list --count HEAD`), so it rises with
every change on `pre-launch`, and one commit has one version everywhere: the COPR rpm and the release page
(the preview, planned in a separate change, will too). The date and the commit are not in the
version; `chiltuipa --version` prints `chiltuipa VERSION (1a2b3c4d)` with the short commit, and the
commit is in the package text.

`packaging/version.sh` is the only place that makes the number. Today `.copr/srpm.sh`,
`packaging/build.sh` and the proof scripts read it, and the build containers get its values in the
environment; the workflows that build previews and releases will read the same file. A test of the
script (`packaging/proof/version-test.sh`, run by the job `workflow lint` of `ci.yml`) checks the
count, the refusal of a shallow clone, the override from the environment and the file names.

A release is the build of the commit that is tagged `v0.M.P` (an annotated tag on a green commit of
main that all packages were built from), so the COPR rpm and the release page have the same version.
(The older tags `v0.1.N` are checked by `.copr/srpm.sh`: the number must be the commit count of the tagged commit.) The release page is
called "Chiltuipa 0.M.P" (see Release tags below):
the tag decides the base and `0.2.0` sorts above every
`0.1.N`. `P` is 0 for the first release of a minor; a repair release is `v0.M.1`, `v0.M.2`, ...

Pull requests are merged with a merge commit, and N counts every commit of the history, so it rises
with each change. A final tag is only ever on a commit that is part of `main`; the tested commit of a
repair branch is that too once the branch is merged (see [A repair release](#a-repair-release)).

## Branches and releases

From 0.2.0 on the branches are the same as Chilpa's (see [CONTRIBUTING](../CONTRIBUTING.md#branches)).
`pre-launch` is where every pull request lands and where the CI runs on each push; `main` holds
releases only. A release is a commit of `pre-launch` that has passed the checks, the screen reader
bench and a release candidate, and it reaches `main` as that same commit (a fast forward, or the
merge commit of a pull request from `pre-launch` to `main`). The tag is made on that commit, after it
is on `main`, so the tag and the commit on `main` are the same. A fix that cannot wait for the next
release goes the way of [a repair release](#a-repair-release). Nothing is built for the COPR
between two tags.

The order is proved with the package managers themselves (`packaging/prove-versions.sh`): in Fedora
`0.1.0-2` < `0.1.0^20261224.150.gfa78d967-1` (the first COPR builds) < `0.1.171-1` < `0.1.200-1` < `0.2.0-1`, the same
without the caret in Debian and Ubuntu, and a real `dnf upgrade` from the earliest installed package and from a
COPR build to the new one. Because the number is made from the commit that is tagged, files of the
repository cannot contain it: after a release, the README links, the CHANGELOG heading and the
roadmap's "since" lines are changed to the number in a follow-up change.

## Release tags

Before 0.2.0 every build was `0.1.N`. The release tags then change the number
(`packaging/version.sh`, proved by `packaging/proof/version-test.sh` and `versions.sh`):

| On the commit | Version | Order |
| --- | --- | --- |
| no tag (before 0.2.0) | `0.1.N` | below every candidate |
| tag `v0.2.0-rcN` | `0.2.0~rcN` | the tilde sorts below `0.2.0` in rpm and dpkg, above every `0.1.N` |
| tag `v0.2.0` | `0.2.0` | above every candidate |
| build after `v0.2.0`, no tag | `0.2.0.N` | N is the number of commits since the tag: `0.2.0.1`, `0.2.0.2`, ...; above `0.2.0`, below every `0.2.1~rcN` |
| tag `v0.2.1-rcN`, `v0.2.1` | `0.2.1~rcN`, `0.2.1` | a repair release: above all `0.2.0.N`, below `0.3.0~rc1` |

The whole order is `0.2.0~rc1` < `0.2.0` < `0.2.0.1` < `0.2.1~rc1` < `0.2.1` < `0.2.1.1` < `0.3.0~rc1` < `0.3.0`.
A candidate on a commit that already contains a final tag of the same or a later version is refused.
Builds without a tag do not go to the COPR (it builds release tags only, see below); they are the builds of the CI, of `packaging/build.sh` and of a clone. A candidate is a GitHub pre-release; the final tag goes on the
same commit when no repair was needed, otherwise on the repaired commit after a new candidate.
The tag must be an ancestor of main: tags on a squash-merged release branch are never merged into main, so the number would not follow. Tags with minor below 2 (`v0.1.0`) are not release tags, and a candidate made after its final is refused. File names say `-rcN` (`chiltuipa-0.2.0-rc1-1.x86_64.rpm`) because GitHub may rewrite a tilde in an asset name; the package version inside keeps the tilde.

## Steps

1. **Content.** Everything for the release is merged into `pre-launch` and its checks are green. The README and the roadmap
   say "Unreleased" until the number is known. **The roadmap is part of the release's pull request**: `docs/roadmap.md`
   as it will be true at the release (what came in is ticked with "since V" and moved to Done, what is next is under
   Now, and no closed issue stands under Next or Later), and `roadmap-release.sh` is run on it. (A check that the roadmap
   has a line for the version being tagged, and that no closed issue is left under Next or Later, is planned for 0.4.2.) `changelog.sh check` passes; once the version number is known, run `.github/scripts/changelog.sh assemble VERSION DATE` to move the fragments into `CHANGELOG.md` (see
   [Changelog fragments](#changelog-fragments)).
2. **Build.** Packages are built from exactly the commit that will be tagged, with
   `packaging/build.sh` (rpm, deb with the plain archive, AppImage, Flatpak), and proved on fresh systems.
   For DJ models, set `DJ_MODELS_ASSET` to the verified `chiltuipa-dj-models-v1.tar.gz` (or to a folder with the files; do not put them into `build/out/dj-models`, which each build empties first) and set `CHILTUIPA_RELEASE=1` so the build fails if any model is missing or does not match `packaging/models.toml`. Without `CHILTUIPA_RELEASE=1` and `DJ_MODELS_ASSET`, the package scripts print a `NOTICE` and build without the DJ models (which is expected until a model release asset is published).
   (planned: a tag workflow does this; a release candidate `-rc.N` tag and the rule that the final
   tag is the same commit as its candidate belong to it.)
3. **Tag.** The commit moves to `main`, then the annotated tag (`v0.2.0-rcN`, then `v0.2.0`) on that same commit; a candidate is a GitHub pre-release, the final release is marked Latest.
4. **Publish.** There is no release workflow: releases are built by script (`packaging/build.sh`) and uploaded by hand. The files that go on the GitHub release are exactly the files in `build/out`: the rpm, the deb, the archive, the AppImage with its `.zsync` file, the Flatpak and the other packages of the build, and `SHA256SUMS`, which `build.sh` writes over all of them (everything that was built, also when a step failed). When any step fails, `build.sh` still writes the checksums of what exists, prints which step failed (and which steps it made impossible) and ends with a non-zero status: such a run is red and is not published.

## A repair release

For a fault in the newest release that cannot wait for what else is on `main`. There is one way:

1. **Branch from the tag**, not from `main`: `hotfix/<internal|external>/0.M.P` (an agent: `agent/release-0.M.P`) from the newest
   final tag. Only the repair goes in.
2. **Release commit** on the branch: changelog and roadmap as under [Steps](#steps), and the new version in `docs/install.md`.
3. **Test that commit**: start `ci`, `codeql`, `drop-in`, `platforms` and `coverage` by hand on the branch (Actions, Run workflow). A push
   to such a branch starts none of them. A pull request is no replacement: its `ci` tests the merge with `main` and leaves out what the change
   does not touch. Every later commit on the branch needs these runs again.
4. **Candidate**: the tag `v0.M.P-rcN` on that commit, with the packages and proofs of a release.
5. **Merge the branch into `main` before the final tag**, with a pull request and a merge commit, never squashed: only then is
   the tested commit itself part of `main`. Where the two differ, `main` keeps its newer work and its other changelog fragments; its
   roadmap lines that name this version for work that is not in it get the next version.
6. **Final tag** `v0.M.P` on the tested commit of the branch, not on the merge commit: the packages were built from it.
7. **Fedora: start the COPR build by hand.** `copr.yml` does not accept this tag yet: it counts only a `ci` run of a push to
   `pre-launch` or `main`, and the tested commit has one started by hand. Its run for the final tag therefore ends red with "ci has
   not passed", and nothing is built. Leave the tag as it is. When the commit is part of `main` and its `ci` run of step 3 is green, a
   maintainer of the COPR project starts a build in `aclater/chiltuipa` with the settings of the package (see [Fedora: COPR](#fedora-copr))
   and the tag `v0.M.P` as the committish instead of `main`. 0.5.2 was built this way.

## Changelog fragments

A change does not edit `CHANGELOG.md`; it adds one file, `changelog/<number>-<slug>.md` (the issue or
pull request number, then a short slug). The first line is `type: ` and one of `Added`, `Changed`,
`Fixed`, `Removed`, `Security`; the other lines are the entry, one paragraph. Two changes then never
touch the same lines. `.github/scripts/changelog.sh` (tests: `.github/scripts/tests/changelog-test.sh`):

- `changelog.sh check` stops on a bad name, an unknown type or an empty entry (job `changelog
  fragments` of `docs-check.yml`, not a required check; for a pull request that changes source code
  without a fragment or the words "no changelog" in title or body it only warns).
- `changelog.sh notes` prints the unreleased entries grouped by type, for the release notes.
- `changelog.sh assemble VERSION DATE` (for example `0.2.0 2026-12-25`), run in the release change
  once the number is known, writes `## [VERSION] - DATE` below `## [Unreleased]`, groups by type
  (Added, Changed, Fixed, Removed, Security) and by file name, and deletes the fragments. It stops, and
  changes nothing, if a fragment is bad or lines are left under `[Unreleased]`.

## What is built

| File | For |
| --- | --- |
| `chiltuipa-VERSION-1.x86_64.rpm` | Fedora |
| `chiltuipa_VERSION-1_amd64.deb` | Debian 12 and 13, Ubuntu 24.04, Linux Mint 22 (the program is built on AlmaLinux 9, glibc 2.34; see "The oldest system" below) |
| `chiltuipa_VERSION-1_ubuntu22.04_amd64.deb` | Ubuntu 22.04, Linux Mint 21: the same program with a SQLite and a PipeWire client library of its own in /usr/lib/chiltuipa |
| `chiltuipa-VERSION-1.generic.x86_64.rpm` | RHEL, AlmaLinux, Rocky 10, openSUSE Leap and Tumbleweed: the same program, same spec file (dependencies: libraries by soname, SQLite as "sqlite-libs or libsqlite3-0") |
| `chiltuipa-VERSION-1.rhel9.x86_64.rpm` | RHEL, AlmaLinux, Rocky 9: as above with a SQLite of its own in /usr/lib/chiltuipa |
| `chiltuipa-bin-VERSION-1-x86_64.pkg.tar.zst` | Arch Linux, Manjaro (`pacman -U`), from the same PKGBUILD as the AUR package |
| `io.github.chiltuipa.Chiltuipa-VERSION.x86_64.flatpak` | Any distribution with Flatpak |
| `chiltuipa-VERSION-x86_64-linux.tar.gz` | Any x86_64 Linux with glibc 2.34 or newer (the same program as in the deb) |
| `chiltuipa-VERSION-x86_64.AppImage` and `.AppImage.zsync` | Any x86_64 Linux, also RHEL 9 and Ubuntu 22.04 (the same program, with its own SQLite and PipeWire client library; the zsync file is for AppImageUpdate; about 28 MB) |
| `chiltuipa-VERSION-macos-arm64.tar.gz` | macOS 15 or newer, Apple silicon: the program, signed and notarised by Apple (workflow `mac-sign.yml`) |
| `chiltuipa-VERSION-windows-x86_64.zip` | Windows 11 on x86_64: the program in a folder |
| `SHA256SUMS` | The SHA-256 of every other file of the release, written by `build.sh` from the files it finds (rpm, deb, archive, AppImage and `.zsync`, Flatpak, and the other packages) |

## The oldest system

The deb, the archive and the AppImage hold one and the same program, built by `packaging/inside/old.sh` in an AlmaLinux 9 container (`packaging/containers/old.Containerfile`). The rpm for Fedora is built on Fedora 45 and the Flatpak in its own runtime; neither is affected.

- **glibc 2.34** is the lowest possible base: it is the glibc of RHEL 9, AlmaLinux 9 and Rocky 9, the oldest system on our list (Ubuntu 22.04 and Linux Mint 21 have 2.35, Debian 12 2.36, openSUSE Leap 15.6 2.38). A program built on glibc 2.34 runs on every newer glibc. `old.sh` stops the build if a symbol of a newer glibc or of OpenSSL newer than 3.0.0 gets in.
- **Why not older**: Chilpa's PipeWire crate needs the PipeWire 1.0 headers to build (`crates/chilpa-pipewire/build.rs`), and AlmaLinux 9 is the oldest system that offers them in its own packages (pipewire-devel 1.4). Nothing was loosened: the build uses the same pins, flags and `--locked` as the rpm.
- **The libraries are linked by name and found on the target system**: OpenSSL 3 (`libssl.so.3`; RHEL 9, Ubuntu 22.04 and Debian 12 all have 3.0), SQLite, ALSA, PulseAudio, D-Bus and PipeWire. Two of them have a floor higher than the oldest glibc, found by running the program on each system (not read from a table): **SQLite 3.38** (the program calls `unixepoch()`; on RHEL, Alma and Rocky 9, which have 3.34, the program starts and adds music but shows an empty library, (see #29)) and **PipeWire 0.3.50** (`pw_stream_get_time_n`; Ubuntu 22.04 and Linux Mint 21 have 0.3.48, where the archive stops with `undefined symbol`). So **the lowest honest minimum for the deb and the archive is glibc 2.34, OpenSSL 3.0, SQLite 3.38, PipeWire 0.3.50**, which is Debian 12 and everything newer on the list. The deb says so in its `Depends`, so on Ubuntu 22.04 and Mint 21 `apt` refuses it and says why. RHEL 9, Ubuntu 22.04 and Mint 21 use the AppImage (it carries a recent SQLite, and a PipeWire client library for hosts older than 0.3.50) or the Flatpak.
- The deb's `Depends` are written by hand (`libasound2t64 | libasound2` and so on, because the library names changed with the 64-bit time_t change of Debian 13 and Ubuntu 24.04).

x86_64 only today. Every package carries Chilpa's licence and the licences of the Rust crates
linked in (`THIRD-PARTY-LICENSES.txt`).

## Checks before publishing

| Check | State |
| --- | --- |
| `cargo test --locked`, clippy and `cargo deny` green on the tagged commit | runs in `ci.yml` |
| Install, run and remove proof of each package on a fresh Fedora, Debian and Ubuntu: it starts, plays through Chilpa's engine to a file, the samples equal the source file's, and removal leaves nothing behind (`packaging/proof/prove.sh`, `prove-flatpak.sh`) | exists as scripts, run by hand; planned as a gate of the tag workflow |
| macOS: the signed program runs with a plugin installed on a Mac that has System Integrity Protection on | by hand: GitHub's macOS machines have it off and do not show a kill by the code signing rules (#373) |
| Checksums: `SHA256SUMS` written from the files that are uploaded | yes: `build.sh` writes it from every package file it finds; a failed step makes the run red and names the step; a release workflow is planned |
| Build provenance attestations for each file | planned |
| SBOM (list of every crate and its licence) published with the release | planned |
| Test plan rows for a release (soak, 100,000-track library, terminals matrix) | planned ([test-plan.md](test-plan.md)) |

The release notes say what was proved on which system, and say plainly what was not.

## Tested before release

The workflow [`audioproof.yml`](https://github.com/chiltuipa/chiltuipa/actions/workflows/audioproof.yml) measures the sound that is calculated (DSD64 to PCM, and the volume below 100 %) with [audioproof](https://github.com/dsd-toolbox/audioproof) against the [stored limits](../tools/sound/limits); the full set runs on the release tag and nightly. The figures of that run go into the release notes under "Tested before release": the dynamic range, noise, THD+N, level and worst alias image of DSD64 to PCM, and for each volume tested the gain error, noise and harmonics. Say which audioproof version measured them (the pin is in `tools/sound/pin.env`), say that this is the calculation and not a DAC or loudspeakers, and name what the run did not cover (today: equaliser, sample-rate changes, ReplayGain and surround).

## After the release

- Check that the install notes (`docs/install.md`) name the new tag; the release commit changes them. The README links only to the install page and needs no change.
- Homebrew follows by itself: the workflow `follow-release` in [chiltuipa/homebrew-tap](https://github.com/chiltuipa/homebrew-tap) reads the latest release every hour, points the formula at the new macOS file, checks it against `SHA256SUMS`, installs and tests it from the tap on macOS (version, signature, Gatekeeper) and only then publishes it. Its input `rehearse` goes the same way from an older formula and publishes nothing; run it after any change of that workflow. Within an hour of a release, `brew update && brew upgrade chiltuipa` gets it; check that the tap's run is green. A pre-release is not taken (it reads `releases/latest`).
- Open an issue for anything the proofs showed that is not fixed yet.
- A fix is a new version; a published tag is never changed.

## The roadmap in step with the code

[roadmap.md](roadmap.md) is updated with every release, and `.github/scripts/roadmap-check.sh`
checks it, with no network, from files (tests: `.github/scripts/tests/roadmap-check-test.sh`, on
saved examples; the job `roadmap line ticked` runs them on every pull request). The job is not a
required check yet: it reports, and a merge is not blocked by it until it is added to the branch rules.

- **On a pull request** (workflow `roadmap`, job `roadmap line ticked`): when the pull request body
  or one of its commits says `Closes #n` (or Fixes, Resolves) and issue n is on a roadmap line, that
  line must be ticked in the same change. A line with several issues is ticked with the last of them: the
  job asks for the tick only when every issue on the line is closed by this change or (release check) is
  already closed. The body is read from the event file, so no text of the
  pull request reaches a shell, and the job needs only read access. A pull request that closes no
  roadmap issue passes.
- **On every ticked line**: it must say `(since <version>)`.
- **For a release** (`.github/scripts/roadmap-release.sh VERSION PREVIOUS_TAG`, before anything is
  published): an issue on the roadmap that is closed needs its line ticked; a ticked line needs all
  its issues closed, except an issue written as `(part of [#26](https://github.com/chiltuipa/chiltuipa/issues/26))` (several: `(part of [#2](link), [#3](link))`), which may stay open while the line is ticked (a malformed form fails); no line, ticked or not, may say "in review" or "next build"; an issue named in a `feat(...)` commit subject since the previous tag needs a
  roadmap line (a number that is a pull request, as squash merges write, is not an issue and is
  skipped); a line ticked since the previous tag must say `(since VERSION)`. A line that is already ticked in the previous tag's roadmap may say that earlier version and stays out of the release notes (`--previous`). The release stops and
  prints the lines that break a rule.
- **Release notes**: the lines ticked since the previous tag (the roadmap now against the roadmap
  of that tag) are written to `roadmap-notes.txt` for the release page. A line that was already ticked in that roadmap and only says the previous release is not listed again.
- **Done**: when a section gets long, finished lines are moved by hand to the section "Done" at the
  end of the roadmap, keeping their "since" text. Nothing moves them automatically.

State: the pull request job and the script are in place; the tag workflow that calls
`roadmap-release.sh` is planned with the rest of the release workflow above.

## Fedora: COPR

The rpm for Fedora is built from source in COPR (`aclater/chiltuipa`, chroots `fedora-44-x86_64` and
`fedora-45-x86_64`, package type SCM, build method `make_srpm`, committish `main`, spec `packaging/rpm/chiltuipa.spec`; `.copr/Makefile` makes
the source rpm). Only release tags are built, and only commits of `main`:

- When a tag `v0.M.P` or `v0.M.P-rcN` is pushed, `.github/workflows/copr.yml` calls the COPR webhook
  (secret `COPR_WEBHOOK` in the environment `copr`, which only `v*` tags may use) with the tagged
  commit. The workflow refuses a commit that is not in `main`. A merge to `pre-launch` or `main` builds
  nothing in the COPR.
- Every build has the version `VERSION-1` that `packaging/version.sh` makes (see
  Version numbers above; `VERSION` is `0.1.N` before 0.2.0, then the tag decides: `0.2.0`, `0.2.1~rc1`, ...). The
  workflow refuses a final tag whose commit has no successful `ci` run of a push to `pre-launch` or `main`; a run started by
  hand, the daily run and the run of a pull request do not count. A repair release is therefore built by hand for now (step 7 of
  [A repair release](#a-repair-release)). `.copr/srpm.sh` refuses
  a tag `v0.1.N` whose N is not the commit count of the tagged commit, and a tag `v0.M.P` or
  `v0.M.P-rcN` that is not the tag the version came from (`v0.2.0-rc1` is built as `0.2.0~rc1`, `v0.2.0` as `0.2.0`).
- A build takes 16 to 26 minutes (cargo-about and the program are built in the COPR builder, the chroots in parallel).

## The site: front page and install page

`packaging/site/build.sh` makes the whole site from the newest release: the front page `https://chiltuipa.com/` and, with `packaging/site/install/build.sh`, the install page. The front page takes its version, date and "What is new" from the release: `packaging/site/news.jq` reads the part `## What is new` or `## What changed` of the release text and takes the first sentence of the first line of each group (a bold line, then `- ` lines), three to five in all. So keep that shape in the release text. The pictures are `chiltuipa-kitty-home.webp`, `chiltuipa-kitty-search.webp` and `chiltuipa-kitty.webp` of `docs/`; new ones keep the names. The picture for shared links, `packaging/site/preview.jpg`, is made from `preview.html` beside it. `favicon.ico` holds `packaging/desktop/icons/16.png`, `32.png` and `48.png` with 8 bits per channel (Firefox takes no other); make it again when the icon changes. For search engines the build also writes `robots.txt`, `sitemap.xml` with the date of the release, and the data in the front page (`app_data` in `parts.sh`). "What it plays, and from where" names only formats and servers that the guide says work and that a test plays. GitHub Pages publishes a commit only once, so after a change to the site is merged, start the workflow by hand on `main` (Actions, install page, Run workflow), or wait for the daily run: the merge is a new commit.

`https://chiltuipa.com/install/` is made by `.github/workflows/install-page.yml` from the newest GitHub release (`packaging/site/install/build.sh`, with `gh api repos/chiltuipa/chiltuipa/releases/latest`): version, date, file names, sizes and SHA-256 checksums are read from the release, so nothing about a version is in `site/`. It is made again when a release is published and once a day, so a release candidate (a pre-release) never shows. A release that lacks a file (the deb, AppImage, Flatpak or archive) drops that block's line and turns the run red after the page is published; a pull request only runs the test (`tools/tests/install-page/test.sh`, with stored answers) and the accessibility check, and publishes nothing.

Switched on once by the owner of the repository: Settings, Pages, Source "GitHub Actions", and in Settings, Environments, `github-pages`, the deployment rule must also allow the tags `v*` (the run for a published release has the tag as its ref; by default only the default branch may deploy). The job `publish the page` runs in the environment `github-pages` (rights `pages: write` and `id-token: write`, only in that job; the other jobs have `contents: read` or nothing). Once the AUR package is published, set `AUR=1` in `packaging/site/install/config.env` so that the Arch block shows it.

## Two COPR streams

- **aclater/chiltuipa**: final releases only. The tag workflow `copr.yml` calls its webhook for a tag `v0.M.P`. Users who enabled it get every release with `sudo dnf update`.
- **aclater/chiltuipa-beta** (Fedora 44 and 45): release candidates `v0.M.P-rcN` and builds between releases. Its builds are started by hand. For a candidate tag, `copr.yml` ends green with one line saying that the beta project builds it, and calls nothing. A candidate therefore never reaches people who only enabled the normal project.

## Libraries that come with a package

The AppImage carries SQLite, OpenSSL 3 (used only when the system has none) and a PipeWire client library (used only when the system's is older than 0.3.50). The deb for Ubuntu 22.04 and the rpm for RHEL, AlmaLinux and Rocky 9 carry SQLite, and the deb also the PipeWire client library, in `/usr/lib/chiltuipa`, found through the script `/usr/bin/chiltuipa` (`packaging/legacy/chiltuipa.sh`) and by nothing else. Such a library gets security fixes only with our releases, not with the system's updates. Packages never replace a library of the system.
