order: 160
risk: A crash or hang from damaged or hostile input: tags, covers, terminal replies, server answers
test: Fuzzing of every parser and decoder this crate runs on outside input (`fuzz/fuzz_targets`, seeds by `fuzz/src/bin/make_seeds.rs`)
where: `.github/scripts/fuzz-run.sh`; short run (60 s a target) on pull requests (`fuzz.yml`), 1800 s a target in `nightly.yml`
state: partial: eight targets for `chiltuipa` plus the targets of `chilpa-remote`, `chilpa-playlists`, `chilpa-lyricview` and `chilpa-mouse`
