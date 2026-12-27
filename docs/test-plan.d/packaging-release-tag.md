order: 115
risk: A release tag builds a package from a commit that is not on `main` or did not pass `ci`
test: `copr.yml` refuses such a tag before it calls the COPR webhook
where: tag `v*`
state: exists; the check is in the workflow itself and has no test of its own
