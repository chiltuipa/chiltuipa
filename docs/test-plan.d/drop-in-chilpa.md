order: 130
risk: Our crates do not drop into Chilpa: they do not build or test in its workspace, break its dependency rules (`tools/lint/fast`), bring a licence or advisory its `cargo deny` refuses, put terminal code in a `chilpa-*` core crate, or touch a file the patches do not carry
test: `.github/scripts/drop-in.sh`: Chilpa at the pinned commit, our crates put in by `scripts/setup.sh`, `cargo test --locked` of each crate in Chilpa's tree, its lints, its `cargo deny` (only what our crates add), and a check that only the allowed files changed; then each crate alone
where: CI, required: on every pull request (the crates are built only when it changes the crates, the patches, `scripts/setup.sh`, the manifests or the job), on main and `pre-launch`, nightly; `drop-in.yml` (the job `drop-in` is a required check)
state: exists; the lock that `scripts/setup.sh` joins is checked by `drop-in-lock.sh --check` in the same workflow
