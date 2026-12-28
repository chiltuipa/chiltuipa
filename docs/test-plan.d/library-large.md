order: 200
risk: Slowness or memory with a large library
test: A library of 100,000 tracks: start, scroll, search, queue
where: before a release
state: partial: `chilpa-chiltuipa-copies` groups 100,000 tracks in three shapes within a time bound (`cargo test`); start, scroll, search and queue on such a library are not tested as a job; one measurement on the rc1 program with 100,000 synthetic files: scan 139 s, home page 2.9 s, albums page 1.5 s, search 0.06 s
