//! A song of the queue, and what the planner reads out of its notes.
use crate::format::{Chroma, EndingKind, SongNotes, LEVEL_SECONDS};

/// What is judged with less certainty than this is not known.
pub(crate) const SURE: f64 = 0.6;
/// Beats are laid over those of another song only where a whole stretch is this sure. In mixed music marked by people
/// nine of ten such stretches had no wrong beat (the README of `chilpa-chiltuipa-beats`).
/// That was measured over four bars; eight bars rest on several such claims together.
pub(crate) const SURE_STRETCH: f64 = 0.9;
/// For the marks, the ending and the notes, where a mistake is not heard at once.
const LIKELY: f64 = 0.5;
/// A voice is avoided even when it is only suspected.
const SUSPECTED: f64 = 0.3;
/// The latest time that is taken, in seconds. Keeps every sum of times a number.
const LONGEST: f64 = 1e7;

/// One song of the queue.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    /// The caller's name for this entry of the queue. A song that is in the queue twice has two.
    pub id: u64,
    pub file: String,
    /// In seconds, as the player knows it.
    pub length: f64,
    pub album: Option<Place>,
    /// Play it as it is, to its end: classical music, spoken word, a live album.
    pub as_is: bool,
    /// What is known by now; it may be nothing.
    pub notes: SongNotes,
}

/// Where a song stands on its album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub album: u64,
    /// Counted through all discs.
    pub number: u32,
}

impl Song {
    /// The next song on the same album.
    pub(crate) fn leads_to(&self, next: &Song) -> bool {
        matches!((self.album, next.album), (Some(a), Some(b)) if a.album == b.album && a.number.checked_add(1) == Some(b.number))
    }
}

/// The notes of a song without what cannot be true, and what follows from them. Whatever the notes hold, every time in
/// here is a number inside the song and in order.
pub(crate) struct Known<'a> {
    pub song: &'a Song,
    pub length: f64,
    pub first_sound: f64,
    pub last_sound: f64,
    pub ending: EndingKind,
    pub level: Option<Level>,
    /// Only the sure ones. Empty: no beat to go by.
    pub beats: Vec<(f64, u8)>,
    /// Where every beat is right, in order and without overlap.
    pub stretches: Vec<(f64, f64)>,
    /// Beats in a bar.
    pub bar: usize,
    pub phrases: Vec<f64>,
    /// `None`: nobody has looked, so nothing may be cut and nothing laid over it.
    pub voices: Option<Vec<(f64, f64)>>,
    pub outro_start: Option<f64>,
    pub intro_end: Option<f64>,
}

