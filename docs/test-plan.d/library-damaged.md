order: 260
risk: A damaged library, an unreadable folder, a removed music file during play
test: `tests/library_safety.rs` (needs `sqlite3`): the real facade (the `headless` example) is killed with SIGKILL at random moments of a scan; the profile must pass `PRAGMA integrity_check`, read, and a new scan must complete
where: CI, `sound.yml` (10 kills; `CHILTUIPA_KILL_RUNS` raises it; not a required check)
state: partial: the kill during a scan is covered; an unreadable folder, a removed music file during play and a power cut or full disk are not
