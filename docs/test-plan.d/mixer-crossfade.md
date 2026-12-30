risk: The crossfade of two songs changes a song that plays alone, dips or jumps, doubles the bass, clips, or makes the sound stutter because the mixer waits or allocates
test: `chilpa-chiltuipa-mixer`: `tests/fade.rs` (bit-identical outside a fade, levels within 0.5 dB, no jump, the bass once, no clipping, other rates refused), `tests/properties.rs` (any blocks, lengths, positions, gains and broken samples), `tests/quiet.rs` (no allocation, no lock), unit tests of the crossover (flat within 0.1 dB, 24 dB an octave)
where: `cargo test --locked`
state: partial: the mixer by itself; nothing plays through it yet, and nobody has listened to it
