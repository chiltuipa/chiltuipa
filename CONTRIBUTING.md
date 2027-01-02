# Contributing

Outside contributions are welcome: bug reports, fixes, features, documentation and test cases.
Chiltuipa is an independent project, not part of Chilpa. Faults in Chilpa itself go to
[Chilpa](https://github.com/vicrodh/chilpa).

## Reporting

- Using Chiltuipa: [docs/guide.md](docs/guide.md) is the user documentation.
- Bugs and requests: open a [GitHub issue](https://github.com/chiltuipa/chiltuipa/issues/new/choose).
  A bug report needs the system and package, the terminal and its size, and the output of
  `chiltuipa --probe`.
- Security problems: privately, as [SECURITY.md](SECURITY.md) says, never in a public issue.

## Changes

- One topic per pull request. A fix and a clean-up are two pull requests.
- Say in the pull request how AI was used, if it was: which tool or model, and for what. Code
  written with AI agents is welcome and is held to the same rules as any other. The project
  itself is built with AI agents, and [docs/models.md](docs/models.md) lists which model did what.
- Start from a user scenario: what someone sees or does, and what should happen. The pull
  request template asks for it, and for the tests that show it.
- Every change has tests, or says why it has none. [docs/test-plan.md](docs/test-plan.md) says
  how to read what is tested today and what is only planned; a row is a file in `docs/test-plan.d/`.
  Add or update the row file only: the table is not committed. `.github/scripts/test-plan.sh check`
  checks the rows and `.github/scripts/test-plan.sh assemble` prints the table.
- Update the README and the docs in the same pull request where the change needs it, and add a
  fragment `changelog/<number>-<slug>.md` (see [releasing](docs/releasing.md#changelog-fragments)) for
  what a user can notice. Do not edit `CHANGELOG.md` in a change.
- Every change gets two reviews, and both are recorded on the pull request: a security review
  (anything that reads from outside, the terminal, files, `unsafe`, dependencies) and a general
  review (correctness, tests, readability, docs).
- `pre-launch` and `main` are protected: changes arrive only through a pull request, and the
  required checks must be green on the pull request: the 18 that [docs/testing.md](docs/testing.md) marks
  "required", among them `clippy + docs`, `test (x86-64)`, `drop-in` and the two review
  statuses `review/security` and `review/general`. See Branches below for which one to target.

## Branches

The branches follow [Chilpa's workflow](https://github.com/vicrodh/chilpa/blob/main/CONTRIBUTING.md), so that the two projects are worked on the same way.

- `main` holds releases only. Every commit on it is a release or a release candidate, and each
  carries its tag.
- `pre-launch` is where work comes together. Every pull request targets it, and the same checks
  and the same two reviews apply as before. The CI runs on every push to it.
- A release is a tested commit of `pre-launch` that moves to `main`, and that same commit gets the
  tag (see [releasing](docs/releasing.md#branches-and-releases)).
- Work branches are named `<type>/<internal|external>/<name>`: `internal` for people with write
  access, `external` for a fork. The types are `feature`, `bugfix`, `hotfix`, `refactor`,
  `release`, `chore` and `docs`. Example: `feature/external/sleep-timer`. The AI agents of this
  project can push only branches called `agent/<name>`, and keep that name.
- Pull requests are merged with a merge commit, so that every author keeps their own commits;
  never with a rebase merge, which would put the committer's address on them.
- A `hotfix` for a repair release branches from the newest release tag and is merged into `main` before the
  final tag (see [releasing](docs/releasing.md#a-repair-release)).

## Building

The repository root is a Cargo workspace with its crates in `crates/`. Chilpa's `chilpa-api` is
a git dependency at a pinned commit ([docs/dependencies.md](docs/dependencies.md)); Cargo fetches
it, and Chilpa's own lock file is the start of `Cargo.lock`.

1. Install the system libraries the sound outputs are built against:
   `.github/scripts/install-deps.sh` (Ubuntu 24.04; on another system, install the same
   development packages by name).
2. `cargo build --locked`
3. `cargo test --locked`

The end-to-end test runs the program in a `tmux` pane, so `tmux` must be installed. The tests
make their own small library and play to a file; they need no sound card.

Before you push, also run what the CI runs:

    cargo clippy --locked --all-targets -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --document-private-items

Do not edit `Cargo.lock` by hand. If a change needs a new dependency, say why in the pull
request; every dependency is checked by `cargo deny`.

## Licence

The code is under the MIT licence ([LICENSE](LICENSE)). Unless you state otherwise, a
contribution you submit for inclusion is licensed the same way.