impl<'a> Known<'a> {
    pub fn new(song: &'a Song) -> Known<'a> {
        let length = if song.length.is_finite() { song.length.clamp(0.0, LONGEST) } else { 0.0 };
        let notes = &song.notes;
        let inside = |t: f64| (0.0..=length).contains(&t);
        let mark = |mark: Option<crate::format::Mark>| mark.filter(|m| m.certainty >= LIKELY && inside(m.time)).map(|m| m.time);
        let level = notes.level.as_deref().and_then(Level::new);
        let first = mark(notes.marks.first_sound).or(level.as_ref().map(|l| l.first)).filter(|t| inside(*t)).unwrap_or(0.0);
        let last = mark(notes.marks.last_sound).or(level.as_ref().map(|l| l.last)).unwrap_or(length).min(length);
        // Marks that contradict each other are worth nothing.
        let (first_sound, last_sound) = if first < last { (first, last) } else { (0.0, length) };

        let mut beats: Vec<(f64, u8)> =
            notes.beats.iter().flatten().filter(|b| b.certainty >= SURE && inside(b.time)).map(|b| (b.time, b.place)).collect();
        beats.sort_by(|a, b| a.0.total_cmp(&b.0));
        beats.dedup_by(|b, a| b.0 - a.0 < 0.1);
        let sure = notes.stretches.iter().flatten().filter(|s| s.certainty >= SURE_STRETCH && inside(s.from) && s.to > s.from);
        let stretches = joined(sure.map(|s| (s.from, s.to.min(length))).collect());
        let bar = beats.iter().map(|b| usize::from(b.1)).max().filter(|most| (2..=7).contains(most)).unwrap_or(4);

        let mut phrases: Vec<f64> =
            notes.phrases.iter().flatten().filter(|p| p.certainty >= LIKELY && inside(p.time)).map(|p| p.time).collect();
        phrases.sort_by(f64::total_cmp);
        let voices = notes.voices.as_ref().map(|voices| {
            let sung = voices.iter().filter(|v| v.certainty >= SUSPECTED && inside(v.from) && v.to > v.from);
            // Two singers who overlap are one stretch with a voice.
            joined(sung.map(|v| (v.from, v.to.min(length))).collect())
        });
        Known {
            song,
            length,
            first_sound,
            last_sound,
            ending: notes.ending.filter(|e| e.certainty >= LIKELY).map_or(EndingKind::Unknown, |e| e.kind),
            level,
            beats,
            stretches,
            bar,
            phrases,
            voices,
            outro_start: mark(notes.marks.outro_start),
            intro_end: mark(notes.marks.intro_end),
        }
    }

    /// Both beats and voices were looked for.
    pub fn looked_at(&self) -> bool { self.song.notes.beats.is_some() && self.voices.is_some() }

    /// The length of a beat around `at`: the middle one of the distances next to it. `None` where no steady beat is.
    pub fn beat_at(&self, at: f64) -> Option<f64> {
        let here = self.beats.partition_point(|b| b.0 < at);
        let near = self.beats.get(here.saturating_sub(8)..(here + 8).min(self.beats.len()))?;
        // A hole in the list is no beat.
        let mut steps: Vec<f64> = near.windows(2).filter_map(|w| Some(w.get(1)?.0 - w.first()?.0)).filter(|s| *s < 2.0).collect();
        if steps.len() < 4 { return None; }
        steps.sort_by(f64::total_cmp);
        let middle = steps.get(steps.len() / 2).copied()?;
        let steady = steps.iter().filter(|s| (**s - middle).abs() < middle * 0.12).count();
        (steady * 4 >= steps.len() * 3).then_some(middle)
    }

    /// Whether every beat from one beat to another is right for sure. Not knowing counts as no.
    pub fn sure_through(&self, from: f64, to: f64) -> bool { self.stretches.iter().any(|s| s.0 <= from && s.1 >= to) }

    /// The first beat of the bar that the song begins on or right behind.
    pub fn first_downbeat(&self) -> Option<f64> { self.beats.iter().find(|b| b.1 == 1).map(|b| b.0) }

    /// The first beat that is the first of a bar, or may be: a beat whose place is not known is there all the same.
    pub fn first_full_beat(&self) -> Option<f64> { self.beats.iter().find(|b| b.1 <= 1).map(|b| b.0) }

    /// What is heard before the first beat of a bar, when that is less than a bar: 0 when nothing is known.
    pub fn upbeat(&self) -> f64 {
        let Some(down) = self.first_downbeat() else { return 0.0 };
        let bar = self.beat_at(down).unwrap_or(0.5) * self.bar as f64;
        let before = down - self.first_sound;
        if before > 0.0 && before < bar { before } else { 0.0 }
    }

    /// Whether a voice is heard between two places. Not knowing counts as yes.
    pub fn sung(&self, from: f64, to: f64) -> bool {
        self.voices.as_ref().is_none_or(|voices| voices.iter().any(|v| v.0 < to && v.1 > from))
    }

    /// The end of the last line that is over at `at`.
    pub fn line_end(&self, at: f64) -> Option<f64> {
        self.voices.iter().flatten().map(|v| v.1).take_while(|end| *end <= at).last()
    }

    pub fn first_voice(&self) -> Option<f64> { self.voices.as_ref()?.first().map(|v| v.0) }

    /// How loud the first two seconds are against the loud parts of the song, in dB.
    pub fn opening(&self) -> Option<f64> {
        let level = self.level.as_ref()?;
        Some(level.mean(self.first_sound, self.first_sound + 2.0)? - level.loud)
    }

    /// Starts strongly enough to stand without the old song.
    pub fn starts_strong(&self) -> bool { self.opening().is_some_and(|o| o > -6.0) }

    /// Starts so softly that another song would cover it.
    pub fn starts_soft(&self) -> bool { self.opening().is_some_and(|o| o < -10.0) }

    /// The end of the last big chorus: of the last stretch of lines that is as loud as the song gets. Without a voice,
    /// the start of the outro or the last half minute. `None` when it is not known, and then the song plays to its end.
    pub fn told_all(&self) -> Option<f64> {
        let (voices, level) = (self.voices.as_ref()?, self.level.as_ref()?);
        let outro = self.outro_start.unwrap_or(self.last_sound - 30.0).max(0.0);
        // Lines with less than 8 s between them belong together.
        let mut stretches: Vec<(f64, f64)> = Vec::new();
        for voice in voices {
            match stretches.last_mut() {
                Some(before) if voice.0 - before.1 < 8.0 => before.1 = voice.1,
                _ => stretches.push(*voice),
            }
        }
        let big = |s: &&(f64, f64)| s.1 - s.0 >= 8.0 && level.mean(s.0, s.1).is_some_and(|l| l > level.loud - 3.0);
        Some(stretches.iter().rev().find(big).map_or(outro, |s| s.1))
    }

    /// Where the song stops being louder than near silence, never before [`Known::first_sound`] or after [`Known::last_sound`].
    pub fn audible_end(&self) -> f64 {
        self.level.as_ref().map_or(self.last_sound, |l| l.audible_last(self.last_sound).clamp(self.first_sound, self.last_sound))
    }

    /// The end of the last voice line that begins before [`Known::last_sound`], clamped to [`Known::last_sound`].
    pub fn last_voice_end(&self) -> Option<f64> {
        self.voices.as_ref()?.iter().rev().find(|v| v.0 < self.last_sound).map(|v| v.1.min(self.last_sound))
    }
}

/// How strong the 12 notes are between two places, when at least half of it is known.
pub(crate) fn strengths(notes: &[Chroma], from: f64, to: f64) -> Option<[f64; 12]> {
    let (mut sum, mut known) = ([0.0; 12], 0.0);
    for piece in notes.iter().filter(|n| n.certainty >= LIKELY) {
        let part = piece.to.min(to) - piece.from.max(from);
        if !(part > 0.0 && piece.strength.iter().all(|s| (0.0..=1.0).contains(s))) { continue; }
        known += part;
        for (sum, strength) in sum.iter_mut().zip(piece.strength) { *sum += strength * part; }
    }
    (known > 0.0 && known >= (to - from) / 2.0).then_some(sum)
}

/// Pieces that overlap or touch, as one; in order.
fn joined(mut pieces: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut apart: Vec<(f64, f64)> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match apart.last_mut() {
            Some(before) if piece.0 <= before.1 => before.1 = before.1.max(piece.1),
            _ => apart.push(piece),
        }
    }
    apart
}

