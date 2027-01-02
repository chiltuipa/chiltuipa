# chilpa-chiltuipa-beats

For a piece of a song: the times of its beats, which beat is the first of the bar, where phrases begin and which notes sound, each with a certainty. For DJ mode; `chilpa-chiltuipa-dj-stream` uses it, on one thread. Plain samples in, plain data out: no files, no network, no global thread pool (a scoped pool is dropped before returning, signalling its workers to stop), no terminal, nothing of Chilpa's.

```rust
let model = Model::read(&file)?;                          // the bytes of the file at MODEL_URL
let found = model.look(&samples, 44_100, 120.0)?;         // one channel, its rate, and the second of the song where it begins
let found = look(&samples, 44_100, 120.0)?;               // the same without the model
for beat in &found.beats {
    // beat.time, beat.place (1 = first of the bar, 0 = unknown), beat.certainty, beat.place_certainty
    // beat.stretch_certainty: that this beat and the next fifteen are all right
}
```

`found.phrases` has the time, the length (4, 8 or 16 bars) and the certainty of each phrase; `found.notes` the strength of the 12 notes for each bar, or for every 2 s where no bar is known. The names are those of the shared `SongNotes`; `place_certainty` is one more, and `stretch_certainty` is what its `stretches` are made of: a beat can be sure while its place is not, and sixteen beats can each be quite sure while one of them is wrong. The same samples give the same answer: nothing is random.

## How

Without the model:

1. **Hits:** the rise of loudness in 24 frequency bands, 100 times a second.
2. **Tempo:** how well the hits repeat after each length of a beat, in windows of 8 s, and the smoothest way through the windows. So a drummer who speeds up is followed.
3. **Beats:** the best chain of hits at that distance. Each beat is then moved to the millisecond where the energy jumps.
4. **First beat of the bar:** two signs are asked separately, the change of chord and the bass drum, for bars of four and of three.
5. **Phrases:** each bar is compared with the one before it, and the four bars ahead with the four behind, in colour and notes. Phrases are counted in fours, eights or sixteens from where the changes add up most. Where no four bars differ from the four before them there is only a loop, and no phrase.

With the model a small network says fifty times a second how likely a beat and a first beat are. Steps 2 and 3 then follow its answers instead of the hits, and the bars, of four, three or two beats, follow its first beats. For a bar of two there is one more sign: the big drum of a samba, which sounds long on the second of two beats, so there is more bass half a beat after it than after the beat beside it. The way without the model still runs beside it as a second opinion.

**The certainty with the model** is a chance learnt from music that people marked. It rises with the model's own odds, with a steady tempo, and where the second opinion names the same beats; it falls where half, double or 3:4 of the tempo would fit as well. For the place in the bar the change of chord is the second sign, and in a bar of two the long drum. A piece in which fewer than eight beats reach 0.4 has no beat.

**The certainty of a phrase** is a chance as well. It rises the further the best way to count in fours stands out from the other three, with both changes at the bar itself, and with the certainty of the bar. Its five numbers were learnt from the parts people marked in 40 songs; without the model it is multiplied by the certainty of the bar.

**The certainty of a stretch**, four bars of four from a beat on, is learnt by itself, for each of the two ways. It falls with the most uneven step between two of the sixteen beats, with the least certain beat (without the model: with the mean of them), and it is higher for fast music than for slow.

## The model

