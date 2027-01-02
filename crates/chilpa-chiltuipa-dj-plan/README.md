# chilpa-chiltuipa-dj-plan

Where DJ mode leaves a song, where the next one comes in and which kind of change fits, each with its reason in plain words. In goes what was found out about the songs, out comes what the mixer shall do. It opens no file, makes no sound, has no clock and starts no thread; no Chilpa, no dependency. Nothing uses it yet.

```rust
let mut desk = Desk::new(playing, queue);   // songs with whatever is known about them
desk.ready();                               // the change into the next song: always there when there is a next song
desk.at(position);                          // the song plays on
if let Some(look) = desk.look() { }         // what is worth looking at now; then `looked` and `notes`
desk.notes(id, notes);                      // more is known: a better change may take the place of the ready one
desk.refuse(Fault::VoiceCut);               // a rehearsal found a fault: another place, another kind
desk.changed(position);                     // the change is over, the next song plays
```

`plan(songs, history)` plans a whole queue at once. The field names of the types are those of the shared format (`SongNotes`, `MixSheet`, #498), whose crate takes their place once it is on `main`.

## Where a song is left

- An ending that is a hit or a long chord is played to its end.
- Otherwise a song plays at least 2 minutes 30, and until its last big chorus is over: the last stretch of lines as loud as the song gets. At most its last minute is cut away.
- The place is a beat, best the first of a bar, right after a line has ended, or where a phrase begins in a longer stretch without a voice.
- When nobody has looked for voices, nothing is cut away, except a short near-silent tail (at most 12 s) before the last sound.

The next song always comes in at its first sound. Nothing of a beginning is cut away.

## Which change

| Kind | Only when |
| --- | --- |
| joined | the songs follow each other on the album; or one of them is music to be left alone (classical music, spoken word, live albums), which plays to its end |
| last hit | the ending is a hit or a long chord. The next song starts on the hit or under the chord (the middle of the chord and the end of the sound above near silence); behind the ending when it starts softly or a voice is still there (stopping the wait at the later of the last line and near silence, `-50` LUFS or 36 dB below loud, when the tail is at most 12 s, while the tail keeps decaying underneath); after a breath of 0.3 s when the notes clash (which still waits for `last_sound`). The breath is the silence at the end of the file; when that is shorter, the next song starts where the file ends |
| long blend, bass handover | tempos within 5 %, every beat within 20 ms of one of the other song, all the beats of both on that way sure together (`stretches` of at least 0.9, not only beat by beat), notes that fit as a whole and rub nowhere, no old voice in the second half and no new one in the first, and an old song that is not fading. Eight or four bars |
| half or double | the same, and one song has twice the tempo |
| long blend over a bare beginning | the next song has 3 to 30 s before its drums and its voice, and the notes fit and rub nowhere. They lie under the end of the old song, which is gone when the drums or the voice come in. A beat whose place in the bar is not known counts as drums too |
| echo and drop | the tempos are more than 5 % apart, a line has ended within the last beat of the bar, and the next song starts strongly. The last beat comes again once in each beat of the next song (twice or more when that is much slower), and that song drops in one bar of its own later, on the beat of the echo |
| clean cut | the next song starts strongly, and the tempos are within 4 % or the notes fit |
| fade | always; does not wait past a short near-silent tail (at most 12 s, `-50` LUFS or 36 dB below loud) unless a voice continues into the tail |

The highest score wins: how well the notes fit, a first beat, a phrase, a bare stretch, how little is cut away. A kind is not taken twice in a row, except the plain ones (joined, last hit, fade), and echo and half or double at most once in three changes. When two known songs have nothing better than a fade, the plan says that another song between them would help (`between`).

The 20 ms beat tolerance expects sub-frame beat times; a beat tracker that snaps to a coarse frame grid (for example 50 frames a second, or 20 ms steps) should refine steady windows before calling the planner.

**Notes that rub.** Two songs with the same chords have the same notes by the mean, also when one plays C while the other one plays D flat. So for a blend `rub` also looks at the worst 2 s: how much of the notes of both songs lies a half tone beside a note of the other one, less where one of them is quiet. Above 0.2, the limit of the judge (`chilpa-chiltuipa-dj-judge`), there is no blend at this place, and among the places that are left the one where the chords meet is ahead. The figure against the one that the judge measures in the finished sound:

- In 20 made-up blends the two are at most 0.05 apart (`tests/notes.rs` of the judge).
- In 180 blends of free songs ([JamendoLyrics](https://huggingface.co/datasets/jamendolyrics/jamendolyrics), 64 songs, a plain crossfade of 16 s, notes that fit by the mean, beats not matched) the judge refused 7. `rub` refuses 3 of these and 11 others, so on real songs it sees less than half of what the judge hears. The way it is calculated was chosen among ten on the same songs. The music is not in the repository.

The limits come from the clips judged so far in [#445](https://github.com/chiltuipa/chiltuipa/issues/445) and its parts, or are first guesses (the scores, 3 to 30 s, the last minute). They are constants with names, to be set again from the blind test.

## While music plays

- `ready` is there from the start: with nothing known, the next song right behind this one; with the loudness, an ending or a fade; with beats, voices and notes, the rest.
- Within 10 s of a change nothing better takes its place, because the mixer prepares it. When the listener changes the queue or jumps then, a plain change is there at once, half a second away at the earliest. A next song that was asked for stays asked for, whatever is found out meanwhile, and a jump ends what was left of the change before.
- A rehearsal names a fault, and the planner takes another place or kind, three times at most; then the fade or the ending. A fault in one of these does not count: there is nothing simpler.
- The next song keeps the gain it had when its change was prepared, so its volume makes no step.
- `look` gives out one piece of work at a time: loudness, then beats, then voices, first for the songs of the next change. It learns how fast the computer is. What would not be ready in time is not begun, and all looking stays within a quarter of the playing time of the song. The first piece can take longer than guessed.

Planning anew takes 0.09 ms on one x86-64 core, thirty songs at once 7.9 ms: `cargo run --release -p chilpa-chiltuipa-dj-plan --example cost`. Finding the beats and the voices is what costs time.

## Not here

- Whatever needs voices taken apart, or pieces of a third song: the old voice over the new beat, teasers, hooks, callbacks, a voice moved by a semitone. The shared format cannot say most of it yet.
- Call and answer, and a few bars that move to the next tempo: both are still being judged by ear.
- Whether a line is sung or rapped, and applause: the notes do not say, so every voice is treated as sung.
