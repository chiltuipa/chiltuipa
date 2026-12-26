order: 112
risk: Code that no test reaches, an unused dependency, a misspelling, a broken link or a bad changelog fragment
test: `coverage.yml` (line coverage of the whole suite against the floor in `.github/coverage-floor`), `cargo shear`, `typos`, `lychee`, `changelog.sh check`, and `.github/scripts/testing-md-check.sh` (docs/testing.md and the workflows name each other)
where: CI: `coverage.yml`, `docs-check.yml`
state: exists; required: coverage, spelling, unused dependencies; not required: links (offline and online), changelog fragments, docs/testing.md
