# chilpa-chiltuipa-mixer

Two songs in, one stream out: the crossfade of DJ mode. Plain interleaved samples (`f32` or `f64`, 1 to 8 channels, 8 to 768 kHz); no devices, no network, no terminal, no Chilpa, no dependency. Nothing uses it yet.

```rust
let format = Format { rate: 48_000, channels: 2 };
let mut mixer = Mixer::new(format)?;          // deck A plays
mixer.cue(format, 1.0)?;                      // the next song goes on deck B, at this gain
mixer.crossfade(start_in, length)?;           // frames from now, frames long
let need = mixer.needed(frames);              // how much of each song the next block takes
let took = mixer.process(song_a, song_b, &mut out);
```

After the fade deck B plays and deck A is free for the next song.

## The fade

- Mids and highs cross with constant power (cosine and sine), so two unrelated songs keep their level.
- The bass, below 190 Hz, changes over once: the old song keeps it until the middle, the new one has it from there, and they cross in a tenth of a second. The split is a 4th-order Linkwitz-Riley crossover, whose two bands add up flat.
- Such a crossover turns the phase around its corner, so a song that goes through it is not the same samples as the song itself. To come in and go out unheard, its corner slides up from 2 Hz in the first eighth of the fade (at most 1.5 s) and back down in the last eighth. While it passes a tone, that tone is shifted by about 2 Hz in a fade of 8 s or more, and by about 20 Hz for a tenth of a second in one of 1 s; shorter fades are refused for this reason.
- Where the bass of one song and the highs of the other meet, near 190 Hz, two unrelated songs are together up to 0.7 dB lower just before the middle. That is what this kind of crossover does.
- Outside a fade a song at gain 1 is copied bit for bit. The first frame of a fade is still the old song, the first frame behind it the new one.
- Each deck has a gain from 0 to 4 (12 dB); a change takes 50 ms in a straight line.

## Clipping

Two loud songs add up to more than full scale at some moments. Inside a fade a guard takes such a frame down to full scale at once, on all channels alike, and gives the level back slowly (0.2 s for all of it). So during a fade no sample is above full scale as long as each song, at its gain, is not above it alone.

What it costs: the tip of the first peak is cut flat, which adds a little distortion for a moment, and two very loud songs lose some level: up to 0.7 dB for dense noise 9 dB below full scale, up to 1 dB with a hard bass drum on top, more for signals no record holds (square waves at full scale). The guard does not look ahead, because that would delay the sound. Quiet songs are not touched. Outside a fade there is no guard: a gain above 1 on a loud song clips, and choosing it is up to the caller.

## While music plays

`process` takes no lock, allocates nothing and does not panic; `tests/quiet.rs` shows the first two, and `tests/properties.rs` runs it on any blocks, lengths, positions, gains and broken samples. The size of the blocks makes no difference to the output.

`cargo run --release -p chilpa-chiltuipa-mixer --example cost` prints the processor time for a second of music. On one core of a Ryzen 9 5950X that had other work, a second of stereo music takes:

| | 48 kHz | 192 kHz |
| --- | --- | --- |
| one song | 0.03 ms | 0.13 ms |
| one song at a gain | 0.11 ms | 0.44 ms |
| crossfade | 2.8 ms (0.28 % of the core) | 11.4 ms (1.1 %) |

On 64-bit ARM a test measures the same on GitHub's Macs (Apple silicon) whenever the code changes: the page of the run shows it as the note "mixing two songs". A small ARM computer was not measured; the example prints the time there.

## Not here

Songs of different rates are refused (`Error::RatesDiffer`); there is no resampling yet. Finding beats, tempo and choosing the next song are not the mixer's. `Error` is worded in plain English for a log; the program that shows it to a listener words it through the catalogs.
