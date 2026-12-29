order: 190
risk: Leaks and slow growth in long use
test: `crates/chiltuipa/tests/memory_guard.rs` (`play_hour_ticks`: 14,400 playback ticks = 1 hour) and `scripts/small-machine.sh` (5-minute container rounds at 0.25 CPU / 512 MiB and 1 CPU / 1 GiB with CPU, `memory.peak`, and verified playback)
where: pull request (`memory.yml`); nightly and by hand (`small-machine.yml`); full multi-hour soak by hand before a release
state: partial: 14,400-tick simulated hour and nightly 5-minute container rounds are automated; multi-hour live soak remains manual
