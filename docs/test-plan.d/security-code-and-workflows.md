order: 113
risk: A security fault in the Rust code or the workflows
test: CodeQL analysis of Rust and of the workflows; `zizmor --pedantic` on the workflows in `ci.yml`
where: `codeql.yml` on pull requests, pushes and weekly
state: exists; required
