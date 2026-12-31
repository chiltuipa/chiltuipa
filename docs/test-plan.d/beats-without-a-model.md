risk: A beat, a first beat of the bar or a phrase of DJ mode is wrong and claims to be sure, or one is found where nothing repeats (speech, held chords, noise)
test: `chilpa-chiltuipa-beats`: `tests/made_up.rs` (every beat within 15 ms of the hit at several tempos and rates, a waltz, an upbeat, a changing tempo; low certainty for a tempo that may be half or double and for two signs that disagree; nothing in noise, speech, held chords and silence; phrases on the bar where the song changes; the same answer every time), `tests/properties.rs` (any samples), unit test of the transform
where: `cargo test --locked`
state: partial: made-up music only; not measured against beats tapped by people, and the certainty is not calibrated on real songs
