order: 111
risk: A dependency moves below what Chilpa tested, or a pull request adds one with an advisory or a licence the project refuses
test: `lock-compare.sh` (the lock against Chilpa's, as a table in the job summary) and `dependency-review.yml` (only what the pull request adds)
where: CI on every pull request; `lock-compare.yml` also on pushes
state: exists; both are required checks
