# Conventions

Everything in this repository follows Chilpa's practices, style and format, and every feature is built the way Chilpa builds its own, so that Chilpa could take any of it as a drop-in. Chilpa is the source of truth, read at the commit this project is pinned to: [`13cd9b4`](https://github.com/vicrodh/chilpa/tree/13cd9b4be0fd343bddad79946e54d919532e84f4). Chilpa's files are linked, never copied; when the pin moves, this page moves with it. This project reads Chilpa's files and builds against its code. It does not open issues, pull requests or comments in Chilpa's repositories, and it has no contact with its maintainer.

Where today's code does not yet follow a rule, [conventions-deviations.md](conventions-deviations.md) lists it with a plan step.

## What the rule covers

- **Features** are fully drop-in crates: behaviour in a core crate `chilpa-chiltuipa-<thing>`, the terminal part in a `chilpa-chiltuipa-tui-<feature>` crate, with their tests and documentation in the same change.
- **The terminal display** fits into Chilpa's workspace as an extra program.
- **Changes to Chilpa's own code** only when nothing else works: small, separate from the feature, in Chilpa's style, carried here as a patch in `scripts/patches/` (this project opens nothing in Chilpa's repositories), and never in the playback-shield paths listed in `tools/lint/playback-shield-paths.txt`.
- **Data formats** of the library, settings, ratings and plugin data (the plugin system is Chilpa's `chilpa-plugin` crate) are never changed.
- **Outside the rule:** packaging, COPR and CI of this repository, and unrelated projects.
- **Dependencies** Chilpa does not have (for example converters for Sonos) are allowed with a written reason, a fitting licence, and as an optional part that the feature works without (the same condition is stated again under Cargo.toml below).

## What applies

**Crate layout.** Every crate of this repository other than the `chiltuipa` program crate is named `chilpa-chiltuipa-<thing>` (or `chilpa-chiltuipa-tui-<feature>` for a terminal part), matching Chilpa's split between core crates (no Qt) and frontend crates (`chilpa-qt-<feature>` in Chilpa). The `chiltuipa-` segment keeps these names from colliding with crates Chilpa may add later, such as `chilpa-radio` or `chilpa-settings`. They still begin with `chilpa-` so Chilpa's conventions and its dependency lint (`tools/lint/arquitectura`) continue to recognize and check them. A frontend talks to [`chilpa-api`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/crates/chilpa-api/src/lib.rs) and to nothing else of Chilpa's; it does not reach into the library or the audio engine ([CONTRIBUTING, where the code lives](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/CONTRIBUTING.md#where-the-code-lives)). A core crate has `src/lib.rs`, integration tests in `tests/` and fixtures in `tests/fixtures/`; see [`chilpa-cast`](https://github.com/vicrodh/chilpa/tree/13cd9b4be0fd343bddad79946e54d919532e84f4/crates/chilpa-cast). Unit tests may sit in the file under `#[cfg(test)]`. A new crate must also fit the dependency graph in [`tools/lint/arquitectura`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/tools/lint/arquitectura), which lists who may depend on whom and caps a file at 1500 lines.

**Cargo.toml.** `version`, `edition`, `license` and `rust-version` come from the workspace (`.workspace = true`): edition 2021, MIT, Rust 1.96 (see the [workspace manifest](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/Cargo.toml)). Dependencies use the same versions as [Chilpa's `Cargo.lock`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/Cargo.lock). A dependency Chilpa does not have yet needs a one-line reason in the manifest, as Chilpa's own manifests give for theirs, and a licence that [`deny.toml`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/deny.toml) allows. A dependency Chilpa does not have needs a written reason and a fitting licence; when it serves an optional feature (for example a converter), the feature must work without it.

**Format and lints.** Chilpa ships no `rustfmt.toml`, no `clippy.toml` and no `[lints]` table, and its CI does not run `cargo fmt` or `cargo clippy`. Its code is hand-formatted in a compact style, and its checks are the scripts in [`tools/lint`](https://github.com/vicrodh/chilpa/tree/13cd9b4be0fd343bddad79946e54d919532e84f4/tools/lint). The rule here is to match the surrounding Chilpa code and to pass those scripts. This repository's own CI runs `cargo clippy --locked --all-targets -- -D warnings`, so the code passes clippy; where a clippy fix would contradict Chilpa's style, allow that lint at the spot with a one-line reason.

**Language and comments.** Identifiers, comments and strings are English, with no emojis. Text that describes the software is plain and direct; first person singular is for personal decisions; no project-wide "we", "us" or "our" ([quick rules](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/CONTRIBUTING.md#quick-rules)). Module docs use `//!` and say why, as in [`chilpa-cast/src/lib.rs`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/crates/chilpa-cast/src/lib.rs).

**User-facing text.** Every string the user reads goes through `chilpa_i18n::t()` or `chilpa_i18n::tf()` ([`chilpa-i18n`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/crates/chilpa-i18n/src/lib.rs)). The English text is the msgid, with no dotted keys. A new or changed string updates all nine catalogs (`de en es fr ja nl pt ru zh_TW`, under [`translations/`](https://github.com/vicrodh/chilpa/tree/13cd9b4be0fd343bddad79946e54d919532e84f4/crates/chilpa-i18n/translations)); an existing string is reused where one fits. Chilpa marks no single string as machine-translated; it says in [`docs/ai-disclosure.md`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/docs/ai-disclosure.md) that the translations other than English, Spanish, Traditional Chinese and German are AI-made and unreviewed. Any catalog text written here is stated the same way in the PR body. [`tools/i18n/extract --check`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/tools/i18n/extract) fails when a msgid is missing.

**Errors.** A user-visible error is an enum whose `Display` calls `t()`, with a crate-level `Result<T>` alias, as in `chilpa-cast`.

**No list of what is missing on the front.** The README, the install page, the release notes and the START texts say what the program does. What it does not do is in the open issues, the roadmap and [known limits](known-limits.md), for whoever looks.

**Playback is shielded.** Sound cards, DACs, exclusive output and native DSD are Chilpa's work and Chilpa's to test. Nothing here changes a path listed in [`tools/lint/playback-shield-paths.txt`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/tools/lint/playback-shield-paths.txt) (the core, audio, decode, DSD, SACD, CD and stream crates, the device backends and several vendored decoders). A change there needs two independent reviews and a listening test on a real DAC, and this project does not make it. Playback is reached only through `chilpa-api`.

**Python.** Chilpa's lint, i18n and release scripts are Python. They are Chilpa's to run; this project runs them unmodified and writes no Python of its own (this project's rule). Exception: `scripts/convert-spleeter.py` and `scripts/verify-spleeter.py` are development-time tools only, used to convert Deezer's TensorFlow v1 Spleeter 2-stems checkpoint into the `CSPL` format and dump reference arrays; they are not shipped in the product and do not run in CI.

## Commits, branches and pull requests

- Subject: `type(scope): what changed`, for example `fix(devices): ...`, in English, no emojis. Today's history uses another style; see the deviations list.
- Branch: `<type>/external/<topic>` with `type` one of `feature`, `bugfix`, `hotfix`, `refactor`, `release`, `chore`, `docs` ([branch naming](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/CONTRIBUTING.md#branch-naming)). Branches pushed by automation here are named `agent/<topic>` because of this repository's push rules; the drop-in names above are used when a change is prepared for Chilpa.
- No `Co-Authored-By` line for a model and no session link in any commit ([authorship and responsibility](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/CONTRIBUTING.md#authorship-and-responsibility)). The human who signs a commit is its author.
- The PR body follows this repository's template (`.github/PULL_REQUEST_TEMPLATE.md`: Summary, User scenario, Tests, AI use). When a change is prepared for Chilpa, its body follows Chilpa's [template](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/.github/pull_request_template.md) instead: Change, Validation (the checks run and what they showed), Resource cost (limits and release of anything new, or why none). In both, each model is named on its own line with its role, as Chilpa's [contribution rules](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/CONTRIBUTING.md#ai--llm-assisted-contributions) ask, and `None` is written if no model was used. [docs/models.md](models.md) is the standing record.
- Keep a PR focused; no large refactor mixed with a feature.

## Changelog

Chilpa keeps its own changelog; this repository's is assembled from fragments so parallel changes do not conflict. A change that a user can notice adds `changelog/<number>-<slug>.md` (first line `type: Added|Changed|Fixed|Removed|Security`, then the entry) and never edits `CHANGELOG.md`; a change with nothing to notice says "no changelog" in its title or body. The release step assembles and deletes the fragments ([releasing](releasing.md#changelog-fragments)).

Test plan rows are files too: a row of [test-plan.md](test-plan.md) is `docs/test-plan.d/<area>-<slug>.md` (lines `risk:`, `test:`, `where:`, `state:` and an optional number `order:`; state starts with exists, partial or planned).
A change adds or edits only its row file. The table is not committed: `.github/scripts/test-plan.sh assemble` prints it, and CI runs `test-plan.sh check` and shows the table in the job summary.

## What runs

This repository's `ci.yml` already runs clippy, rustdoc, the tests on x86-64, the minimum Rust version, `cargo deny`, the workflow linters and the `pin agrees` check. The drop-in job below is a required check: it reports on every pull request.

1. **Chilpa's own lint, unmodified** (a step of the drop-in job). CI checks out Chilpa at the pinned commit and runs its [`tools/lint/fast`](https://github.com/vicrodh/chilpa/blob/13cd9b4be0fd343bddad79946e54d919532e84f4/tools/lint/fast) there. It needs `python3` and `git`; hunspell is optional.
2. **The drop-in job** (`.github/workflows/drop-in.yml`; a required check, reporting on every pull request). CI copies this repository's crates into a clean Chilpa checkout at the pin, applies the patches and what each crate adds ([`scripts/patches/`](../scripts/patches), which `scripts/setup.sh` uses), then in that checkout runs `tools/lint/fast`, `cargo check --locked -p` (for single-crate runs), `cargo nextest run --locked` and `cargo test --locked --doc` for the crates, on Rust 1.96. A change passes only if it does in Chilpa's tree. Anything that needs an edit to a Chilpa file (the graph in `tools/lint/arquitectura`, the `.po` catalogs) is carried in `scripts/patches/`, so the size of what Chilpa would take stays visible.
3. **This repository's own tests and checks**, as in `ci.yml` today.

Item 2 exists; item 1 is its `tools/lint/fast` step. They run on `pull_request` (never `pull_request_target`), check out with `persist-credentials: false`, hold no secrets and have `contents: read` only, so that code from a pull request cannot reach credentials.

### What a crate adds to Chilpa's files

Each crate has a folder `scripts/patches/<crate>/`, and `scripts/patches/join.py` (called by `scripts/setup.sh`) puts all of them into Chilpa's tree. Nothing that every crate would have to edit is committed, so changes that each add a crate do not conflict:

- `arquitectura`: its entry in the list of `tools/lint/arquitectura`, with its comment. Every crate has one.
- `<language>.po`: its texts that Chilpa's catalogs lack, in each of Chilpa's languages. After adding, changing or removing a text run `scripts/patches/join.py --texts CHILPA` with a clone of Chilpa at the pin: it reads the texts out of the code with Chilpa's own tool, keeps the translations and names the texts that still need one. A text that two crates use is in both, with the same words.
- `cargo.toml` and `words.txt`, when it needs them: a part for the end of Chilpa's `Cargo.toml` (a profile), and words for Chilpa's spelling list.

The members of both workspaces are patterns. Chilpa's `Cargo.lock` is joined from Chilpa's at the pin and our own, which decides the versions of what we add ([dependencies](dependencies.md#the-lock-of-chilpas-tree)). Our own `Cargo.lock` is committed and sorted by name: two new crates whose names stand side by side in it still conflict there.

## How a reviewer checks

Read the diff against this page and the pinned files above. For each PR: the crate is in the right place and depends only on what the graph allows; no new dependency without a reason and a Chilpa-matching version; every user-visible string goes through `t()`/`tf()` and the catalogs are complete; no shielded path; the commits have no model attribution and use the subject style; the PR body has Change, Validation, Resource cost and the model lines; the drop-in job is green. A reviewer who finds a rule here that Chilpa does not hold at the pin fixes this page first.
