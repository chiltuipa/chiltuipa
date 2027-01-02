# chilpa-chiltuipa-dj-stream (`chiltuipa-dj`)

Turns a list of music files into one continuous stream with DJ changes between the songs. Runs without a window, without `chiltuipa`, and without touching any audio device or network.

Connects the existing DJ crates:

- `chilpa-chiltuipa-dj` (shared versioned `SongNotes` and `MixSheet` JSON format)
- `chilpa-chiltuipa-dj-plan` (planner choosing leave/enter points and change kinds)
- `chilpa-chiltuipa-mixer` (two-deck constant-power crossfade with LR4 bass handover and peak guard)
- `chilpa-chiltuipa-tempo` (a song at another speed with the same pitch)
- `chilpa-chiltuipa-beats` (optional beat, bar, phrase and note analysis, with or without model file); a place in the bar that is less certain than 0.4 is written as unknown
- `chilpa-chiltuipa-voices` (optional voice/line analysis when a model file is provided)

## Commands

```sh
chiltuipa-dj look FILE [--beats] [--beats-model PATH] [--voices-model PATH]
chiltuipa-dj plan FILES... [-o SHEET.json] [--beats] [--beats-model PATH] [--voices-model PATH] [--album]
chiltuipa-dj play SHEET.json [-o OUT.wav | --raw f32|i16|i24] [--rate HZ] [--channels N] [--float]
chiltuipa-dj run FILES... [-o OUT.wav | --raw f32|i16|i24] [--sheet SHEET.json] [--rate HZ] [--channels N] [--float] [--beats] [--album]
chiltuipa-dj pairs FILES... -o FOLDER [--beats] [--beats-model PATH] [--voices-model PATH]
chiltuipa-dj pass INPUT OUTPUT [--gain FACTOR] [--rate HZ] [--float]
```

- `look`: streams the file through the BS.1770-4 loudness meter and prints `SongNotes` JSON (`duration`, `rate`, `loudness`, 100 ms `level`, the four `marks`, and `ending`).
- `plan`: analyzes each file and writes a validated `MixSheet` JSON with song paths resolved relative to the sheet's folder.
- `play`: renders any validated `MixSheet` JSON (including hand-written sheets without `duration`) to a WAV file or raw PCM on stdout. Written durations are verified against each file when reported.
- `run`: runs `look`, `plan`, and `play` in one command.
- `pairs`: plans the files as one set and writes the clips of a blind test into an empty or new folder, for each two neighbours the change of DJ mode and a plain crossfade (see below).
- `pass`: passes a single file through untouched when `--gain` is omitted and rate matches. Picks an output depth matching the input (`16`-bit for 8/16-bit, `24`-bit for 24-bit, `32`-bit float for 32-bit float); 32-bit integer PCM, 64-bit float, and lossless inputs with no stated bit depth are written as 32-bit float with a warning on stderr.

Every command refuses to write an output or sheet to the same file as any input (including symlinks, hard links, and alternate path spellings). On Windows, a path in a sheet that names a network share is opened by the operating system.

## Clips for a blind test (`pairs`)

    chiltuipa-dj pairs SONGS... -o FOLDER --beats
    chiltuipa-dj-judge blind FOLDER

21 songs give the 20 pairs that a judgement needs. For the first two songs the folder gets `01.ours.wav` (the change as planned for the whole list), `01.plain.wav` (the last 10 s of the old song over the first 10 s of the new one, at equal power, without the silence at the ends of the files), and `01.old.wav` and `01.new.wav`, the parts of the records both are made of, which `chiltuipa-dj-judge limits` reads. Each clip has 10 s of one song alone before the change and 10 s of the other one behind it, as far as the songs are long enough. Both clips have the same gain for each song.

Which songs a pair has and which change was made stands in `pairs.txt`, and not on the screen: who makes the clips may want to listen too. A pair with less than 5 s of a song alone, or that cannot be read to its end, is named and left out. A song that cannot be read when the files are first looked at ends the command, and the folder stays empty. A pair takes about 30 MB. The clips are pieces of the songs, so the folder is for the listeners and not for a repository.

## Supported changes

- `joined`: album tracks stay joined sample for sample.
- `last_hit`: next song starts on the last hit or under the last chord; endings worth hearing are never cut.
- `clean_cut`: straight over on the first beat of a bar.
- `echo_and_drop`: the last beat repeats and fades to `0.62×` with each beat, filtered on a shared 190 Hz Linkwitz-Riley 4th-order high-pass wet bus; the next song enters at `enter.after` under the echo. The planner gives the echo the tempo of the next song.
- `fade`: short crossfade when there is no sure beat or nothing better fits (through `chilpa-chiltuipa-mixer::Mixer::crossfade` when `>= 1 s`, `leave.gain` explicitly fades to `0`, `enter.gain` is empty, and `bass` swaps near the middle).

