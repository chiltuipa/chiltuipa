//! Made-up songs of several kinds for testing translation, comparing planners, and timing order.rs.
#![allow(dead_code)]
use chilpa_chiltuipa_dj_plan::{
    Beat, Change, Chroma, Ending, EndingKind, Kind, Mark, Marks, Place, Song, SongNotes, Voice,
    LEVEL_SECONDS, LOST_MOST, STRETCH_MOST,
};
use chilpa_chiltuipa_mixless::{to_analysis, AnalysisOptions, TrackAnalysis};

pub const FIRST: f64 = 0.2;

#[derive(Debug, Clone, Copy)]
pub struct Made {
    pub id: u64,
    pub bpm: f64,
    pub seconds: f64,
    /// Pitch class of tonic: 0 = C major, 7 = G major, 6 = F# major.
    pub key: usize,
    pub ending: EndingKind,
    /// Bars before the drums begin (quieter intro).
    pub bare_bars: usize,
    /// How many dB quieter the bare intro is than the body.
    pub intro_drop_db: f64,
    /// Bars of drums with no voice before the first line / after the last line.
    pub before_voice: usize,
    pub after_voice: usize,
    pub sung: bool,
    pub loudness: f64,
    /// Per-beat timing jitter amplitude (alternating) in seconds; 0 = steady machine beat.
    pub jitter_sec: f64,
    /// If true, beats are left out (no sure beat).
    pub no_beat: bool,
    /// If true, voices run right up to `last_sound`.
    pub sing_to_end: bool,
    pub album: Option<Place>,
    pub as_is: bool,
}

impl Default for Made {
    fn default() -> Self {
        Self {
            id: 1,
            bpm: 120.0,
            seconds: 220.0,
            key: 0,
            ending: EndingKind::Cut,
            bare_bars: 0,
            intro_drop_db: 8.0,
            before_voice: 8,
            after_voice: 12,
            sung: true,
            loudness: -9.0,
            jitter_sec: 0.0,
            no_beat: false,
            sing_to_end: false,
            album: None,
            as_is: false,
        }
    }
}

impl Made {
    pub fn beat(&self) -> f64 { 60.0 / self.bpm }
    pub fn bar(&self) -> f64 { self.beat() * 4.0 }
    pub fn last(&self) -> f64 { self.seconds - 0.5 }
    pub fn stroke(&self) -> f64 {
        let ring = if self.ending == EndingKind::LongChord { 6.0 } else { 0.6 };
        let beats = ((self.last() - ring - FIRST) / self.bar()).floor() * 4.0;
        FIRST + beats * self.beat()
    }

    pub fn song(&self) -> Song {
        let (first, last, bar) = (FIRST, self.last(), self.bar());
        let rings = matches!(self.ending, EndingKind::Hit | EndingKind::LongChord);
        let end = if rings { self.stroke() } else { last };
        let drums = first + self.bare_bars as f64 * bar;

        let beats = if self.no_beat {
            None
        } else {
            let list: Vec<Beat> = (0..)
                .map(|n| {
                    let jitter = if self.jitter_sec > 0.0 && n % 3 == 0 {
                        self.jitter_sec
                    } else if self.jitter_sec > 0.0 && n % 3 == 1 {
                        -self.jitter_sec * 0.6
                    } else {
                        0.0
                    };
                    (n, (first + f64::from(n) * self.beat() + jitter).max(0.0))
                })
                .take_while(|b| b.1 <= end)
                .filter(|b| b.1 >= drums - 1e-9)
                .map(|(n, time)| Beat { time, place: (n % 4) as u8 + 1, certainty: 0.9 })
                .collect();
            Some(list)
        };

        let phrases = if self.no_beat {
            None
        } else {
            let list = (0..)
                .map(|n| first + f64::from(n) * bar * 4.0)
                .take_while(|t| *t < end)
                .map(|time| Mark { time, certainty: 0.8 })
                .collect();
            Some(list)
        };

        let sung_start = drums + self.before_voice as f64 * bar;
        let sung_end = if self.sing_to_end { last } else { (end - self.after_voice as f64 * bar).max(sung_start) };
        let voices = if !self.sung {
            Some(Vec::new())
        } else {
            let mut list: Vec<Voice> = (0..)
                .map(|n| sung_start + f64::from(n) * bar * 2.0)
                .take_while(|from| from + bar * 2.0 <= sung_end)
                .map(|from| Voice { from: from + 0.15, to: from + bar * 2.0 - 0.2, certainty: 0.9 })
                .collect();
            if self.sing_to_end {
                list.push(Voice { from: (last - bar).max(sung_start), to: last, certainty: 0.95 });
            }
            Some(list)
        };

        let level = (0..(self.seconds / LEVEL_SECONDS) as usize).map(|n| {
            let at = n as f64 * LEVEL_SECONDS + 1e-6;
            if at < first - LEVEL_SECONDS || at > last { return -120.0; }
            if at < drums - 0.05 { return self.loudness - self.intro_drop_db; }
            if self.ending == EndingKind::Fade && at > last - 12.0 { return self.loudness - (at - last + 12.0) * 3.0; }
            if rings && at > end - 0.35 && at < end - 0.05 { return self.loudness - 15.0; }
            if rings && at > end { return self.loudness - (at - end) * 4.0; }
            self.loudness
        });

        let mut strength = [0.0; 12];
        for (note, how) in [(0, 1.0), (2, 0.3), (4, 0.8), (5, 0.3), (7, 0.9), (9, 0.4), (11, 0.2)] {
            strength[(note + self.key) % 12] = how;
        }
        let pieces: Vec<Chroma> = (0..(last / 2.0) as usize)
            .map(|n| Chroma { from: n as f64 * 2.0, to: n as f64 * 2.0 + 2.0, strength, certainty: 0.8 })
            .collect();
        let mark = |time| Some(Mark { time, certainty: 0.9 });
        let intro_end = (self.bare_bars > 0).then_some(Mark { time: drums, certainty: 0.85 });
        let outro_start = Some(Mark { time: (last - 16.0).max(first), certainty: 0.8 });

        Song {
            id: self.id,
            file: format!("{}.flac", self.id),
            length: self.seconds,
            album: self.album,
            as_is: self.as_is,
            notes: SongNotes {
                loudness: Some(self.loudness),
                level: Some(level.collect()),
                marks: Marks { first_sound: mark(first), intro_end, outro_start, last_sound: mark(last) },
                ending: Some(Ending { kind: self.ending, certainty: 0.9 }),
                beats,
                phrases,
                voices,
                notes: Some(pieces),
            },
        }
    }

