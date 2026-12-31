# chilpa-chiltuipa-mixless

Adapter between Chiltuipa's DJ format (`chilpa-chiltuipa-dj-plan`: `Song`, `SongNotes`, `MixSheet`, `Plan`) and the vendored MPL-2.0 planner crates `mixless-protocol` and `mixless-mixplan` from [backrunner/mixless](https://github.com/backrunner/mixless).

Nothing in `chiltuipa` calls this crate yet. It builds and runs with no sound device, no files and no network.

## Vendoring and licences

- `vendor/mixless-protocol` and `vendor/mixless-mixplan` are copied from `backrunner/mixless` commit `5896796a49b47b9653c969c724ac32d120c64621`.
- Upstream `LICENSE` (MPL-2.0) and `NOTICE` are kept verbatim in `vendor/`. All files under `vendor/mixless-*` remain MPL-2.0.
- No Rust source file under `vendor/*/src/` was edited. Changes to the two `Cargo.toml` manifests (explicit MPL-2.0 metadata, relative path dependency, moving `serde_json` to `[dev-dependencies]` in `mixless-protocol`) are kept apart in `patches/0001-standalone-manifests.patch`.
- Reason for vendoring instead of a git dependency: both this repository's `deny.toml` and upstream Chilpa's unmodified `deny.toml` deny unknown git sources, and offline package builds must not fetch a second git repository.

## Translation contract

- `to_analysis(song, opts)` turns `Song` / `SongNotes` into `mixless_protocol::TrackAnalysis` plus a `Vec<Gap>`. Missing evidence stays empty or `None` (never invented). When `voices` is `None`, bar `vocal_presence` is set to `1.0` with `vocal_confidence: None` so unknown voices stay protected.
- `from_mixplan(old, new, analysis_old, analysis_new, plan)` turns `mixless_protocol::MixPlan` back into `PlanReport` containing our `Plan` / `Change`, a `Vec<Untranslated>` (EQ, filters, FX sends, loops, scratches, drum build, stems, pitch shift, stages, carried offsets, failure reason), and `Vec<String>` warnings for rule #445 violations (tempo stretch above 5 %, pitch shift, failures).
- `plan_pair` and `plan_queue` run `mixless_mixplan::Planner`.
- `order_songs` wraps `mixless_mixplan::order::best_cycle`.