- `bass_handover`, `long_blend`, `half_or_double`: both songs play with their beats together. The `speed` points of the new song bring its beats to those of the old one and lead back to its own tempo.
- `speeding_up`: the `speed` points of the old song climb to the tempo of the next one.

Loops have no name of their own: `repeats` with the length of 1 to 8 beats, one right behind the other, in any change. Each joint is a crossing of 5 ms with what lies before the piece in the song, so the hit a piece begins with stays whole, and a loop of a steady song is that song going on. A piece that keeps its bass (`without_bass` is false) loses it when the `bass` of the change changes over, like the old song. Drums of one song under the bare beginning of the other are such a loop, of bars in which nothing else plays.

The mixer goes by the numbers of the sheet and not by these names. The beats are as close as the speed points make them: `meet` of `chilpa-chiltuipa-tempo` gives points that follow a live drummer, the planner one steady speed.

Sheets requiring borrowed voices (`music != 1.0`, #518) parse cleanly in the shared format and are refused with `Error::Unsupported` naming the change index and field. So is a piece that would be repeated (`repeats`) from a song that is not at its own speed there. Repeat entries and total captured audio per change are strictly capped (32 entries, 10 s per slice, 20 s total, 16M samples, 120 s clock span).

## A set for a player (`set`)

`set::SetMaker` is what `:dj` in `chiltuipa` uses. For each song it writes one file that begins with the change out of the song before and ends where the next change begins, and a second one with what is left of the song. A player with a queue plays the first file and behind it the next song's first file, or the second file when there is none: the files meet on the exact sample, so there is no gap either way. A song that is held on the beat of the one before is faster or slower at the beginning of its file and has its own samples again long before the end; `Part::place` and `Part::second` count that in. It also chooses the next song (the nearest tempo, albums in their order) and keeps the loudness of the set even. `SetMaker::begin_again` plans the change out of the song that is heard once more: now, later, of another kind, or into another song; its file goes on where the one that plays ends, or for "now" where the change begins.

## Streaming design

- One small trait, `AudioSource`, abstracts decoded audio (rate, channels, optional length, `Waiting`/`Ended`/`Failed` states). Local files use `symphonia` 0.5.5 with `enable_gapless: true` (matching Chilpa's `chilpa-decode`).
- At most two `DeckReader`s are open at once. Each keeps a bounded ~1.2 s lookahead buffer so unexpected EOF or failure triggers a smooth failover fade without a gap. `Waiting` replies never terminate a source while buffered audio remains; a wall-clock stall timeout applies only when the reserve is empty.
- Between changes at gain `1.0`, audio passes through `chilpa-chiltuipa-mixer::Mixer` untouched (bit-for-bit identical).
- Sample-rate conversion uses an exact-rational integer-phase Kaiser-windowed sinc FIR resampler (80 base taps scaled up with the downsampling ratio up to 1024 taps, zero drift over long streams, group-delay trimmed, bit-exact bypass when rates match).
- During overlapping transitions and echoes, a non-lookahead peak guard keeps samples within `[-1.0, 1.0]`. On bass handovers rendered on the change clock, both ends blend smoothly between dry and crossover-filtered audio to avoid phase clicks.
- A song with `speed` points is stretched between the decoder and the buffer of its deck, so everything behind it counts in what is heard. Before its first change of speed and after the last one the samples go through untouched; it leaves the stretch when the change is over and its own speed is reached. Its place in the file may then be up to about 35 ms beside the calculated one, and the next change begins at the real place.

## Tests

```sh
cargo test -p chilpa-chiltuipa-dj-stream --locked
```

Covers loudness/marks/all ending kinds, `joined` and `pass` bit-identity, `echo_and_drop` 0.62× decay and bass cut, overlapping repeats, loops of 1 to 8 beats against the song that goes on, the bass of a loop, `clean_cut`, `last_hit`, `Mixer::crossfade`, slow/failing/unknown-length sources, the `music` refusal hook, songs at another speed (pitch, place, the samples of the file before and after, slow and broken sources), a set (files that meet on the sample, also when a song is held on the beat of another one, and the place in the song at each second), the clips of a blind test, resampler round-trip/stopband/bypass, multichannel normalization, CLI end-to-end, hand-written sheets, and property tests.
