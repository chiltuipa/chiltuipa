# chilpa-chiltuipa-voices

Where somebody sings, raps or speaks in a song: when each line begins and ends, and the places where a change touches no word. For DJ mode; nothing uses it yet. Plain samples in, times out: no files, no network, no thread, no terminal, nothing of Chilpa's.

```rust
let model = Model::read(&file)?;                              // the bytes of the file at MODEL_URL
let curve = model.listen(Sound { samples: &samples, channels: 2, rate: 44_100 })?;
let found = curve.look();                                     // from the sound alone
let (found, shift) = curve.with_lyrics(&lines);               // with lyrics that have times
found.voices;                                                 // from, to, certainty: as in SongNotes
found.places;                                                 // time, from, to, certainty: the best first
```

Voices are not taken apart from the music, only found.

Whoever takes lyrics from a server limits their size first: the work grows with the number of lines, and with words times places.

## How

1. A small open model says for every 40 ms how surely a voice is there. Of the 447 kinds of sound it knows, 25 count: singing, rap, choir, humming, speech, shouts, a talking crowd and the like. Instruments do not.
2. A pause is where that curve falls and rises again. A line ends and begins on the way between the pause and *its own* voice, not at one level for the whole song, so a quiet beginning is measured against the silence before it. While the model stays sure of a voice, a dip in the curve cuts nothing.
3. Lyrics with times are laid beside the curve first. If all of them are shifted by the same time (up to 5 s), that is put right. Then they say where one line ends and the next begins without a pause, and which moments lie inside a word. If they do not fit, they are not used.

## The model

`frame_mn10` of [PretrainedSED](https://github.com/fschmid56/PretrainedSED), 15.5 MB, code and weights under the MIT licence. It was taught with AudioSet: marks under CC BY 4.0, sound from public videos, much of it under copyright. It is not in this repository or in any package, and this crate does not fetch it. Whoever writes the download asks the listener first and hands the bytes to `Model::read`, which takes only the file with the known checksum. The part of the file that could hold a program (a Python pickle) is never read.

The network is calculated here, in plain Rust. With the real weights it differs from the original program by less than 0.00002.

## How often it is right

Measured on 31 December 2026 with the example `measure` and free music with marks made by people. The music is not in the repository.

| | songs | moments right | pauses of 0.4 s and more found | line begins within 0.1 / 0.2 / 0.3 s | line ends within 0.1 / 0.2 / 0.3 s | best place in each 45 s was free |
| --- | --- | --- | --- | --- | --- | --- |
| [JamendoLyrics](https://huggingface.co/datasets/jamendolyrics/jamendolyrics), words marked | 79 | 87 % | 92 % | 73 / 93 / 96 % | 48 / 73 / 83 % | 95 % of 337 |
| – rock | 16 | 88 % | 95 % | 75 / 94 / 97 % | 42 / 67 / 79 % | 100 % of 67 |
| – hip-hop | 9 | 87 % | 86 % | 82 / 89 / 90 % | 60 / 75 / 82 % | 85 % of 34 |
| – R&B | 2 | 79 % | 73 % | 63 / 83 / 90 % | 34 / 51 / 71 % | 9 of 9 |
| – jazz | 2 | 93 % | 100 % | 88 / 100 / 100 % | 47 / 74 / 86 % | 8 of 8 |
| [Jamendo Corpus](https://zenodo.org/records/2585988), stretches marked | 93 | 88 % | 94 % | 74 / 89 / 93 % | 46 / 76 / 86 % | 92 % of 442 |
| Made mixes, singing | 29 | 93 % | 94 % | 78 / 92 / 96 % | 49 / 84 / 94 % | 29 of 29 |
| – speech made faster, 3 dB above the music | 29 | 95 % | 100 % | 82 / 93 / 94 % | 54 / 89 / 94 % | 29 of 29 |
| – with the echo of a hall | 29 | 91 % | 96 % | 71 / 88 / 93 % | 26 / 61 / 81 % | 29 of 29 |
| – 6 dB below the music | 29 | 88 % | 93 % | 62 / 76 / 82 % | 42 / 66 / 78 % | 29 of 29 |
| – lines that begin 24 dB down and rise for 2 s | 29 | 86 % | 95 % | **19 / 32 / 44 %** | 47 / 82 / 93 % | 29 of 29 |

"Free" means no voice within 50 ms. Within 0.1 s counts only among the pauses that were found. The made mixes put singers from VocalSet and speakers from LibriSpeech over stretches without voice of the Jamendo Corpus. The few numbers in `curve.rs` were chosen on JamendoLyrics and the made mixes (the certainty on every second song of the former); nothing was fitted to the Jamendo Corpus.

Ten instruments by themselves or in front (IRMAS: saxophone, electric and acoustic guitar, trumpet, violin, cello, flute, clarinet, organ, piano; 2 minutes each) were never taken for a voice.

**Certainty of a place** and how often it was free:

| certainty | 0.5 | 0.6 | 0.7 | 0.8 | 0.9 | 0.95 |
| --- | --- | --- | --- | --- | --- | --- |
| JamendoLyrics | 62 % | 67 % | 72 % | 84 % | 93 % | 99 % |
| Jamendo Corpus | 9 % | 15 % | 30 % | 62 % | 85 % | 95 % |

The second row is lower partly because those marks pass over short pauses inside a stretch; how much of it that explains was not looked into. Use places from 0.9 on, and only a plain change below that.

**Lyrics** late or early by up to 3.9 s and unsteady by 0.12 s: the shift was found within 0.2 s in 265 of the 266 cases whose certainty reached the limit of 0.9 (of 316 in all). Lyrics of the wrong song reached it 5 times in 78. They add lines, not exactness: beginnings and ends stay as exact as without them. That no place lies inside a word was tested with made-up curves only.

### Where it fails

- **The end of a line** is within 0.1 s only in about half of the cases. Echo makes it late.
- **Quiet beginnings** that swell are found late, by 0.35 s in the middle. Leave half a second in front of a beginning that matters.
- **R&B** is the worst kind (two songs only): four tenths of the moments without a voice are called one.
- **Hip-hop:** one in seven of the best places was not free.
- Not marked by people as such, so not measured: sampled voices, choirs, a talking crowd, live recordings (only the made hall).

## Two ways compared

On the first 200 s of each song of JamendoLyrics, each at the threshold where most moments are right, before the lines are drawn as above. The two ways from the sound alone (28 measures such as the share and steadiness of the range of voices, how tones glide, and the colour of the sound) learnt from the Jamendo Corpus.

| | moments right | pauses found | their middle free | begins within 0.1 s | ends within 0.1 s |
| --- | --- | --- | --- | --- | --- |
| the model | 89 % | 75 % | 83 % | 59 % | 46 % |
| sound alone, weighted sum | 82 % | 56 % | 77 % | 39 % | 29 % |
| sound alone, decision trees | 83 % | 59 % | 73 % | 45 % | 26 % |

## What it costs

45 s of music in stereo at 44.1 kHz take 2.8 s on one core of a Ryzen 9 5950X that had other work, and 53 MB at the most, the music and the model in it. No graphics card is used. 64-bit ARM was not measured; the example prints it:

    cargo run --release -p chilpa-chiltuipa-voices --example look -- MODEL.pt SONG.wav