/// How well the notes of two stretches fit: 1 for the same ones, about 0 for chance, below 0 when they avoid each other.
pub(crate) fn likeness(old: &Known, (a, b): (f64, f64), new: &Known, (c, d): (f64, f64)) -> Option<f64> {
    let (x, y) = (strengths(old.song.notes.notes.as_deref()?, a, b)?, strengths(new.song.notes.notes.as_deref()?, c, d)?);
    let (mx, my) = (x.iter().sum::<f64>() / 12.0, y.iter().sum::<f64>() / 12.0);
    let product = |f: &[f64; 12], mf: f64, g: &[f64; 12], mg: f64| f.iter().zip(g).map(|(f, g)| (f - mf) * (g - mg)).sum::<f64>();
    let size = (product(&x, mx, &x, mx) * product(&y, my, &y, my)).sqrt();
    (size > 1e-9).then(|| product(&x, mx, &y, my) / size)
}

/// How far two tempos are apart: 0.05 for 5 %. Twice as fast counts as the same.
pub(crate) fn apart(old: f64, new: f64) -> f64 {
    let ratio = old / new;
    [0.5, 1.0, 2.0].into_iter().map(|fold| (ratio * fold - 1.0).abs()).fold(f64::INFINITY, f64::min)
}

/// The loudness of a song over time.
pub(crate) struct Level {
    raw: Vec<f64>,
    /// What the loud parts have: a tenth of the song is louder.
    pub loud: f64,
    first: f64,
    last: f64,
}

