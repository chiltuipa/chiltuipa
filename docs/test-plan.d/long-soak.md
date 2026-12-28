order: 190
risk: Leaks and slow growth in long use
test: `crates/chiltuipa/tests/memory_guard.rs` (`play_hour_ticks`: 14,400 playback ticks = 1 hour) and `scripts/small-machine.sh` (5-minute container run with CPU and `memory.peak`)
where: pull request (`memory.yml`); nightly and by hand (`small-machine.yml`); full multi-hour soak by hand before a release
state: partial: 14,400-tick simulated hour and 5-minute container runs are automated; multi-hour live soak remains manual
