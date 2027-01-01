# chilpa-chiltuipa-dj-blocks

Standalone DJ analysis and DSP building blocks taken as separate MPL-2.0 files from `mixless`, together with a thin MIT adapter for the DJ types of this repository (`chilpa-chiltuipa-dj-plan`, `chilpa-chiltuipa-beats`, `chilpa-chiltuipa-voices`).

This crate contains no planner, no sound output, no C++, no ONNX Runtime and no network calls. Missing evidence stays unknown (`None` or empty lists) rather than being invented.

## What each block answers

| Module | Question it answers |
| --- | --- |
| `structure` (`dynamics`, `recurrence`) | Where does a song change section (intro, verse, build-up, drop, break, breakdown, chorus, bridge, outro, silence) and where are its phrase boundaries? |
| `rhythm` | Do the low-band attacks match the beat grid, and how well do the rhythmic grooves (straight vs swung/triplet) of two songs fit together? |
| `regime` | Is a pair of windows quantized dance music, a live drummer with shifting tempo, or beatless flow? Also detects mastered fade-out tails. |
| `progression` | How much harmonic tension or clash appears when two songs play together over an aligned overlap, given their pitch-class motion and pitch shifts? |
| `naturalness` | How smooth does a planned change feel across loudness continuity, spectral tilt, stretch/groove fit, overlap length and tail cushion? |
| `send_fx` | Should a boundary cut stay dry, trail off with a tempo-locked echo, or trail off with a rhythm-free reverb? |
| `dsp` | Three-band Linkwitz-Riley isolator, one-knob low-pass/high-pass channel filter, smoother, crossfader gain curves, stereo-linked limiter and seek crossfade. |
| `adapt` | Thin MIT layer translating `Song`, `SongNotes`, `chilpa-chiltuipa-beats::Found` and `chilpa-chiltuipa-voices::Found` into these types and back to `Marks` and `phrases`. |

## Example

```rust
use chilpa_chiltuipa_dj_blocks::{
    apply_structure, from_song_notes, groove_of, regime_of, sections_of, tension_of, Polyline,
};
use chilpa_chiltuipa_dj_plan::{Beat, SongNotes, LEVEL_SECONDS};

let mut notes = SongNotes {
    beats: Some((0..64).map(|i| Beat {
        time: i as f64 * 0.5,
        place: (i % 4) as u8 + 1,
        certainty: 0.9,
    }).collect()),
    level: Some(vec![-14.0; (32.0 / LEVEL_SECONDS) as usize]),
    ..SongNotes::default()
};

let mut analysis = from_song_notes(32.0, &notes);
if let Some((sections, phrases)) = sections_of(&mut analysis) {
    apply_structure(&mut notes, &sections, &phrases);
}

// Missing drum onsets and unmeasured bar drums give honest None values.
assert_eq!(groove_of(&analysis, (0.0, 16.0), &analysis, (0.0, 16.0)), None);
assert_eq!(regime_of(&analysis, (0.0, 16.0), &analysis, (0.0, 16.0)), None);

let span = Polyline { nodes: vec![(0.0, 0.0), (4.0, 8.0)] };
let _tension = tension_of(&analysis, &analysis, &span, &span, 4.0, 0.0, 0.0);
```

## Unknown evidence

- `from_song_notes` sets `drums_measured = false` because `SongNotes` carries no kick, hat, onset, acoustic or ambient measurements. `regime_of` and `naturalness_of` return `None` unless the transition windows have `drums_measured = true` or drum stem frames.
- `sections_to_marks` and `apply_structure` leave `first_sound` and `last_sound` empty because bars cover only downbeats; `dj-plan` should keep existing marks or read them from `level`.
- `apply_structure` replaces `intro_end` and `outro_start` only when the new mark has strictly higher certainty, and keeps existing non-empty `phrases` intact.
- When voices are unknown (`None`), `vocal_presence` is set to `1.0` as a conservative overlap risk, so `structure::detect` can label loud sections `Verse` or `Chorus` without any voice evidence.

## Licence

The crate manifest keeps `license = "MIT"` for the repository-owned files (`src/lib.rs`, `src/adapt.rs`, `tests/`). Each file taken from `mixless` stays a file of its own under `MPL-2.0` with its SPDX header, upstream repository, commit and list of changes. See [docs/dependencies.md](../../docs/dependencies.md) for the standing table.
