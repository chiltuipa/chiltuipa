order: 305
risk: The manual page or a shell completion names an option the program does not have, lacks one it has, or is not installed by a package
test: `tests/manual.rs` (the table in `cli.rs` against the options `main.rs` parses; every option in `--help`, the manual page and the bash, zsh and fish text; bash, zsh and fish read their text without error where they are installed; both are printed with no terminal; the page has no tables); `prove.sh` looks for the installed files
where: `cargo test --locked`; `packaging/proof/prove.sh` by hand before a release
state: partial: CI has no zsh or fish, and the package proof is run by hand
