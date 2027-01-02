# chilpa-chiltuipa-dj-judge

Listens to a finished change from one song to the next and says whether it is good enough; and a blind test for people. It shares no code with the parts of DJ mode it judges and does not ask them what they did. No network, no model, and of other crates only `serde_json`.

    cargo run --release -p chilpa-chiltuipa-dj-judge -- change.wav --old old.wav --new new.wav [--sheet sheet.json] [--words COMMAND...]

The change has to begin with the old song alone and to end with the new one alone, 4 s or more each. One line for each check with its figure and its limit; the program ends with 0 when all passed, 1 when one failed, 2 when there is no verdict. All files are WAV; for others: `ffmpeg -i song.flac song.wav`. The program works on the listener's own files, and nothing but the figures it prints leaves it, unless a program named with `--words` or `--player` sends the sound on.

## How it listens

1. **Where the songs are.** The rises of loudness in 16 bands are laid over those of both records. Each song is followed through the change in steps of a quarter of a second, while both sound in what the other one does not explain. So the place and the speed of a song are measured. A mix sheet only narrows down where to look, which matters for a song that repeats itself exactly; its gains, speeds and reasons are not read.
2. **How loud each one is.** In short stretches the spectrum of the change is explained as so much of the one record and so much of the other.
3. **What a listener would mind** follows from both, and from the samples themselves. What a record does by itself (a stop, a clipped master, a click) is no fault of the change.

| Check | Figure | Limit |
| --- | --- | --- |
| hole | longest silence that is not on the records | 0.1 s |
| drop | deepest moment in which the level falls and comes back | 6 dB |
| loudness | largest jump from one 2 s to the next | 4 dB |
| clipping | places cut flat at full scale | 0 |
| click | largest step between two samples, against the steps around it | 4 times |
| drums | distance between the hits of both songs: three of four are nearer, in the worst 6 s | 40 ms, aim 15 |
| voices | two speaking or rapping voices at once | 0.3 s |
| word | how deep inside a word a song is cut off or cut in | 80 ms |
| bass | the bass of both songs at once | 1 s |
| notes | share of the notes that lie a half tone beside one of the other song, in the worst 2 s | 0.2 |
| fading | how far the old record has gone down by itself while the new song does not carry yet | 6 dB |
| speed | how far a song is from its own speed; with only drums half of it counts | 5.3 % |
| speed under voice | change of speed within about a second while the voice of that song is heard | 2 % |
| understood | only with `--words`: words that are lost under the other song, of six one after the other | 0.5 |
| sentence | only with `--words`: words that are missing of a sentence that is heard in part | 0 |

A `-` means that there was nothing to measure, for example no drums.

## A speech recogniser as another ear

A voice that is laid over the other song can be too quiet to be understood, and none of the other checks tells. With `--words` a speech recogniser listens: first to the change, then to the record of each song whose voice lies over the other one. What it writes down from the record has to be in the change too, within a second of its place. Words on notes that are held for long are left out, as recognisers repeat themselves there, and so are those of a song that is turned down by more than 12 dB, as it is leaving.

The same program tells where a sentence ends on a record: at a full stop, a question mark or an exclamation mark behind a word, or where nobody speaks for more than 1.5 s. When a song comes or goes near its voice, the line `sentence` counts the words that are missing of a sentence of which others are heard. So a cut at a breath in the middle of a sentence fails, which `word` lets pass. A song counts as gone when it is turned down by more than 12 dB, so a voice that is faded out within its sentence fails too. Words within 0.3 s of that moment are not counted, as recognisers are some tenths of a second off. When no mark is written at all there is a `-`.

