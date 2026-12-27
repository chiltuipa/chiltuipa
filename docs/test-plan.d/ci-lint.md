order: 110
risk: Lint, documentation, minimum Rust version, dependency advisories, licences and sources
test: clippy, rustdoc, `cargo deny`, workflow linters
where: CI on every pull request
state: exists: `ci.yml` (required: 6 checks), also daily; the version script has its own test (`packaging/proof/version-test.sh`)
