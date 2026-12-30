order: 200
risk: Slowness or memory with a large library
test: A library of 100,000 tracks: start, scroll, search, queue (`crates/chiltuipa/tests/memory_guard.rs` against `memory_limits.toml`, and `scripts/small-machine.sh` in 0.25 CPU / 512 MiB and 1 CPU / 1 GiB containers for 300 s per round)
where: pull request (`memory.yml`); nightly and by hand (`small-machine.yml`)
state: exists: `memory_guard` checks peak heap and end heap on 1,000 and 100,000 synthetic tracks, album scrolling, search, a 100,000-track queue, and 100 covers; `small-machine.sh` measures real container startup, key-to-frame latency, `memory.peak`, CPU, threads, verified non-silent playback, and OOM status nightly and by hand