/// Quieter than this counts as silence, in LUFS.
const SILENT: f64 = -60.0;
/// Below this, in LUFS, a fading tail is too quiet to wait on in silence.
const NEAR_SILENCE: f64 = -50.0;
/// The longest near-silent tail trimmed before `last_sound`, in seconds. Longer quiet stretches are kept intact.
const MAX_QUIET_TAIL: f64 = 12.0;

impl Level {
    fn new(level: &[f64]) -> Option<Level> {
        let raw: Vec<f64> = level.iter().map(|l| if l.is_finite() { l.clamp(SILENT, 40.0) } else { SILENT }).collect();
        let first = raw.iter().position(|l| *l > SILENT)?;
        let last = raw.iter().rposition(|l| *l > SILENT)? + 1;
        let mut sorted: Vec<f64> = raw.chunks(10).map(mean).collect();
        sorted.sort_by(f64::total_cmp);
        let loud = sorted.get(sorted.len() * 9 / 10).copied()?;
        Some(Level { raw, loud, first: first as f64 * LEVEL_SECONDS, last: last as f64 * LEVEL_SECONDS })
    }

    fn piece(&self, from: f64, to: f64) -> &[f64] {
        let place = |t: f64| ((t / LEVEL_SECONDS).round().max(0.0) as usize).min(self.raw.len());
        self.raw.get(place(from)..place(to)).unwrap_or(&[])
    }

    pub fn mean(&self, from: f64, to: f64) -> Option<f64> {
        let piece = self.piece(from, to);
        (!piece.is_empty()).then(|| mean(piece))
    }

    /// It carries another song: never close to silence, and not on its way out.
    pub fn steady(&self, from: f64, to: f64) -> bool {
        let quietest = self.piece(from, to).chunks(10).map(mean).fold(f64::INFINITY, f64::min);
        let edge = 2.0f64.min((to - from) / 2.0);
        let falls = self.mean(from, from + edge).zip(self.mean(to - edge, to)).is_none_or(|(a, b)| b < a - 4.0);
        quietest.is_finite() && quietest > self.loud - 12.0 && !falls
    }

    /// The end of the sound that is louder than near silence (`-50` LUFS, or 36 dB below `loud` for quieter songs).
    /// Returns `last` when the list does not reach `last` or the quiet stretch is longer than [`MAX_QUIET_TAIL`].
    pub fn audible_last(&self, last: f64) -> f64 {
        let quiet = (self.loud - 36.0).clamp(SILENT, NEAR_SILENCE);
        let end = (last / LEVEL_SECONDS).round().max(0.0) as usize;
        if self.raw.len() < end { return last; }
        let Some(pos) = self.raw.get(..end).and_then(|s| s.iter().rposition(|&l| l >= quiet)) else { return last };
        let audible = ((pos + 1) as f64 * LEVEL_SECONDS).min(last);
        if last - audible > MAX_QUIET_TAIL { last } else { audible }
    }

    /// From where on the song stays more than 6 dB below its loud parts, looked for in its last 20 s.
    pub fn fades_from(&self, last: f64) -> f64 {
        let from = (last - 20.0).max(0.0);
        let piece = self.piece(from, last);
        let quiet = piece.chunks(5).rev().take_while(|c| mean(c) < self.loud - 6.0).count();
        last - (quiet as f64 * 5.0 * LEVEL_SECONDS).min(last - from)
    }

    /// The last stroke of an ending: the last clear rise that comes near the loudest of its last `seconds`.
    pub fn last_stroke(&self, last: f64, seconds: f64) -> Option<f64> {
        let from = ((last - seconds).max(0.0) / LEVEL_SECONDS).round() as usize;
        let piece = self.raw.get(from..((last / LEVEL_SECONDS).round() as usize).min(self.raw.len()))?;
        let most = piece.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let rises = |n: usize| {
            let (now, before) = (piece.get(n).copied(), n.checked_sub(1).and_then(|b| piece.get(b)).copied());
            now.zip(before).is_some_and(|(now, before)| now > most - 6.0 && now > before + 3.0)
        };
        let at = (0..piece.len()).rev().find(|n| rises(*n)).or_else(|| piece.iter().rposition(|l| *l > most - 1.0))?;
        Some((from + at) as f64 * LEVEL_SECONDS)
    }
}

fn mean(piece: &[f64]) -> f64 { piece.iter().sum::<f64>() / piece.len().max(1) as f64 }
