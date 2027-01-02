//! Made-up songs with all their notes, and a check of a change that shares no code with the planner.
#![allow(dead_code)]
use chilpa_chiltuipa_dj_plan::*;

/// What a song is like. [`Made::song`] writes its notes.
#[derive(Debug, Clone, Copy)]
pub struct Made {
    pub id: u64,
    pub bpm: f64,
    pub seconds: f64,
    /// 0 is C major, 7 is G major.
    pub key: usize,
    pub ending: EndingKind,
    /// Bars before the drums, 8 dB quieter than the rest.
    pub bare_bars: usize,
    /// Bars with drums and no voice before the first line, and after the last one.
    pub before_voice: usize,
    pub after_voice: usize,
    pub sung: bool,
    pub loudness: f64,
}

pub const FIRST: f64 = 0.2;

impl Default for Made {
    fn default() -> Made {
        Made {
            id: 1,
            bpm: 120.0,
            seconds: 220.0,
            key: 0,
            ending: EndingKind::Cut,
            bare_bars: 0,
            before_voice: 8,
            after_voice: 12,
            sung: true,
            loudness: -9.0,
        }
    }
}

impl Made {
    pub fn beat(&self) -> f64 { 60.0 / self.bpm }
    pub fn bar(&self) -> f64 { self.beat() * 4.0 }
    pub fn last(&self) -> f64 { self.seconds - 0.5 }
    /// Where the drums stop: before a long chord, or at the end.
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
        let beats = (0..).map(|n| (n, first + f64::from(n) * self.beat())).take_while(|b| b.1 <= end);
        let beats: Vec<Beat> = beats.filter(|b| b.1 >= drums - 1e-9).map(|(n, time)| Beat { time, place: (n % 4) as u8 + 1, certainty: 0.9 }).collect();
        let stretches = beats.windows(16).map(|s| Stretch { from: s[0].time, to: s[15].time, certainty: 0.95 }).collect();
        let phrases = (0..).map(|n| first + f64::from(n) * bar * 4.0).take_while(|t| *t < end).map(|time| Mark { time, certainty: 0.8 });
        let sung = (drums + self.before_voice as f64 * bar, end - self.after_voice as f64 * bar);
        // Lines of nearly two bars.
        let lines = (0..).map(|n| sung.0 + f64::from(n) * bar * 2.0).take_while(|from| from + bar * 2.0 <= sung.1);
        let lines = lines.map(|from| Voice { from: from + 0.15, to: from + bar * 2.0 - 0.2, certainty: 0.9 });
        let level = (0..(self.seconds / LEVEL_SECONDS) as usize).map(|n| {
            let at = n as f64 * LEVEL_SECONDS + 1e-6;
            if at < first - LEVEL_SECONDS || at > last { return -120.0; }
            if at < drums - 0.05 { return self.loudness - 8.0; }
            if self.ending == EndingKind::Fade && at > last - 12.0 { return self.loudness - (at - last + 12.0) * 3.0; }
            // The last hit or chord is as loud as the drums, after a short stop, and then rings.
            if rings && at > end - 0.35 && at < end - 0.05 { return self.loudness - 15.0; }
            if rings && at > end { return self.loudness - (at - end) * 4.0; }
            self.loudness
        });
        // The triad, and the rest of the scale more softly.
        let mut strength = [0.0; 12];
        for (note, how) in [(0, 1.0), (2, 0.3), (4, 0.8), (5, 0.3), (7, 0.9), (9, 0.4), (11, 0.2)] { strength[(note + self.key) % 12] = how; }
        let pieces = (0..(last / 2.0) as usize).map(|n| Chroma { from: n as f64 * 2.0, to: n as f64 * 2.0 + 2.0, strength, certainty: 0.8 });
        let mark = |time| Some(Mark { time, certainty: 0.9 });
        Song {
            id: self.id,
            file: format!("{}.flac", self.id),
            length: self.seconds,
            album: None,
            as_is: false,
            notes: SongNotes {
                loudness: Some(self.loudness),
                level: Some(level.collect()),
                marks: Marks { first_sound: mark(first), intro_end: None, outro_start: None, last_sound: mark(last) },
                ending: Some(Ending { kind: self.ending, certainty: 0.9 }),
                beats: Some(beats),
                stretches: Some(stretches),
                phrases: Some(phrases.collect()),
                voices: Some(if self.sung { lines.collect() } else { Vec::new() }),
                notes: Some(pieces.collect()),
            },
        }
    }
}

/// Numbers that look random and are the same every time.
pub struct Chance(pub u64);

impl Chance {
    pub fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }
    pub fn one_of<T: Copy>(&mut self, things: &[T]) -> T { things[self.roll(things.len())] }
}

