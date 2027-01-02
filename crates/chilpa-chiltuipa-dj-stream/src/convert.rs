//! Conversion between the shared format (`chilpa-chiltuipa-dj`) and the planner's types
//! (`chilpa-chiltuipa-dj-plan`), plus validation for features deferred to #518.
use crate::echo::validate_repeats;
use crate::error::{Error, Result};
use crate::pace::check_repeats;
use chilpa_chiltuipa_dj as fmt;
use chilpa_chiltuipa_dj_plan as plan;

/// Tolerance for checking whether a point value is unity (no music separation requested).
const UNITY_EPS: f64 = 1e-6;

/// Verifies that a [`fmt::MixSheet`] uses only features this renderer implements.
///
/// Leaves an explicit seam for `#518` (borrowed voices): `leave.music` and `enter.music` with values
/// other than `1.0`. A piece that would be repeated from a song at another speed is refused too.
pub fn validate_supported(sheet: &fmt::MixSheet) -> Result<()> {
    for (i, ch) in sheet.changes.iter().enumerate() {
        if ch.leave.music.iter().any(|p| (p.value - 1.0).abs() > UNITY_EPS) {
            return Err(Error::Unsupported {
                change: i,
                field: "leave.music",
                detail: "borrowed voices (separating voice from music) arrive with #518".to_string(),
            });
        }
        if ch.enter.music.iter().any(|p| (p.value - 1.0).abs() > UNITY_EPS) {
            return Err(Error::Unsupported {
                change: i,
                field: "enter.music",
                detail: "borrowed voices (separating voice from music) arrive with #518".to_string(),
            });
        }
        validate_repeats(i, &ch.repeats)?;
    }
    check_repeats(sheet)
}

/// Converts shared `SongNotes` into the planner's `SongNotes`.
pub fn notes_to_plan(n: &fmt::SongNotes) -> plan::SongNotes {
    let mark = |m: fmt::Mark| plan::Mark { time: m.time, certainty: m.certainty };
    plan::SongNotes {
        loudness: n.loudness,
        level: n.level.clone(),
        marks: plan::Marks {
            first_sound: n.marks.first_sound.map(mark),
            intro_end: n.marks.intro_end.map(mark),
            outro_start: n.marks.outro_start.map(mark),
            last_sound: n.marks.last_sound.map(mark),
        },
        ending: n.ending.map(|e| plan::Ending {
            kind: match e.kind {
                fmt::EndingKind::Hit => plan::EndingKind::Hit,
                fmt::EndingKind::LongChord => plan::EndingKind::LongChord,
                fmt::EndingKind::Fade => plan::EndingKind::Fade,
                fmt::EndingKind::Cut => plan::EndingKind::Cut,
                fmt::EndingKind::Unknown => plan::EndingKind::Unknown,
            },
            certainty: e.certainty,
        }),
        beats: n.beats.as_ref().map(|bs| {
            bs.iter().map(|b| plan::Beat { time: b.time, place: b.place, certainty: b.certainty }).collect()
        }),
        stretches: n.stretches.as_ref().map(|ss| {
            ss.iter().map(|s| plan::Stretch { from: s.from, to: s.to, certainty: s.certainty }).collect()
        }),
        phrases: n.phrases.as_ref().map(|ps| ps.iter().copied().map(mark).collect()),
        voices: n.voices.as_ref().map(|vs| {
            vs.iter().map(|v| plan::Voice { from: v.from, to: v.to, certainty: v.certainty }).collect()
        }),
        notes: n.notes.as_ref().map(|cs| {
            cs.iter()
                .map(|c| plan::Chroma { from: c.from, to: c.to, strength: c.strength, certainty: c.certainty })
                .collect()
        }),
    }
}

/// Converts a planner `MixSheet` into the versioned shared format `MixSheet`.
pub fn sheet_from_plan(p: &plan::MixSheet) -> fmt::MixSheet {
    let songs = p
        .songs
        .iter()
        .map(|s| fmt::Song { file: s.file.clone(), duration: s.duration, gain: s.gain })
        .collect();
    let changes = p
        .changes
        .iter()
        .map(|c| {
            fmt::Change {
                kind: match c.kind {
                    plan::Kind::Joined => fmt::Kind::Joined,
                    plan::Kind::LastHit => fmt::Kind::LastHit,
                    plan::Kind::CleanCut => fmt::Kind::CleanCut,
                    plan::Kind::EchoAndDrop => fmt::Kind::EchoAndDrop,
                    plan::Kind::Fade => fmt::Kind::Fade,
                    plan::Kind::BassHandover => fmt::Kind::BassHandover,
                    plan::Kind::LongBlend => fmt::Kind::LongBlend,
                    plan::Kind::HalfOrDouble => fmt::Kind::HalfOrDouble,
                },
                reason: c.reason.clone(),
                leave: fmt::Leave {
                    begin: c.leave.begin,
                    end: c.leave.end,
                    gain: c.leave.gain.iter().map(|pt| fmt::Point { at: pt.at, value: pt.value }).collect(),
                    music: Vec::new(), // Seam for #518 borrowed voices.
                    speed: Vec::new(), // The planner only moves the new song.
                },
                enter: fmt::Enter {
                    after: c.enter.after,
                    from: c.enter.from,
                    gain: c.enter.gain.iter().map(|pt| fmt::Point { at: pt.at, value: pt.value }).collect(),
                    music: Vec::new(), // Seam for #518 borrowed voices.
                    speed: c.enter.speed.iter().map(|pt| fmt::Point { at: pt.at, value: pt.value }).collect(),
                },
                bass: c.bass,
                repeats: c
                    .repeats
                    .iter()
                    .map(|r| fmt::Repeat {
                        from: r.from,
                        to: r.to,
                        at: r.at,
                        every: r.every,
                        times: r.times,
                        fade: r.fade,
                        without_bass: r.without_bass,
                    })
                    .collect(),
            }
        })
        .collect();
    fmt::MixSheet::new(songs, changes)
}

/// Plans a queue of songs with their notes into a validated shared [`fmt::MixSheet`].
pub fn plan_songs(songs: &[(String, fmt::SongNotes)], same_album: bool) -> Result<fmt::MixSheet> {
    if songs.is_empty() {
        return Err(Error::NoSongs);
    }
    let plan_songs: Vec<plan::Song> = songs
        .iter()
        .enumerate()
        .map(|(i, (file, notes))| plan::Song {
            id: i as u64,
            file: file.clone(),
            length: notes.duration.unwrap_or(0.0),
            album: if same_album {
                Some(plan::Place { album: 1, number: (i + 1) as u32 })
            } else {
                None
            },
            as_is: false,
            notes: notes_to_plan(notes),
        })
        .collect();
    let set = plan::plan(&plan_songs, &[]);
    let sheet = sheet_from_plan(&set.sheet);
    sheet.check().map_err(|e| Error::BadSheet(e.to_string()))?;
    validate_supported(&sheet)?;
    Ok(sheet)
}
