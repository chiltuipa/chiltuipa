order: 310
risk: A music file is written to
test: `tests/library_safety.rs` (needs `sqlite3`): SHA-256 of every music file and the list of files and folders before and after a scan, a second scan and a play session (play, seek, pause, next, queue changes, stop); nothing may change or be added
where: CI, `sound.yml` (x86-64 on pull requests; ARM64 too on pushes and manual runs; not a required check)
state: exists for those actions; not a read-only copy, and tag editing (not in this frontend) is not tested
