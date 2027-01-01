order: 131
risk: Two changes that each add a crate conflict in a file both have to edit, or merge cleanly and no longer fit into Chilpa together
test: `.github/scripts/tests/join-test.sh`: two branches that each add a small crate with a text merge one after the other, and the result goes into Chilpa's tree at the pin: its lock is complete, its lint of the layers and its catalogs know both; mistakes in the files of a crate fail with a clear message
where: CI, on every pull request: `drop-in.yml`, called by `.github/scripts/tests/drop-in-test.sh`
state: exists
