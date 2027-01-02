//! Conversion between the shared format (`chilpa-chiltuipa-dj`) and the planner's types
//! (`chilpa-chiltuipa-dj-plan`), plus validation for features deferred to #516 and #518.
use crate::echo::validate_repeats;
use crate::error::{Error, Result};
use chilpa_chiltuipa_dj as fmt;
use chilpa_chiltuipa_dj_plan as plan;

/// Tolerance for checking whether a point value is unity (no speed or music separation requested).
const UNITY_EPS: f64 = 1e-6;

/// Verifies that a [`fmt::MixSheet`] uses only features this renderer implements.
///
/// Leaves explicit seams for:
/// - `#518` (borrowed voices): `leave.music` and `enter.music` with values other than `1.0`.
/// - `#516` (tempo / speed changes): `leave.speed` and `enter.speed` with values other than `1.0`.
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
        if ch.leave.speed.iter().any(|p| (p.value - 1.0).abs() > UNITY_EPS) {
            return Err(Error::Unsupported {
                change: i,
                field: "leave.speed",
                detail: "speed/tempo changes arrive with #516".to_string(),
            });
        }
        if ch.enter.speed.iter().any(|p| (p.value - 1.0).abs() > UNITY_EPS) {
            return Err(Error::Unsupported {
                change: i,
                field: "enter.speed",
                detail: "speed/tempo changes arrive with #516".to_string(),
            });
        }
        validate_repeats(i, &ch.repeats)?;
    }
    Ok(())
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
///
/// Any change that requests a speed change (`speed != 1.0`, deferred to `#516`) is simplified
/// to a same-speed change so that `chiltuipa-dj plan` always emits a sheet `chiltuipa-dj play`
/// can render without error.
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
            let needs_speed = c.enter.speed.iter().any(|pt| (pt.value - 1.0).abs() > UNITY_EPS);
            if needs_speed {
                // Keep the planned timing and bass handover as a plain same-speed fade.
                let length = (c.leave.end - c.leave.begin).max(0.0);
                let mut reason = c.reason.clone();
                reason.push_str(" (Played without speed change; tempo changes arrive later.)");
                return fmt::Change {
                    kind: fmt::Kind::Fade,
                    reason,
                    leave: fmt::Leave {
                        begin: c.leave.begin,
                        end: c.leave.end,
                        gain: if length > 0.0 { vec![fmt::Point { at: length, value: 0.0 }] } else { Vec::new() },
                        music: Vec::new(),
                        speed: Vec::new(),
                    },
                    enter: fmt::Enter {
                        after: c.enter.after,
                        from: c.enter.from,
                        gain: Vec::new(),
                        music: Vec::new(),
                        speed: Vec::new(),
                    },
                    bass: c.bass,
                    repeats: Vec::new(),
                };
            }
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
                    speed: Vec::new(), // Seam for #516 speed changes.
                },
                enter: fmt::Enter {
                    after: c.enter.after,
                    from: c.enter.from,
                    gain: c.enter.gain.iter().map(|pt| fmt::Point { at: pt.at, value: pt.value }).collect(),
                    music: Vec::new(), // Seam for #518 borrowed voices.
                    speed: Vec::new(), // Seam for #516 speed changes.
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