`small0` of [Beat This!](https://github.com/CPJKU/beat_this) by Francesco Foscarin, Jan Schlüter and Gerhard Widmer, 8.5 MB, code and weights under the MIT licence. Its authors say themselves that some of the music it was taught with is under copyright. It is not in this repository; packages can carry it, with the licence text and the credit ([`chilpa-chiltuipa-dj-models`](../chilpa-chiltuipa-dj-models)). `Model::read` takes only the file with the known checksum. The part of the file that could hold a program (a Python pickle) is never read.

The network is calculated here, in plain Rust. With the real weights and music at 22,050 Hz its answers differ from the original program by less than 0.0002, and the spectrum in front of it by less than 0.00005. Other sample rates are changed to 22,050 Hz by a filter of this crate, not by the one of the original, so there the answers differ more (by up to 1.7 at single moments, on a scale from -12 to 10).

Why not a library: measured with the same model, 45 s of music, one thread.

| | time | peak memory | program | crates | licence |
| --- | --- | --- | --- | --- | --- |
| this crate | 4.0 s (A), 5.3 s (B, with all the rest of the work) | 36 MB | 0.4 MB | 11 | MIT |
| [`rten`](https://crates.io/crates/rten) 0.28, which [`beat-this`](https://crates.io/crates/beat-this) uses too | 2.8 s (B) | 416 MB | 4.5 MB | 32 | MIT OR Apache-2.0 |
| [`tract-onnx`](https://crates.io/crates/tract-onnx) 0.23 | 3.2 s (A) | 684 MB | 23.8 MB | 123 | MIT OR Apache-2.0 |
| [`ort`](https://crates.io/crates/ort) 2.0-rc | 4.2 s (B) | 597 MB | 24.6 MB | 69 | MIT OR Apache-2.0; brings a built C++ library |
| [`candle-onnx`](https://crates.io/crates/candle-onnx) 0.11 | does not run this model | | 4.5 MB | 175 | MIT OR Apache-2.0 |

A is a Ryzen AI MAX+ 395, B a Ryzen 9 5950X; both had other work. This crate has no C or C++ in it, so any system with Rust can build it. Of the libraries `rten` fits best. It is twice as fast, but needs eleven times the memory and the model in another format; for a piece looked at in the background the memory counts more.

## How often it is right

Measured on 31 December 2026 with the example `measure` and beats marked by people. The certainty with the model was learnt from every fourth piece; everything below is from the 908 others. The authors kept GTZAN out of the teaching of the network, and the other two sets are not in their list of sources. The music is not in the repository.

- **GTZAN** (748 pieces of 30 s, [marks](https://github.com/CPJKU/beat_this_annotations)): blues, classical, country, disco, hip-hop, jazz, metal, pop, reggae and rock, many with live drummers.
- **BRID** (69 pieces, [source](https://zenodo.org/records/14051323), CC BY 4.0): Brazilian percussion, such as samba and partido alto.
- **Salsa** (91 pieces, [source](https://zenodo.org/records/13120822), CC BY 4.0); the place in the bar is not marked there.

| | GTZAN | BRID | Salsa |
| --- | --- | --- | --- |
| F within 70 ms, with the model / without | 0.79 / 0.62 | 0.89 / 0.87 | 0.59 / 0.19 |
| F within 40 ms | 0.74 / 0.59 | 0.88 / 0.87 | 0.52 / 0.17 |
| F within 15 ms | 0.39 / 0.29 | 0.81 / 0.81 | 0.27 / 0.09 |
| of the beats within 50 ms, those within 15 ms once the whole piece is shifted to its marks | 74 / 80 % | 92 / 93 % | 55 / 54 % |

F is 1 when every marked beat is found and nothing else. A beat that is left out because it is doubtful counts as missed. People mark a beat a little early or late, each in a way of their own; the last row leaves that out. The aim of 15 ms is met where drums are alone, and not in mixed music.

**Certainty of a beat with the model**, and how often it was right: within 40 ms of a mark, and the beats before and after it at the neighbouring marks. In brackets, how many beats.

| certainty | 0.4 | 0.6 | 0.7 | 0.8 | 0.85 | 0.9 |
| --- | --- | --- | --- | --- | --- | --- |
| GTZAN | 63 % (6484) | 62 % (4143) | 75 % (5218) | 81 % (4182) | 86 % (6007) | 91 % (5928) |
| – or half or double the tempo | 78 % | 84 % | 90 % | 94 % | 95 % | 97 % |
| BRID | 55 % (322) | 72 % (232) | 77 % (408) | 92 % (276) | 99 % (670) | 99.7 % (1158) |
| Salsa | 45 % (680) | 62 % (661) | 70 % (832) | 70 % (429) | **54 % (159)** | **28 % (39)** |

Without the model a beat is right more often than it claims in GTZAN and BRID (at 0.8: 92 % and 99.6 %), and hardly ever in salsa (at 0.4: 11 %).

**Whole stretches.** A mix needs four bars that are right from end to end, so ask `stretch_certainty` before two drum tracks are laid over each other, as `chilpa-chiltuipa-dj-plan` does. Stretches of 16 beats that claim at least so much, and how many of them had no wrong beat (measured on 1 January 2027, same pieces):

| stretch certainty at least | 0.7 | 0.8 | 0.85 | 0.9 | 0.925 | 0.95 |
| --- | --- | --- | --- | --- | --- | --- |
| GTZAN, with the model | 597 of 782 | 472 of 577 (82 %) | 377 of 444 (85 %) | 267 of 297 (90 %) | 185 of 204 (91 %) | 98 of 103 (95 %) |
| – the right beats, but up to 70 ms from the marks | 693 | 519 | 404 | 278 (94 %) | 192 (94 %) | 100 (97 %) |
| BRID, with the model | 109 of 111 | 91 of 92 | 73 of 74 | 38 of 39 | 15 of 16 | 2 of 2 |
| Salsa, with the model | 4 of 29 | **0 of 9** | 0 of 5 | 0 of 1 | none | none |
| GTZAN, without the model | 336 of 477 | 256 of 339 (76 %) | 204 of 259 (79 %) | 145 of 168 (86 %) | 84 of 95 (88 %) | 29 of 33 |
| BRID, without the model | 90 of 96 | 71 of 73 | 52 of 55 | 20 of 21 | 12 of 12 | none |
| Salsa, without the model | 0 of 5 | none | none | none | none | none |

Before this number there was only the least certain of the sixteen beats to go by. With the model and every beat at 0.9 or more that gave 176 right stretches of 221 in GTZAN (80 %); at 0.85, 395 of 525 (75 %). The new number finds more right stretches (267) with fewer wrong ones (30 instead of 45).

**It is still a little too sure of itself:** of the stretches that claim 0.9 or more in mixed music, every tenth has a wrong beat. Of those 30, 11 have the right beats and only miss the exact place.

What was tried for this and left out, on the 305 pieces the numbers were learnt from:

- **[`stratum-dsp`](https://crates.io/crates/stratum-dsp) 2.3 as one more opinion** (its tempo, its beats and its own certainty). It names the marked tempo in 68 % of the pieces of GTZAN, 71 % of BRID and 48 % of Salsa; the beats found here do so in 77, 96 and 55 %. With its opinion right stretches were told from wrong ones hardly better in GTZAN and worse in Salsa.
- **Listening twice more**, to the same music 6 % faster and slower: three times the work, no better in GTZAN, a little better in Salsa.
- **The first beat of the bar** (its certainty, the change of chord, the bass drum): no better. Whether the bar is right is a question of its own, see below.

**Certainty of the place in the bar with the model**, where the beat itself was right (measured on 2 January 2027, same pieces), and what it was before this crate knew bars of two:

| certainty | 0.2 | 0.4 | 0.6 | 0.7 | 0.8 |
| --- | --- | --- | --- | --- | --- |
| GTZAN | 74 % (5447) | 86 % (8259) | 93 % (5546) | 96 % (5221) | 87 % (887) |
| – before | 74 % (5479) | 87 % (8231) | 95 % (5600) | 97 % (5243) | 100 % (788) |
| BRID | 38 % (471) | 52 % (610) | 92 % (276) | 98 % (786) | 100 % (562) |
| – before | 32 % (1098) | 26 % (1019) | 21 % (375) | 41 % (79) | 0 % (6) |

The price is paid in GTZAN: a few pieces with such a bass and bars of four are now counted in two, and claim up to 0.81 for it. The limits for the long drum and the certainty of a bar of two come from 24 pieces of BRID and 250 of GTZAN that are not in the table. `chilpa-chiltuipa-dj-stream` keeps a place only from 0.4 on.

**Phrases**, with the model (measured on 2 January 2027). The songs are from the [RWC Music Database](https://zenodo.org/records/18656623) (CC BY-NC 4.0), the parts from the AIST Annotation for it; neither is in the repository. Of the phrases that claim so much, how many begin 4, 8, 12 or more bars after the beginning of a part, or with it; in brackets, how many begin with it, and how many phrases there are:

| certainty | 0.3 | 0.4 | 0.5 | 0.6 | 0.7 to 0.8 | any bar, by chance |
| --- | --- | --- | --- | --- | --- | --- |
| Pop, 60 songs | 31 % (17 % of 70) | 48 % (28 % of 189) | 50 % (34 % of 218) | 61 % (51 % of 187) | 69 % (54 % of 140) | 28 % (15 %) |
| Many styles, 99 songs | 26 % (14 % of 223) | 38 % (25 % of 280) | 43 % (29 % of 240) | 55 % (40 % of 183) | 64 % (50 % of 166) | 27 % (13 %) |
| Jazz, 50 songs | 49 % (33 % of 143) | 47 % (32 % of 165) | 59 % (41 % of 164) | 61 % (43 % of 90) | 62 % (49 % of 74) | 26 % (13 %) |

- A phrase that claims 0.5 is at the beginning of 25 % of the marked parts in pop, 19 % in the many styles and 15 % in jazz. Before this way of counting it was 7 % in pop. Most parts are still missed.
- The certainty is a little too high: by about a tenth in the many styles from 0.5 on and in jazz above 0.7, by about a twentieth in pop above 0.6. In the many styles every fourth to fifth phrase above 0.5 is not even on a first beat of a bar.
- Without the model a phrase hardly ever claims 0.5: at 1 % of the parts in pop and 0.4 % in the other two.
- **The network was taught with this database**, as its authors say, so its beats and bars are better here than in other music, and the phrases perhaps too. None of these songs was used for the five numbers of the phrases.

### Where it fails

- **Samba and its relatives:** without the model the first beat of the bar is nearly always wrong, also where it claims 0.6 to 0.8 (none of 57 was right), because that way counts bars of four and three only. With the model about half of the places that claim 0.4 to 0.6 are wrong; in the pieces this was learnt from these were mostly ones without a long drum.
- **Salsa:** high certainties are wrong as often as right, and none of the nine stretches that claim 0.8 or more was right within 40 ms (six were within 70 ms).
- **Half and double** are the most common mistake of a beat that claims more than 0.6.
- **Phrases:** most beginnings of parts are not found, and of those phrases that claim 0.5 to 0.6 about half are counted from the wrong bar.
- In made-up songs whose tempo changes by a fifth within 32 s, 3 of 55 beats were more than 15 ms from the hit with the model, none without it.

### Small or full model

The authors also have a full model of ten times the size (81 MB). Both in the original program, on the same 90 pieces, the peaks of their answers against the marks:

| small / full model | F within 70 ms | F within 40 ms | first beats, F within 70 ms |
| --- | --- | --- | --- |
| GTZAN (63) | 0.88 / 0.89 | 0.82 / 0.84 | 0.74 / 0.76 |
| – blues, country, jazz, reggae, rock (32) | 0.87 / 0.88 | 0.81 / 0.82 | 0.69 / 0.69 |
| BRID (12) | 0.90 / 0.99 | 0.89 / 0.98 | 0.57 / 0.62 |
| Salsa (15) | 0.65 / 0.63 | 0.55 / 0.54 | not marked |

The full model is a little better in GTZAN and no better in salsa; the clear difference in BRID comes from few pieces. The small one is used here. Whether the difference is heard in a mix was not tested.

### Where there is no beat

Silence, noise, and three made-up pieces each of speech, knocks at any distance and held chords: no beat, with the model and without. Before a piece had to have eight beats of at least 0.4, the model gave up to 29 beats for seven of these fourteen, none of them above 0.32.

## What it costs

Audio is processed in 30 s pieces so long songs never allocate full-song `f64` copies. The network runs on the low-level kernel crates `rten-gemm` (runtime-dispatched AVX-512 / AVX2+FMA on x86-64, NEON on 64-bit ARM, portable fallback elsewhere) and `rten-vecmath` (SIMD softmax and GELU) — not the full `rten` graph runner compared in the table above — inside a scoped `rayon::ThreadPool` created for the call and dropped before it returns (no global thread pool; dropping signals its workers to stop). `Model::look_with_threads` accepts a thread count (`1..=16`) and gives bit-for-bit identical output for every thread count.

On 130.5 s of 48 kHz music (x86-64 desktop under other load, release build, `small0` model):

| | 1 thread | 2 threads | 3 threads | 4 threads |
| --- | ---: | ---: | ---: | ---: |
| before (scalar Rust, full `f64` song) | 12.04 s (132.5 MiB peak, 83.8 MiB delta) | — | — | — |
| after (`rten-gemm` + `rten-vecmath`) | 2.96 s (71.1 MiB peak, 23.6 MiB delta) | 1.74 s (83.5 MiB peak, 34.5 MiB delta) | 1.55 s (92.1 MiB peak, 43.6 MiB delta) | 1.25 s (101.4 MiB peak, 52.5 MiB delta) |

On 45 s of made-up drums (`measure` example, 1 thread): 1.26 s and 67.7 MiB peak with the model, 0.17 s and 22.3 MiB peak without it. Across two free-music test sets (80 songs, 8,355.8 s of audio, 4,405 beats, 1,005 first beats), output matches the previous implementation 100.0 % within 20 ms (`max_diff_ms = 0.000`, 100.0 % first-beat agreement), and 1, 2, 3 and 4 threads produce identical output. Total time for the 80 songs dropped from 785.36 s (`main`, 1 thread) to 197.61 s (1t), 120.70 s (2t), 97.59 s (3t) and 77.44 s (4t). No graphics card is used. On 64-bit ARM (`rten-gemm` and `rten-vecmath` select NEON there) a test measures the time on GitHub's Macs whenever the code changes: the page of the run shows it as the note "finding the beats", with one core, with two and without the model. It uses made-up weights, because the time does not depend on what they are. A small ARM computer and the memory there were not measured; the example prints both on Linux.

## Measuring

    cargo run --release -p chilpa-chiltuipa-beats --example measure -- --model small0.ckpt song.wav song.beats

compares songs with beats marked by people, and with the parts of the song where the file names them, and prints the tables above; without `--model` only the way without it. Without files it shows the time and memory for 45 s of drums, and what is found in made-up songs and in pieces without a beat.
