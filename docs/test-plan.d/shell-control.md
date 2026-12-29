order: 74
risk: Shell control subcommands or headless start leave a broken or silent state, misparse `--` or subcommand-named files, pick the wrong speaker or start playback when `--output` is ambiguous, hang on `--watch`, misparse decades/rules, or ignore `--language` / `:language`
test: `tests/shell_control.rs` (`headless` / `--headless`, `headless --stop`, `toggle`, `next`, `previous`, `seek`, `volume`, `queue add`, `swarm`, `status` / `--json` / `--format` / `--watch`, `--play "90s alt rock"` & `"90s"`, `--output NAME` matching and ambiguity, `playlist new` CLI and `:playlist new NAME RULES`, `-- <name>` file preservation, and error exit codes); `tests/language.rs` (`--language` validation and non-persistence, `:language` / `:go language` self-named menu, Settings language change); `chilpa-chiltuipa-playlists` unit tests
where: `cargo test --locked`
state: exists
