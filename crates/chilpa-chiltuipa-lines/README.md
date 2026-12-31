# chilpa-chiltuipa-lines

Picks which sung or rapped lines from a separated song are worth lifting, and finds where a lifted
line fits over a stretch of the next song. Plain samples and beats go in; plain data and plain-word
reasons come out. No files, no network, no threads, no terminal code.

## Upstream credit and licence

Adapted from [ClubCraft](https://github.com/beneaze/ClubCraft) (`crates/analysis/src/vocals.rs`,
`mashup.rs`, and `dsp.rs`), copyright (c) 2026 The ClubCraft contributors, licensed under
MIT OR Apache-2.0. Both licence texts sit beside this crate in `LICENSE-CLUBCRAFT-MIT` and
`LICENSE-CLUBCRAFT-APACHE`. ClubCraft's names and structure are kept where possible so that
improvements can be shared back upstream.

## What changed from ClubCraft and why

- **Two separated parts instead of four (`src/sound.rs`, `src/vocals.rs`, `src/mashup.rs`)**:
  uses `TwoStems` (voice and music) instead of Demucs's four stems. Leakage detection compares
  the voice spectrum (150 Hz to 6 kHz) against the combined music spectrum, rejects extreme
  high-band-only bleed (> 82 % above ~3.4 kHz), and guards against near-silent vocal stems.
- **Kick-resistant bass chroma in two-stem music (`src/mashup.rs`)**: bass chroma (30–260 Hz)
  and bass RMS are extracted from `music` below 260 Hz, frames with sudden low-band energy spikes
  (kick transients) are attenuated against the local median, and the default bass weight drops
  from `0.45` to `0.30`.
- **Zero new external dependencies (`src/dsp.rs`)**: replaces `rayon` and `realfft` with
  deterministic sequential iteration and a small internal radix-2 forward FFT so no crate is
  added to the workspace lock.
- **Arbitrary sample rates (`src/sound.rs`, `src/dsp.rs`)**: supports `8_000..=768_000` Hz
  (44.1 kHz and below pass through unchanged; higher rates decimate into `22_050..=44_100` Hz)
  and treats non-finite samples as silence.
- **Drifting, doubtful, or missing beats (`src/grid.rs`)**: accepts `chilpa_chiltuipa_beats::Beat`
  slices using piecewise-linear interpolation across real beat times (handling live drummers),
  and falls back to fixed 2-second stretches with lower confidence when beats are missing or
  doubtful (`certainty < 0.25`).
- **20 ms silence edges and word times (`src/lines.rs`)**: every returned line begins and ends
  on a silent 20 ms step (with ClubCraft's 9 dB reverb-dip rule) and never cuts strictly inside
  any supplied `WordTime`.
- **Relative hook alignment (`src/vocals.rs`)**: `hook_between` searches offsets spaced by
  multiples of a bar (or beat) relative to the candidate line's start with ±1 step jitter so
  pickup lines starting between bar lines still match their repeats.
- **Unpitched rap handling (`src/mashup.rs`, `src/place.rs`)**: median per-frame (~93 ms)
  power-chroma Shannon entropy (`>= 0.65`) gated on high non-leaked vocal certainty (`>= 0.55`)
  avoids rejecting rap for harmonic clashes while still running harmony and key-shift checks on
  multi-note sung melodies and keeping bleed filtered out.
- **Shared loudness-invariant voice gate (`src/gate.rs`)**: replaces the fixed `-8 dB` floor in
  both `find_lines` and `place_line` with one shared rule (`check_voice_gate`): active full-band
  voice-to-music ratio `>= -1.0 dB`, sub-bass power below 120 Hz `<= 0.10`, and normalized
  time-domain correlation with the music stem `<= 0.15` (with a `-75 dBFS` silence floor).
  Tuned strictly on openly licensed music and checked on held-out test sets for both Spleeter
  2-stems and SC-Former 4-stem separation.
- **Placement rules from #445 and #518 (`src/place.rs`)**: restricts key shifts to `-1`, `0`,
  or `+1` semitone; allows tempo changes freely up to `±5 %`, with cost up to `±10 %`, and
  refuses above `±10 %`; requires both songs to have certain beats (`NoFitReason::UncertainBeat`
  otherwise); requires sung lines to fit well (`min_harmony = 0.65`, `min_harmony_bar = 0.50`);
  applies the shared `voice_gate` (`NoFitReason::WeakVoice` when refused and dropped by
  `find_lines`); requires the lifted line to end `0.4` to `1.0` s before the next
  singer starts; reports `PlacementResult::NoFit` with a plain-word reason when nothing fits.
- **Duration preference (`src/lines.rs`)**: favours whole lines and hooks of `4` to `12` seconds
  over shorter fragments (`< 4` s) and longer spans (`> 12` s).
- **Removed cache serialisation and structure-model labels**: this crate holds no files, cache,
  or extra models.

## Tests

- `src/dsp.rs`, `src/gate.rs`, `src/grid.rs`, `src/sound.rs`, `src/vocals.rs`, `src/mashup.rs`: unit tests.
- `tests/genres.rs`: synthetic signals for dance music, rock with a live drummer, rap with word
  times, a slow ballad with reverb and no beats, a quiet singer over loud music, and leaked
  music copies.
- `tests/boundaries.rs`: one example just inside and one just outside each limit (gap before the
  next singer, 5 % and 10 % tempo limits, ±1 key shift clamped from ±2, voice gate ratio/sub-bass/correlation and loudness invariance, masking, harmony clash
  with kicks, beat certainty, duration bounds, word boundaries, high-band bleed).
- `tests/properties.rs`: property tests (`proptest`) over arbitrary samples (including `NaN` and
  infinities), rates, lengths, beats, and word spans.
