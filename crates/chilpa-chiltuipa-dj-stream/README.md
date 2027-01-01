# chilpa-chiltuipa-dj-stream (`chiltuipa-dj`)

Turns a list of music files into one continuous stream with DJ changes between the songs. Runs without a window, without `chiltuipa`, and without touching any audio device or network.

Connects the existing DJ crates:

- `chilpa-chiltuipa-dj` (shared versioned `SongNotes` and `MixSheet` JSON format)
- `chilpa-chiltuipa-dj-plan` (planner choosing leave/enter points and change kinds)
- `chilpa-chiltuipa-mixer` (two-deck constant-power crossfade with LR4 bass handover and peak guard)
- `chilpa-chiltuipa-beats` (optional beat, bar, phrase and note analysis, with or without model file)
- `chilpa-chiltuipa-voices` (optional voice/line analysis when a model file is provided)

## Commands

```sh
chiltuipa-dj look FILE [--beats] [--beats-model PATH] [--voices-model PATH]
chiltuipa-dj plan FILES... [-o SHEET.json] [--beats] [--beats-model PATH] [--voices-model PATH] [--album]
chiltuipa-dj play SHEET.json [-o OUT.wav | --raw f32|i16] [--rate HZ] [--channels N] [--float]
chiltuipa-dj run FILES... [-o OUT.wav | --raw f32|i16] [--sheet SHEET.json] [--rate HZ] [--channels N] [--float] [--beats] [--album]
chiltuipa-dj pass INPUT OUTPUT [--gain FACTOR] [--rate HZ] [--float]
```

- `look`: streams the file through the BS.1770-4 loudness meter and prints `SongNotes` JSON (`duration`, `rate`, `loudness`, 100 ms `level`, the four `marks`, and `ending`).
- `plan`: analyzes each file and writes a validated `MixSheet` JSON.
- `play`: renders any validated `MixSheet` JSON (including hand-written sheets without `duration`) to a WAV file or raw PCM on stdout.
- `run`: runs `look`, `plan`, and `play` in one command.
- `pass`: passes a single file through untouched when `--gain` is omitted and rate matches (bit-identical for `audioproof`).

## Supported changes

- `joined`: album tracks stay joined sample for sample.
- `last_hit`: next song starts on the last hit or under the last chord; endings worth hearing are never cut.
- `clean_cut`: straight over on the first beat of a bar.
- `echo_and_drop`: last beat repeats once per beat at `0.62×` per repeat, micro-windowed to avoid edge clicks and filtered on a shared 190 Hz Linkwitz-Riley 4th-order high-pass wet bus; next song enters at `enter.after` under the echo.
- `fade`: short crossfade when there is no sure beat or nothing better fits (through `chilpa-chiltuipa-mixer::Mixer::crossfade` when `>= 1 s`).

Sheets requiring borrowed voices (`music != 1.0`, #518) or tempo/speed changes (`speed != 1.0`, #516) parse cleanly in the shared format and are refused with `Error::Unsupported` naming the change index and field.

## Streaming design

- One small trait, `AudioSource`, abstracts decoded audio (rate, channels, optional length, `Waiting`/`Ended`/`Failed` states). Local files use `symphonia` 0.5.5 (same decoder crate Chilpa uses).
- At most two `DeckReader`s are open at once. Each keeps a bounded ~1.2 s lookahead buffer so unexpected EOF or failure triggers a smooth failover fade without a gap.
- Between changes at gain `1.0`, audio passes through `chilpa-chiltuipa-mixer::Mixer` untouched (bit-for-bit identical).
- Sample-rate conversion uses an exact-rational integer-phase Kaiser-windowed sinc FIR resampler (64 taps, zero drift over long streams, group-delay trimmed, bit-exact bypass when rates match).
- During overlapping transitions and echoes, a non-lookahead peak guard keeps samples within `[-1.0, 1.0]`.
- `plan` stays compatible with this renderer by converting any planner-proposed speed-adjusted blend into a same-speed fade until #516 lands.

## Tests

```sh
cargo test -p chilpa-chiltuipa-dj-stream --locked
```

Covers loudness/marks/all ending kinds, `joined` and `pass` bit-identity, `echo_and_drop` 0.62× decay and bass cut, overlapping repeats, `clean_cut`, `last_hit`, `Mixer::crossfade`, slow/failing/unknown-length sources, `music`/`speed` refusal hooks, resampler round-trip/stopband/bypass, multichannel normalization, CLI end-to-end, hand-written sheets, and property tests.
