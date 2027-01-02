# `chilpa-chiltuipa-dj-judge`

Judges a finished change from one song to the next from its sound alone, and a blind test for people; the program `chiltuipa-dj-judge`, for those who build DJ mode and not part of the player. No Chilpa crate; depends on `serde_json` only (`proptest` and our crates of DJ mode for its tests); [README](../../crates/chilpa-chiltuipa-dj-judge/README.md).

## Dependencies

`chilpa-chiltuipa-dj-judge` reads three times from a mix sheet with `serde_json` 1, which Chilpa's lock holds already. For its tests it uses `proptest`, and `chilpa-chiltuipa-mixer`, `chilpa-chiltuipa-tempo` and `chilpa-chiltuipa-dj-stream` (with the sheets of `chilpa-chiltuipa-dj`) as candidates it judges. It plays the clips of the blind test through a program that is on the computer (`pw-play`, `aplay` and so on), so no crate for sound comes with it. A speech recogniser is asked only when somebody names one with `--words`; it is a program on the computer too, and no model comes with the crate.
