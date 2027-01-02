# chilpa-chiltuipa-dj

The two texts the parts of DJ mode share, so that finding beats, finding voices, planning, mixing and judging can be worked on apart. Plain data: it opens no file, makes no sound and knows no Chilpa crate. `chilpa-chiltuipa-dj-stream` uses it.

- `SongNotes`: what was found out about one song. Every part that listens fills in its own fields.
- `MixSheet`: what the mixer shall do. A program plans it, or a person writes it by hand.

Both are JSON with a `version`, today 1. `from_json` and `to_json` refuse unknown fields and versions, numbers out of range, and times out of order or behind the end, and say where: `changes[0].leave.end: 215 s is behind the end at 200 s`. A number comes back as exactly the one that was written. `Error` is worded in plain English for a log or a console program; a window words it through the catalogs.

## SongNotes

```json
{
  "version": 1,
  "duration": 200.0,
  "rate": 44100,
  "loudness": -9.5,
  "level": [-120.0, -31.5, -12.0],
  "marks": {
    "first_sound": { "time": 0.12, "certainty": 1.0 },
    "intro_end": { "time": 14.8, "certainty": 0.6 },
    "outro_start": { "time": 181.0, "certainty": 0.7 },
    "last_sound": { "time": 198.4, "certainty": 1.0 }
  },
  "ending": { "kind": "long_chord", "certainty": 0.8 },
  "beats": [
    { "time": 0.62, "place": 1, "certainty": 0.9 },
    { "time": 1.12, "place": 2, "certainty": 0.9 }
  ],
  "stretches": [{ "from": 0.62, "to": 8.12, "certainty": 0.9 }],
  "phrases": [{ "time": 0.62, "certainty": 0.5 }],
  "voices": [{ "from": 15.1, "to": 18.3, "certainty": 0.9 }],
  "notes": [
    { "from": 0.62, "to": 2.62, "strength": [1.0, 0.0, 0.2, 0.0, 0.7, 0.1, 0.0, 0.8, 0.0, 0.1, 0.0, 0.1], "certainty": 0.8 }
  ]
}
```

- Times are seconds of the file. Only `version` has to be there.
- A missing field means that nobody has looked. An empty list means that somebody looked and there is nothing (no voices in an instrumental); who is not sure leaves it out.
- What is measured (`duration`, `rate`, `loudness`, `level`) stands as it is. What is judged has a `certainty` from 0 to 1.
- `level` is the loudness in LUFS every 100 ms, `-120` for digital silence.
- `ending`: `hit`, `long_chord`, `fade`, `cut` or `unknown`.
- `place` is the place in the bar: 1 is the first beat, 0 is unknown. It has no certainty of its own, so whoever writes it leaves a guess at 0.
- One entry of `stretches` says how sure it is that every beat between two beats is right and none is missing. They overlap. Single beats can each be quite sure while one of them is wrong, so two drum tracks are laid over each other only by this.
- One entry of `voices` is one line that is sung or spoken without a pause. Two singers may overlap.
- `strength` is C, C sharp, D and so on up to B, for each bar or each 2 s.

## MixSheet

An echo and drop: the old song is cut after 180 s, its last beat (0.5 s) repeats eight times, and after one bar the next song starts at full level under the echo.

```json
{
  "version": 1,
  "songs": [
    { "file": "one.flac", "duration": 200.0, "gain": 0.8 },
    { "file": "two.flac", "duration": 240.0 }
  ],
  "changes": [
    {
      "kind": "echo_and_drop",
      "reason": "The tempos are far apart, and a line ends here.",
      "leave": { "begin": 180.0, "end": 180.0 },
      "enter": { "after": 2.0, "from": 0.12 },
      "repeats": [
        { "from": 179.5, "to": 180.0, "at": 0.0, "every": 0.5, "times": 8, "fade": 0.62, "without_bass": true }
      ]
    }
  ]
}
```

A blend of 16 s in which the bass changes over in the middle and the old song goes 4 % faster:

```json
{
  "version": 1,
  "songs": [{ "file": "one.flac" }, { "file": "two.flac" }],
  "changes": [
    {
      "kind": "bass_handover",
      "reason": "Nearly the same tempo, and nobody sings.",
      "leave": {
        "begin": 160.0,
        "end": 176.56,
        "gain": [{ "at": 8.0, "value": 1.0 }, { "at": 16.0, "value": 0.0 }],
        "speed": [{ "at": 4.0, "value": 1.04 }]
      },
      "enter": {
        "after": 0.0,
        "from": 0.5,
        "gain": [{ "at": 0.0, "value": 0.0 }, { "at": 8.0, "value": 1.0 }]
      },
      "bass": 8.0
    }
  ]
}
```

- The first song plays from the start of its file, the last one to the end of its file. There is one change between each two songs.
- `begin`, `end` and `from` are places in a song. Every other time (`after`, `at`, `every`, `bass`) is on the clock of the change, in seconds of what is heard; 0 is the moment the old song reaches `begin`.
- `gain` of a song is a factor for all of it: what brings the songs to one loudness. The points of a change are multiplied by it.
- Between points gain, music and speed move in straight lines; after the last one they stay, also until the next change. The old song starts from what it had, so a first point at 0 can only repeat that. The new song comes in with its first point, or with 1.
- `music` is a gain like that for everything in the song but the voice, from 0 to 1. At 0 the voice is alone: the old one finishes its line over the next song, or the new one comes in before its beat. A mixer that cannot take voice and music apart refuses a sheet in which a value of `music` is not 1.
- `speed` changes the tempo and not the pitch; 1 is as recorded.
- `bass`: until then only the old song has the bass, from then on only the new one. Without it both keep theirs.
- `repeats` are pieces of the old song that are heard again, each time `fade` times as loud as the time before. They may stand in any order.
- `kind` is a name for the listener; the mixer goes by the numbers.
- A sheet is refused when a change begins before the last one is over, or when nothing would be heard between two songs: from 0 until the new song comes in, the old one or a repeat has to play. Only between two times of one repeat a pause of up to 0.1 s is allowed, because a piece played faster than recorded is over before its next time. What plays at gain 0 counts as heard; whether it sounds good is not checked here.
- `duration` may be left out in a sheet written by hand. Who opens the files fills it in and checks again.

A field or a kind more is a change of the format: a program that does not know it refuses the text. The version goes up when something that was there means something else or is gone.