The crate brings no recogniser, no model and no download: everything behind `--words` is the command of a program that is on the computer. It gets a WAV file (16 kHz, one channel) as its last word and prints lines such as `[00:00:01.200 --> 00:00:01.600] word`. One word a line is best, as the times are then known. With [whisper.cpp](https://github.com/ggml-org/whisper.cpp) (MIT):

    chiltuipa-dj-judge change.wav --old old.wav --new new.wav --words whisper-cli -m ggml-base.en.bin -ml 1 -sow

The words are compared and not printed. When the program fails, the last line of its error output is shown. There is no verdict then, and none when it prints something in which no line has times in this form: `00:00:01,200` with a comma is not read. What the program does with the sound is its own affair: one that works without the network keeps it on the computer.

Tried once by hand with whisper.cpp, 11 s of a public speech over made-up music, and the other song ever louder (the figure is the part of six words that was lost; the time is for the whole judgement of 30 s on a test machine):

| Voice against the other song | tiny.en | base.en | small.en |
| --- | --- | --- | --- |
| 5 dB louder | 0.17 | 0 | 0.17 |
| 2 dB louder | 0.67 | 0 | 0.33 |
| 1 dB quieter | 0.17 | 0 | 0.17 |
| 4 dB quieter | 1 | 0 | 0.17 |
| 5 dB quieter | | 1 | 0.17 |
| 7 dB quieter | | 0 | 0 |
| 11 dB quieter | | 0 | 1 |
| Time | 4 s | 5 s | 12 to 17 s |

So one model by itself is no proof: each of them lost a whole line once where it, or another one, understood it under louder music. `tiny.en` is too weak. A failed line says where to listen, and asking a second model tells more. Real songs have not been tried.

## What it cannot say

- **The limits come from the plan of DJ mode and from made-up music, not from judged examples.** That holds most for `notes`: 0.2 lies between related chords (0.11) and equal chords a half tone apart (0.33). The blind test and `limits` are there to correct them.
- **Voices are found by arithmetic**, as a row of overtones over one tone that moves. In the made-up songs 67 to 95 % of the seconds with a voice are found, and hardly anything else is taken for one. On real songs this has not been measured. A melody of one instrument counts as a voice, and a note that is held for more than about a second does not.
- Whether a voice can be understood over the other song is checked only with `--words`, and no better than the recogniser hears. Its limit of 0.5 is a first guess. A `-` in that line also means that the recogniser understood next to nothing on the record alone.
- **Whether a sentence is whole is known only as well as the recogniser sets its full stops.** On songs that has not been measured, and lyrics often have none. One that is set wrongly is enough to fail, so a failed line is a reason to listen. Also, the song as a whole is followed and not its voice: when the band plays on and only the voice is taken away within a sentence, or a line is borrowed from another place of the song, `sentence` does not see it.
- **`speed` is stricter than the plan with a voice.** The plan allows 10 % when only drums or a voice are carried over. Chords under a loud voice are not told apart well enough, so a voice always gets the 5 % limit, also when it is alone. What else is there is asked of the record: drums taken out of a full song are judged like the full song. A deep bass with drums and nothing else can count as only drums.
- `notes` reads the notes from the records. A change that shifts the pitch together with the speed can rub without being told.
- `drums` can be about 25 ms too high where the new song is still soft under the old one: two made-up songs whose hits fell together exactly were measured at up to 21 ms in a blend that lets the new one in at 0.4. The limit of 40 ms has room for that, the aim of 15 ms has not.
- In calm music without drums there are stretches in which the speed cannot be measured; there it is not checked.
- A song that was changed much (another pitch, strong effects) may not be found. Then there is no verdict.

## The tests

- `tests/faults.rs`: for each check a change that has this fault and fails in this check, and one just inside the limit that passes everything.
- `tests/pairs.rs`: 40 pairs of made-up songs (same tempo, 5 % apart, half and double, no beat, live drummer, fade, long last chord, quiet singer), each with a plain crossfade of 10 s and with the crossfade of `chilpa-chiltuipa-mixer`; the 20 pairs with the same, nearly the same, half or double tempo also beat on beat with `chilpa-chiltuipa-tempo`. The CI runs them for each pull request that touches this crate or the mixer. The figures:

      cargo test -p chilpa-chiltuipa-dj-judge --test pairs -- --nocapture

- `tests/kinds.rs`: a bass handover, a long blend with live drummers, a change to half or double tempo and a song that climbs to the next tempo, three pairs each, written as a mix sheet and rendered from it by `chilpa-chiltuipa-dj-stream`. All checks have to pass but `voices`, as nobody sings there. That every drum hit is within 15 ms is measured apart, sample by sample. Three more are made of pieces that are heard again:
  - Loops of 1, 2, 4 and 8 beats under the next song, and the drums and bass of one song under the bare beginning of the other, where `notes` is left out: that bass is too deep for it, and it takes the drums for notes. The judge follows a song forwards only and takes a loop for another place of the song, so it gets a record on which the loop is written out.
  - An echo in the tempo of the next song. It fails `drop` and `loudness`, which are left out there: the echo fades before the next song drops in. An echo in the old tempo fails them too. The limits are as they were; listeners have to say which of the two is wrong.
- `tests/made.rs`: the folder that `chiltuipa-dj pairs` writes is read by the blind test, and the judge finds both songs in its clips.
- `tests/notes.rs`: what `chilpa-chiltuipa-dj-plan` says about the notes of two songs before a change is made, against the figure `notes` of the finished sound: five pairs, each from four bars of the old song on. They are within 0.06 of each other.

There is no recording among them: drums, bass, chords and voices are calculated by `tests/common/mod.rs`. A new way to change songs becomes another candidate in `tests/pairs.rs`.

## The blind test

    cargo run --release -p chilpa-chiltuipa-dj-judge -- blind FOLDER

The folder holds pairs `NAME.ours.wav` and `NAME.plain.wav`: a change made by DJ mode and a plain crossfade of the same songs. `chiltuipa-dj pairs SONGS... -o FOLDER` (`chilpa-chiltuipa-dj-stream`) makes such a folder from a list of songs, 20 pairs from 21 songs. The clips are played in mixed order at the same loudness by a program that is on the computer already (`pw-play`, `paplay`, `aplay`, `afplay`, `ffplay`, or `--player COMMAND`), and the page does not say which is which. For each clip it asks whether the change is good or bad and whether anything hurt, for each pair which was better. `1` and `2` play a clip again, `q` stops, and the same command goes on later (Ctrl-C does too, but leaves two clips in the temporary folder). It is plain lines and letters with Enter, so a screen reader reads it as it is.

The answers are kept in `blind.txt` in the folder, or in the file after `--result`: one for each listener. `report FILE...` counts them, listeners with experience as a DJ apart from the others. A listener's test is passed with 16 of 20 changes good, none that hurts, and 15 of 20 no worse than the plain crossfade.

### Limits from the answers

    cargo run --release -p chilpa-chiltuipa-dj-judge -- limits FOLDER FILE... [--words COMMAND...]

For this each pair also needs its records, `NAME.old.wav` and `NAME.new.wav`; `chiltuipa-dj pairs` writes them too. The program judges both clips of each pair that has an answer and prints a table with all figures, separated by tabs, for a file or a spreadsheet. Then it says for each check how many of the disliked clips (bad, or something hurt) and how many of the liked ones are over the limit of today, and which limit would part them best. It names one only with five answers of each kind or more, and only when disliked clips are over it clearly more often than liked ones. It changes nothing: a clip can be disliked for another reason, so somebody has to look before a limit in `src/checks.rs` is moved.

The texts of the program are plain English: it is a tool for those who build and test DJ mode, not a part of the player.
