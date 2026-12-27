order: 140
risk: Tests pass only on x86-64
test: The sound-path and library-safety tests (`tests/sound_path.rs`, `tests/library_safety.rs`) on ARM64; the other tests run on x86-64 only
where: `sound.yml`
state: partial: `ci.yml` runs x86-64 only; `sound.yml` runs the sound path and library safety on ARM64 too, on pushes and manual runs, not on pull requests
