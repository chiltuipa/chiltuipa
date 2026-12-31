# chilpa-chiltuipa-beats

For a piece of a song: the times of its beats, which beat is the first of the bar, where phrases begin and which notes sound, each with a certainty. Plain samples in, plain data out; no model, no network, no terminal, no Chilpa, no dependency. It is the way for computers without a beat model. Nothing uses it yet.

```rust
let found = look(&samples, 44_100, 120.0)?;   // one channel, its rate, and the second of the song where it begins
for beat in &found.beats {
    // beat.time, beat.place (1 = first of the bar, 0 = unknown), beat.certainty, beat.place_certainty
}
```

`found.phrases` has the time, the length (4, 8 or 16 bars) and the certainty of each phrase; `found.notes` the strength of the 12 notes for each bar, or for every 2 s where no bar is known. The names are those of the shared `SongNotes`; `place_certainty` is one more, because a beat can be sure while its place is not.

## How

1. **Hits:** the rise of loudness in 24 frequency bands, 100 times a second.
2. **Tempo:** how well the hits repeat after each length of a beat, in windows of 8 s, and the smoothest way through the windows. So a drummer who speeds up is followed.
3. **Beats:** the best chain of hits at that distance. Each beat is then moved to the millisecond where the energy jumps.
4. **First beat of the bar:** two signs are asked separately, the change of chord and the bass drum, for bars of four and of three.
5. **Phrases:** the four bars before a bar are compared with the four after it, in notes and colour. Phrases are counted from the bar where they differ most.

The same samples give the same answer: nothing is random.

## What the certainty means

- It is never above 0.8, and what is below 0.1 is left out. Fewer than eight beats are no beat.
- It falls when the hits repeat badly, when no hit is where the beat is expected, and when half, double, 3:4 or 2:3 of the tempo would fit nearly as well. 70 and 160 beats a minute are therefore doubted even when they are right.
- For the place in the bar it is high only when both signs name the same beat, low when only one speaks, and close to nothing when they disagree.
- **It is not calibrated on real music.** The limits were set with made-up drums, chords, noise and speech. How often a beat is right at each level on real songs is open, and until it is measured nothing should match two songs by these beats alone. A classic method like this one was right in about 3 of 10 stretches in an earlier trial on real songs ([#445](https://github.com/chiltuipa/chiltuipa/issues/445)).

## Measuring

    cargo run --release -p chilpa-chiltuipa-beats --example measure -- song.wav song.beats

compares it with beats tapped by people: how many were found within 70, 40 and 15 ms, how many were right at each level of certainty, and the time and memory. Without files it shows the time and memory for 45 s of drums.
