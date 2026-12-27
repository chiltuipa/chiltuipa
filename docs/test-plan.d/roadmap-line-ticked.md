order: 340
risk: The roadmap says a feature is not done when it is, or the other way round
test: `roadmap-check.sh`, with its own tests on saved examples (`.github/scripts/tests/`)
where: CI on every pull request (job `roadmap line ticked`)
state: exists, for a pull request that closes a roadmap issue; not a required check