    /// Converts to `TrackAnalysis` and also fills the percussion/onset fields that `SongNotes` lacks,
    /// so tests can separate adapter gaps from mixless planner behaviour.
    pub fn enriched_analysis(&self) -> TrackAnalysis {
        let mut a = to_analysis(&self.song(), &AnalysisOptions::default()).unwrap().analysis;
        let live = self.jitter_sec > 0.0;
        for bar in &mut a.bars {
            bar.kick_salience = if self.no_beat { 0.0 } else { 0.85 };
            bar.hat_salience = if self.no_beat { 0.0 } else { 0.55 };
            bar.onset_density = if self.no_beat { 0.5 } else { 4.0 };
            bar.crest = 2.0;
            bar.acoustic_live = if live { 0.7 } else { 0.0 };
            bar.ambient_sustained = if self.no_beat { 0.7 } else { 0.0 };
        }
        a
    }
}

/// Checks objective #445 section 1 rules against a translated `Change`.
#[derive(Debug, Default)]
pub struct Violations(pub Vec<&'static str>);

pub fn check_rules(old: &Song, new: &Song, change: &Change, pitch_changed: bool) -> Violations {
    let mut v = Vec::new();
    let (leave, enter) = (&change.leave, &change.enter);
    let last = old.notes.marks.last_sound.map_or(old.length, |m| m.time);
    let gone = leave.end - leave.begin;
    let echo = change.repeats.iter().map(|r| r.at + r.every * f64::from(r.times)).fold(0.0, f64::max);
    let heard = gone.max(echo);

    if enter.after > heard + 1e-3 {
        v.push("gap");
    }
    if old.ending_is_ringing() && leave.end < last - 0.5 {
        v.push("stolen-ending");
    }
    if leave.end < last - LOST_MOST - 0.5 {
        v.push("cut-too-much");
    }
    if pitch_changed {
        v.push("pitch-changed");
    }
    if enter.speed.iter().any(|p| (p.value - 1.0).abs() > STRETCH_MOST + 1e-4) {
        v.push("tempo-over-5pct");
    }
    if let Some(lines) = &old.notes.voices {
        let cut_off = change.kind != Kind::Fade && leave.end < last - 0.05;
        if cut_off && lines.iter().any(|l| leave.end > l.from + 0.05 && leave.end < l.to - 0.05) {
            v.push("voice-cut");
        }
        for line in new.notes.voices.iter().flatten() {
            let speed = enter.speed.first().map_or(1.0, |p| p.value);
            let begins = leave.begin + enter.after + (line.from - enter.from) / speed;
            let meets = lines.iter().any(|l| l.to.min(leave.end) > begins + 0.05 && l.from < leave.end - 0.05);
            if meets && begins < leave.end - 0.05 {
                v.push("voices-overlap");
                break;
            }
        }
    }
    if (old.as_is || new.as_is) && change.kind != Kind::Joined {
        v.push("as-is-not-joined");
    }
    if matches!((old.album, new.album), (Some(a), Some(b)) if a.album == b.album && a.number + 1 == b.number)
        && change.kind != Kind::Joined
    {
        v.push("album-split");
    }
    Violations(v)
}

trait EndingExt {
    fn ending_is_ringing(&self) -> bool;
}

impl EndingExt for Song {
    fn ending_is_ringing(&self) -> bool {
        matches!(self.notes.ending.map(|e| e.kind), Some(EndingKind::Hit | EndingKind::LongChord))
    }
}