/// Thirty songs: of all sorts, and for every second seed songs that have more in common.
pub fn thirty(seed: u64) -> Vec<Song> {
    use EndingKind::*;
    let mut chance = Chance(seed);
    let (tempos, keys): (&[f64], &[usize]) = if seed.is_multiple_of(2) {
        (&[62.0, 80.0, 96.0, 98.0, 100.0, 102.0, 120.0, 122.0, 124.0, 125.0, 160.0, 174.0], &[0, 0, 0, 7, 5, 2, 6])
    } else {
        (&[80.0, 82.0, 160.0, 164.0, 120.0, 124.0], &[0, 7])
    };
    (0..30)
        .map(|id| {
            let made = Made {
                id,
                bpm: chance.one_of(tempos),
                seconds: 40.0 + chance.roll(300) as f64,
                key: chance.one_of(keys),
                ending: chance.one_of(&[Hit, LongChord, Fade, Cut, Cut, Cut, Unknown]),
                bare_bars: chance.one_of(&[0, 0, 0, 4, 8]),
                before_voice: chance.one_of(&[0, 4, 8, 16]),
                after_voice: chance.one_of(&[0, 2, 8, 12, 20]),
                sung: chance.roll(6) > 0,
                loudness: -7.0 - chance.roll(12) as f64,
            };
            let mut song = made.song();
            // Some are not looked at, and some only halfway.
            match chance.roll(12) {
                0 => song.notes = SongNotes::default(),
                1 => song.notes.voices = None,
                2 => (song.notes.beats, song.notes.phrases) = (None, None),
                3 => song.as_is = true,
                _ => {}
            }
            song
        })
        .collect()
}

/// How much of the new song has gone by at `at` on the clock of the change, in steps of a millisecond.
pub fn passed(enter: &Enter, at: f64) -> f64 {
    let speed = |t: f64| {
        let points = &enter.speed;
        let Some(next) = points.iter().position(|p| p.at > t) else { return points.last().map_or(1.0, |p| p.value) };
        if next == 0 { return points[0].value; }
        let (a, b) = (points[next - 1], points[next]);
        a.value + (b.value - a.value) * (t - a.at) / (b.at - a.at)
    };
    let steps = ((at - enter.after) * 1000.0).max(0.0) as usize;
    (0..steps).map(|n| speed(enter.after + (n as f64 + 0.5) / 1000.0) / 1000.0).sum()
}

/// What has to be true for every change, looked at without the planner. `entered` and `free` are what the change before
/// left. Returns the first place where the next change may begin.
pub fn check(old: &Song, new: &Song, change: &Change, entered: f64, free: f64) -> f64 {
    let (leave, enter) = (&change.leave, &change.enter);
    let what = format!("{} to {}: {change:?}", old.id, new.id);
    let numbers = [leave.begin, leave.end, enter.after, enter.from, change.bass.unwrap_or(0.0)];
    assert!(numbers.iter().all(|n| n.is_finite() && *n >= 0.0), "{what}");
    assert!(leave.begin >= free - 1e-6 && leave.end >= leave.begin && leave.end <= old.length, "{what}");
    // Something is heard until the new song is there.
    let gone = leave.end - leave.begin;
    let mut heard = gone;
    for repeat in &change.repeats {
        assert!(repeat.from >= 0.0 && repeat.to > repeat.from && repeat.to <= old.length, "{what}");
        assert!(repeat.at <= heard + 1e-6 && repeat.every - (repeat.to - repeat.from) < 0.1, "{what}");
        heard = heard.max(repeat.at + repeat.every * f64::from(repeat.times));
    }
    assert!(enter.after <= heard + 1e-6, "a gap: {what}");
    assert!(change.bass.is_none_or(|b| b >= enter.after - 1e-6 && b <= heard + 1e-6), "{what}");
    for points in [&leave.gain, &enter.gain, &enter.speed] {
        assert!(points.windows(2).all(|w| w[0].at < w[1].at) && points.iter().all(|p| p.at >= 0.0 && p.value.is_finite()), "{what}");
    }
    assert!(leave.gain.iter().all(|p| p.at <= gone + 1e-6 && p.value <= 1.0), "{what}");
    assert!(enter.speed.iter().all(|p| (p.value - 1.0).abs() <= STRETCH_MOST), "{what}");
    assert!(enter.speed.last().is_none_or(|p| p.value == 1.0) && enter.gain.last().is_none_or(|p| p.value == 1.0), "{what}");
    let over = [enter.gain.last(), enter.speed.last()].into_iter().flatten().fold(heard, |over, p| over.max(p.at));
    let next_free = enter.from + passed(enter, over);
    assert!(next_free <= new.length + 0.01, "{what}");

    let last = old.notes.marks.last_sound.map_or(old.length, |m| m.time);
    let in_time = leave.end >= entered + SHORTEST && leave.end >= last - LOST_MOST;
    assert!(in_time || leave.end >= last - 20.0, "too early: {what}");
    if let Some(lines) = &old.notes.voices {
        let cut_off = change.kind != Kind::Fade && leave.end < last - 0.01;
        assert!(!cut_off || lines.iter().all(|l| leave.end <= l.from || leave.end >= l.to), "a line is cut: {what}");
        for line in new.notes.voices.iter().flatten() {
            // Where the new line is sung, as places in the old song.
            let speed = enter.speed.first().map_or(1.0, |p| p.value);
            let begins = leave.begin + enter.after + (line.from - enter.from) / speed;
            let meets = lines.iter().any(|l| l.to.min(leave.end) > begins + 0.01);
            assert!(!meets || begins >= leave.end, "two voices: {what}");
        }
    }
    next_free
}

/// The distances between the beats of both songs while both play at their beats, in seconds.
pub fn beats_apart(old: &Song, new: &Song, change: &Change) -> Vec<f64> {
    let heard: Vec<f64> = new.notes.beats.iter().flatten().map(|b| b.time - change.enter.from).collect();
    let gone = change.leave.end - change.leave.begin;
    let beats = old.notes.beats.iter().flatten().map(|b| b.time - change.leave.begin).filter(|t| *t >= 0.0 && *t <= gone);
    beats.map(|t| passed(&change.enter, t)).map(|t| heard.iter().map(|h| (h - t).abs()).fold(f64::INFINITY, f64::min)).collect()
}
