# chilpa-chiltuipa-tempo

A song at another speed with the same pitch, steady or beat by beat, and a short voice a semitone higher or lower with its own colour. Plain samples in and out; no devices, no network, no terminal, no Chilpa, no dependency. It is for DJ mode ([#445](https://github.com/chiltuipa/chiltuipa/issues/445)): `chilpa-chiltuipa-dj-stream` plays the speed points of a mix sheet with it. The player does not use it yet.

```rust
// Beat on beat: when the beats of the other song are heard, those of this one (seconds of its file) are heard too.
let meeting = meet(&beats_of_the_other, &beats_of_this)?;
let speeds = meeting.speeds.and_then(0.0, 8.0, 1.0)?;              // then, within 8 s, back to its own tempo
let mut song = Stretch::new(44_100, 2, speeds)?;
song.push(&samples);                                               // from second `meeting.from` of the file on
let heard = song.pull(&mut block);

let answer = shift(&voice, 44_100, 1, -1.0)?;                      // a semitone down
```

`Speeds::new` takes the speed points of a mix sheet, and `Speeds::points` gives them back. The same samples and speeds give the same samples, whatever the size of the blocks. At its own speed a song comes out bit by bit as it went in, also after the way back.

## How

- **Speed:** the song is played as recorded. When it has run away from where it should be, it goes on up to 25 ms further ahead or back, at the place that sounds most alike, with a crossing of 24 ms. No crossing touches a drum hit, so each hit is the recorded one, once. Before a hit the song is brought closer to its place.
- **Beats of two songs:** see the next section.
- **Voice:** a sung vowel is one small wave after another. The waves are set closer together or further apart and are not changed themselves, so the pitch moves and the colour stays. Consonants and breath have no such wave and stay as they are.

## Beat on beat

Beats that a program found are a little inexact, some are missing and some are wrong. `Speeds::beats` gives each one a speed of its own and so passes every mistake on to the ear. `meet` allows each beat a few milliseconds and pulls a string tight through that room. Two steady songs get one straight speed; with a drummer who moves, the speed changes only where it has to.

- Twice and half the tempo count as the same. Three to four and two to three are refused, like everything that needs more than 6 % (`MEET_MOST`).
- Each beat gets a number, so a gap of up to 16 beats moves nothing. A beat more than 30 ms from the line through its neighbours is left out and counted in `wrong`, also the first or the last one; more than one in eight, and the songs are refused.
- All are counted from the first beat, and the first two meet. When one of these is more than a quarter of a beat beside its place, the songs are mostly refused.
- Only the stretch in which both songs have beats decides. One list may go on for the rest of its song, with breaks and wrong beats there.
- The room is the smallest from 5 to 15 ms with which the speed changes by no more than 2 % within a second (`BEND_MOST`). When 15 ms are not enough, the songs are refused: a plain change is better than one that staggers.
- `apart` is the greatest distance that is left on paper. `Stretch` adds the distances of the table below.

Made-up songs with drums, bass and chords, changed by the crossfade of `chilpa-chiltuipa-mixer` over 10 s and measured by `chilpa-chiltuipa-dj-judge` on the finished sound (the true beats were given, so mistakes of a beat finder are not in it):

| | pairs | drums apart, three of four hits in the worst 6 s |
| --- | --- | --- |
| same tempo, 5 % apart, half and double | 15 of 15 played | 2 to 12 ms |
| live drummers, both early and late by up to 4, 8 and 12 ms | 3 of 3 played | 9, 9 and 14 ms |
| the same by up to 16 and 20 ms | refused | |

All of them pass the other checks of the judge that were asked (holes, clicks, clipping, bass, cut words, changes of speed), but for one: from about 5 % on the judge finds the song too far from its own speed. Its limit is 5.3 %, and it measures 5.4 % where 5.26 % is played. Whoever plans should stay within 5 %.

It finds no beats and does not choose where two songs meet. What was looked at before: [mixless](https://github.com/backrunner/mixless) (MPL-2.0) plays the second song along an even grid or from beat to beat, which is either too stiff for a live drummer or passes on each mistake.

## Measured

On 27 songs (15 s from the middle of each, many styles), 16 recordings of drums and 16 singing voices, all fetched for the measurement and not kept. Drum hits are compared with the place they should have. "Notes" is how far the spectrum of each moment is from that of the record at the same place: more below 0 dB is closer. "Worst" is the worst tenth of all moments.

| Full songs, speed | 0.90 | 0.94 | 0.96 | 0.98 | 1.02 | 1.04 | 1.06 | 1.10 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| hits, 95 of 100 within | 8.5 ms | 7.8 ms | 7.9 ms | 8.5 ms | 8.3 ms | 7.9 ms | 7.5 ms | 7.5 ms |
| notes | -26 dB | -29 dB | -31 dB | -32 dB | -32 dB | -30 dB | -28 dB | -25 dB |
| notes, worst | -14 dB | -16 dB | -19 dB | -22 dB | -19 dB | -15 dB | -13 dB | -12 dB |

- About 2 of 100 hits are more than 15 ms away, at every speed and with every library alike, so part of that is the measuring.
- **The limit:** nothing breaks at one speed, it gets worse step by step, and faster gets worse sooner than slower. By these figures a full song can be played up to 6 % slower and 4 % faster with the worst moments at -15 dB or better. A voice alone loses less: -18 dB in the worst moments at 10 %. For drums alone the worst moments are at -9 dB at 8 % faster, though every hit stays whole.
- **A semitone** (16 voices, both ways): the pitch is within 3.4 cents in half of all moments and within 19 in 95 of 100. The colour is 2.6 dB from the record; a record that is only turned faster is 5.8 dB away.
- **Processor time** on x86-64, one thread: a minute of two channels in about 0.1 s; a voice of 10 s in about 0.05 s. On 64-bit ARM a test measures the same on GitHub's Macs (Apple silicon) whenever the code changes: the page of the run shows it as the note "a song at another speed". A small ARM computer was not measured; the example `render` without arguments prints the time there.

## Why not a library

Full songs at 0.94 and 1.06, the same music and the same measurement. "Attack" is how much weaker a drum hit jumps up than on the record.

| | Licence | Hits, 95 of 100 within | Attack | Notes | Notes, worst | Times faster than playing |
| --- | --- | --- | --- | --- | --- | --- |
| this crate | MIT | 7.8 / 7.5 ms | 0 / 0 dB | -29 / -28 dB | -16 / -13 dB | 360 |
| Signalsmith Stretch (`signalsmith-stretch` 0.1.3) | MIT, C++ | 1.9 / 1.2 ms | -1.4 / -1.1 dB | -22 / -22 dB | -17 / -17 dB | 72 |
| `timestretch` 0.17.0 | MIT, Rust | 11.3 / 2.0 ms | -0.3 / -0.1 dB | -17 / -18 dB | -11 / -11 dB | 43 |
| Bungee (`bungee-rs` 0.1.1) | MPL-2.0, C++ | 1.5 / 0.9 ms | -1.3 / -0.9 dB | -21 / -21 dB | -16 / -15 dB | 64 |

Rubber Band is GPL and cannot be used here; it was measured once as a yardstick (attack -1.1 dB, notes -13 dB). It is known to sound good, so the notes column shows how close a sound is to the record and not how pleasant it is.

This crate was taken because the drum hits stay whole, most moments are closest to the record, it takes the least time (which counts on small ARM computers), and no package needs a C++ compiler for it. For a semitone its colour is also the closest: 2.6 dB, against 3.1 with Rubber Band and 3.8 with Signalsmith Stretch, whose pitch is steadier (5 cents instead of 19). **Signalsmith Stretch is better in the worst moments of a full song from about 4 % faster on.** If listening shows that this matters, it is the one to take, and `Speeds` stays as it is.

## Limits

- **Nobody has listened to it yet.** The figures say how close the sound is to the record, not whether a change is enjoyed.
- Where drums follow each other within about 40 ms (a roll), there is no room for a crossing between them. The song then runs up to 35 ms off its place and goes on at the right one through a hit.
- `shift` is for one voice alone. For music, or two voices at once, it finds no wave and changes little. The higher the voice, the less is gained over turning the record faster: at 220 Hz and above the harmonics lie too far apart to tell the colour between them.

To hear it: `cargo run --release -p chilpa-chiltuipa-tempo --example render -- speed 1.05 44100 2 < song.f32 > out.f32` (raw 32-bit floats). Without arguments it shows the processor time.
