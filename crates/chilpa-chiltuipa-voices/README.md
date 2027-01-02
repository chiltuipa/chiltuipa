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
3. Lyrics with times are laid beside the curve first. If all of them are shifted by the same time (up to 5 s), that is put right. Then they say where one line ends and the next begins without a pause, and which moments lie inside a word. A word whose end the lyrics do not say counts until the next one begins, for half a second at the most. If they do not fit, they are not used.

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
| [Dagstuhl ChoirSet](https://zenodo.org/records/4618287), a choir and two quartets in a room, notes marked | 20 takes | 91 % | 100 % of 80 | 45 / 68 / 84 % | 20 / 51 / 74 % | 98 % of 48 |
| Made mixes, singing | 29 | 93 % | 94 % | 78 / 92 / 96 % | 49 / 84 / 94 % | 29 of 29 |
| – speech made faster, 3 dB above the music | 29 | 95 % | 100 % | 82 / 93 / 94 % | 54 / 89 / 94 % | 29 of 29 |
| – with the echo of a hall | 29 | 91 % | 96 % | 71 / 88 / 93 % | 26 / 61 / 81 % | 29 of 29 |
| – 6 dB below the music | 29 | 88 % | 93 % | 62 / 76 / 82 % | 42 / 66 / 78 % | 29 of 29 |
| – lines that begin 24 dB down and rise for 2 s | 29 | 86 % | 95 % | **19 / 32 / 44 %** | 47 / 82 / 93 % | 29 of 29 |
| Made stage: singer 2 dB above the band, both dull and with the echo of a hall | 35 | 93 % | 98 % | 73 / 89 / 93 % | 27 / 56 / 83 % | 35 of 35 |
| – with a crowd 20 dB below the band | 35 | 93 % | 98 % | 68 / 89 / 93 % | 32 / 60 / 86 % | 35 of 35 |
| – with a crowd 10 dB below the band | 35 | 92 % | 97 % | 61 / 85 / 92 % | 34 / 68 / 85 % | 35 of 35 |
| Made samples: a phrase, faster or slower and dull, said twice | 35 | 88 % | 89 % | 71 / 85 / 89 % | 36 / 78 / 86 % | 34 of 35 |
| – short pieces of a voice on the beat, four to eight times | 35 | 67 % | 71 % | 56 / 72 / 74 % | 20 / 57 / 73 % | 33 of 35 |

"Free" means no voice within 50 ms. Within 0.1 s counts only among the pauses that were found. The made mixes put singers from VocalSet and speakers from LibriSpeech over stretches without voice of the Jamendo Corpus. The made stage and the made samples came later (1 January 2027): singers from VocalSet, speakers, crowds and applause from FSD50K, over other songs of the same corpus; nothing was chosen on them. The few numbers in `curve.rs` were chosen on JamendoLyrics and the made mixes (the certainty on every second song of the former); nothing was fitted to the Jamendo Corpus.

Ten instruments by themselves or in front (IRMAS: saxophone, electric and acoustic guitar, trumpet, violin, cello, flute, clarinet, organ, piano; 2 minutes each) were never taken for a voice.

**Crowds and shouts.** Clips of [FSD50K](https://zenodo.org/records/4060432), marked by people, 3 to 5 minutes of each kind, by themselves and as loud as music without a voice under them. The share of the time in which a voice was heard; a clip counts as a voice from its beginning to its end, so its pauses count as missed, and singing and speech are there to compare with:

| | crowd | cheering | shouts | screams | laughter | singing | speech | applause | electric guitar | drums |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| by itself | 66 % | 63 % | 69 % | 66 % | 62 % | 71 % | 53 % | **35 %** | 0 % | 0 % |
| over music | 66 % | 62 % | 60 % | 65 % | 57 % | 64 % | 43 % | 10 % | 0 % | 10 % |

The last three are no voices. Applause is taken for one a third of the time, which costs places at the end of a live recording but cuts into nothing.

**Certainty of a place** and how often it was free:

| certainty | 0.5 | 0.6 | 0.7 | 0.8 | 0.9 | 0.95 |
| --- | --- | --- | --- | --- | --- | --- |
| JamendoLyrics | 62 % | 67 % | 72 % | 84 % | 93 % | 99 % |
| Jamendo Corpus | 9 % | 15 % | 30 % | 62 % | 85 % | 95 % |

The second row is lower partly because those marks pass over short pauses inside a stretch; how much of it that explains was not looked into. Use places from 0.9 on, and only a plain change below that.

**Lyrics** late or early by up to 3.9 s and unsteady by 0.12 s: the shift was found within 0.2 s in 265 of the 266 cases whose certainty reached the limit of 0.9 (of 316 in all). Lyrics of the wrong song reached it 5 times in 78. They add lines, not exactness: beginnings and ends stay as exact as without them.

**The words of the lyrics** take away places that lie inside one. JamendoLyrics, with the times of its own marks moved in the same way:

| the lyrics say | places that touch a voice | places that are free | best place in each 45 s was free |
| --- | --- | --- | --- |
| where lines begin | 1196 | 2781 | 94.4 % of 338 |
| where words begin | 801 | 2673 | 95.3 % |
| where words begin and end | 597 | 2727 | 96.2 % |

### Where it fails

- **The end of a line** is within 0.1 s only in about half of the cases (see below). Echo makes it late, by 0.2 s in the middle for the choirs in their room.
- **Quiet beginnings** that swell are found late, by 0.35 s in the middle. Leave half a second in front of a beginning that matters.
- **R&B** is the worst kind (two songs only): four tenths of the moments without a voice are called one.
- **Hip-hop:** one in seven of the best places was not free.
- **Choirs:** every pause was found, but the borders are the least exact of all: a line begins 0.1 s early and ends 0.2 s late in the middle. Both err to the careful side.
- **Sampled voices:** short pieces on the beat are heard as one line, so the short pauses between them count as wrong moments. Three in ten of the longer pauses are missed too. A place from 0.9 on was free in 94 % of 144.
- Real recordings from a stage were not measured: no free ones with marks were found, so the stage is made. There a crowd 10 dB below the band made the beginnings less exact (61 % instead of 73 % within 0.1 s) and changed little else.

## Ends within 0.1 s: what was tried

The first 100 s of each song and every third made mix (about 80 ends of each kind); the pauses found as above, only their borders moved. Nothing of it is in the crate.

| ends within 0.1 s | JamendoLyrics | made mixes, singing | – echo | – quiet beginnings |
| --- | --- | --- | --- | --- |
| as it is | 53 % | 49 % | 28 % | 49 % |
| a small network over the spectrum around each border, taught with the Jamendo Corpus | 52 % | 61 % | 37 % | 62 % |
| the same, taught with other made mixes as well (the same singers) | 53 % | 68 % | 44 % | 73 % |

- Where the truth is known exactly the network is better. On the marks of people it is not, not even when it is taught with the marks of other songs of JamendoLyrics (55 % on the songs left out, in five parts, from about 600 ends each time). So these marks gave it hardly anything to learn. One reason may be the marks: where a note that fades has ended is hard to say to 0.1 s. That was not looked into.
- Quiet beginnings got only a little better (within 0.1 s 30 % instead of 21 %).
- One more row of weights on the last layer of the model, taught with the Jamendo Corpus and the made mixes, made the ends of JamendoLyrics worse (45 % instead of 50 %, first 150 s).

So there is no second network here: it would be a model in the repository, for a gain that marks of real songs do not show.

## Two ways compared

On the first 200 s of each song of JamendoLyrics, each at the threshold where most moments are right, before the lines are drawn as above. The two ways from the sound alone (28 measures such as the share and steadiness of the range of voices, how tones glide, and the colour of the sound) learnt from the Jamendo Corpus.

| | moments right | pauses found | their middle free | begins within 0.1 s | ends within 0.1 s |
| --- | --- | --- | --- | --- | --- |
| the model | 89 % | 75 % | 83 % | 59 % | 46 % |
| sound alone, weighted sum | 82 % | 56 % | 77 % | 39 % | 29 % |
| sound alone, decision trees | 83 % | 59 % | 73 % | 45 % | 26 % |

## Lyrics without times

Could a program that knows the words say where the lines end? [stable-ts](https://github.com/jianfch/stable-ts) 2.19 (MIT) lays them over the sound with OpenAI's Whisper (code and weights MIT, taught with sound from the internet that is not named). Measured with its own settings on the first 100 s of songs of JamendoLyrics, drawn by a fixed rule, with the words as marked. Errors at pauses of 0.4 s and more:

| | pauses found | line begins within 0.1 / 0.2 / 0.3 s | line ends within 0.1 / 0.2 / 0.3 s |
| --- | --- | --- | --- |
| this crate, without the words, 30 songs | 325 of 352 | 73 / 94 / 96 % | 53 / 76 / 87 % |
| stable-ts with the model `base`, the same songs | 152 of 352 | 33 / 53 / 74 % | 15 / 38 / 55 % |
| this crate, the first 20 of them | 239 of 260 | 70 / 92 / 95 % | 50 / 74 / 85 % |
| stable-ts with the model `small`, these 20 | 117 of 260 | 44 / 67 / 75 % | 15 / 35 / 54 % |

It ends a line about a quarter of a second early and begins the next one early too, so the pause between them is lost in more than half of the cases. It is not lost in the song, though: in each of the 30 songs the words begin within 0.3 s in the middle. So it could give times to lyrics that have none, for `with_lyrics` to use; the borders still come from the curve. It took about 27 s on three threads for a minute of music with `base` and 83 s with `small`, on a machine with other work; this crate takes about 4 s on one. Nothing of it is used here.

[lyrics-aligner](https://github.com/schufo/lyrics-aligner) (code MIT) was not measured: its weights were taught with MUSDB18, which is not free for every use, and it knows the sounds of English only.

## What it costs

45 s of music in stereo at 44.1 kHz take 2.8 s on one core of a Ryzen 9 5950X that had other work, and 53 MB at the most, the music and the model in it. No graphics card is used. On 64-bit ARM a test measures the time on GitHub's Macs (Apple silicon) whenever the code changes: the page of the run shows it as the note "finding the voices". It uses made-up weights, which on x86-64 took as long as the real ones. A small ARM computer was not measured; the example prints time and memory there:

    cargo run --release -p chilpa-chiltuipa-voices --example look -- MODEL.pt SONG.wav
