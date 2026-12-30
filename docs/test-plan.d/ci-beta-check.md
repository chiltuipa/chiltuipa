order: 115
risk: The nightly beta workflow publishes an unchanged, red or non-main commit
test: `.github/scripts/tests/beta-check-test.sh` (stub `gh` API covering new green commit, unchanged lightweight and annotated tag, `FORCE=true`, first beta, red CI, invalid SHA)
where: CI (`workflow lint` in `ci.yml`)
state: exists (`beta-check.sh` tested; `beta.yml` itself has not run on GitHub yet)
