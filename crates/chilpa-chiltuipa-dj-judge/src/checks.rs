//! What a listener would mind, one figure for each.
use crate::heard::Heard;
use crate::share::{self, Shares};
use crate::take::{decibels, Take, BLOCK};
use crate::{drums, notes, Case, Line};

/// The things that are checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Check {
    /// Silence that is not on the records.
    Hole,
    /// A moment in which the level falls and comes back, and does not on the records.
    Drop,
    /// The loudness jumps, and does not on the records.
    Loudness,
    /// Samples cut flat at full scale that are not on the records.
    Clipping,
    /// A step between two samples that the sound around it does not explain.
    Click,
    /// The distance between the hits of the drums of both songs.
    Drums,
    /// Two voices that speak at once.
    Voices,
    /// A song that is cut off, or cut in, inside a word.
    Word,
    /// Two basses at once.
    Bass,
    /// Notes of one song a half tone beside those of the other.
    Notes,
    /// The record of the old song gets quiet by itself before the new song carries the sound.
    Fading,
    /// A song that is played faster or slower than the plan allows.
    Speed,
    /// The speed of a song changes at once while its voice is heard.
    SpeedUnderVoice,
    /// A voice over the other song that a speech recogniser no longer understands. It is checked only when there is
    /// a recogniser, so it is not in [`Check::ALL`].
    Understood,
    /// A sentence of which only a part is heard, as the song comes or goes within it. Also only with a recogniser.
    Sentence,
}

impl Check {
    /// What is checked each time.
    pub const ALL: [Check; 13] = [
        Check::Hole, Check::Drop, Check::Loudness, Check::Clipping, Check::Click, Check::Drums, Check::Voices, Check::Word,
        Check::Bass, Check::Notes, Check::Fading, Check::Speed, Check::SpeedUnderVoice,
    ];

    pub fn name(self) -> &'static str { self.words().0 }
    pub fn unit(self) -> &'static str { self.words().1 }
    /// In plain words what the figure is.
    pub fn about(self) -> &'static str { self.words().2 }

    fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Check::Hole => ("hole", "s", "longest silence that is not on the records"),
            Check::Drop => ("drop", "dB", "deepest moment in which the level falls and comes back"),
            Check::Loudness => ("loudness", "dB", "largest jump in loudness"),
            Check::Clipping => ("clipping", "places", "samples cut flat at full scale"),
            Check::Click => ("click", "times", "largest step between samples, against the steps around it"),
            Check::Drums => ("drums", "ms", "distance between the hits of both songs, in the worst 6 s"),
            Check::Voices => ("voices", "s", "two speaking voices at once"),
            Check::Word => ("word", "ms", "how deep inside a word a song is cut"),
            Check::Bass => ("bass", "s", "the bass of both songs at once"),
            Check::Notes => ("notes", "of 1", "notes a half tone beside those of the other song, in the worst 2 s"),
            Check::Fading => ("fading", "dB", "how far the old record is down by itself while it carries the sound"),
            Check::Speed => ("speed", "%", "how far a song is from its own speed; 10 with only drums counts as 5"),
            Check::SpeedUnderVoice => ("speed under voice", "%", "change of speed within about a second while the voice is heard"),
            Check::Understood => ("understood", "of 1", "words lost under the other song, of six one after the other"),
            Check::Sentence => ("sentence", "words", "words that are missing of a sentence that is heard in part"),
        }
    }

    /// A figure above this fails.
    pub fn limit(self) -> f64 {
        match self {
            // Shorter than the pause between two short notes.
            Check::Hole => 0.1,
            Check::Drop => 6.0,
            Check::Loudness => 4.0,
            Check::Clipping => 0.0,
            Check::Click => 4.0,
            Check::Drums => 40.0,
            Check::Voices => 0.3,
            // The edge of a voice is known to about 50 ms.
            Check::Word => 80.0,
            // A handover in a tenth of a second is measured as about half a second.
            Check::Bass => 1.0,
            // Between related chords (0.11) and chords a half tone apart (0.33). To be set from judged examples.
            Check::Notes => 0.2,
            Check::Fading => 6.0,
            // 5 %, and what the measurement itself is off.
            Check::Speed => 5.3,
            Check::SpeedUnderVoice => 2.0,
            // A first guess: a recogniser misses a word now and then by itself. To be set from judged examples.
            Check::Understood => 0.5,
            // A borrowed line is a whole sentence, with every word in it.
            Check::Sentence => 0.0,
        }
    }

    /// What a good change reaches, where that is known.
    pub fn aim(self) -> Option<f64> { (self == Check::Drums).then_some(15.0) }
}

/// A figure and the second where it is worst.
type Found = Option<(f64, Option<f64>)>;

pub fn all(case: &Case) -> Vec<Line> {
    let line = |check: Check| {
        let found = match check {
            Check::Hole => hole(case),
            Check::Drop => drop(case),
            Check::Loudness => loudness(case),
            Check::Clipping => clipping(case),
            Check::Click => click(case),
            Check::Drums => drums(case),
            Check::Voices => voices(case),
            Check::Word => word(case),
            Check::Bass => bass(case),
            Check::Notes => notes::rub(&case.songs, &case.shares).map(|(rub, at)| (rub, Some(at))),
            Check::Fading => fading(case),
            Check::Speed => speed(case),
            Check::SpeedUnderVoice => speed_under_voice(case),
            // Asked for apart, as it needs a recogniser.
            Check::Understood | Check::Sentence => None,
        };
        Line { check, figure: found.map(|f| f.0), at: found.and_then(|f| f.1) }
    };
    Check::ALL.into_iter().map(line).collect()
}

impl Case<'_> {
    fn shares(&self, time: f64) -> Shares {
        let i = ((time / share::STEP).max(0.0) as usize).min(self.shares.len().saturating_sub(1));
        self.shares.get(i).copied().unwrap_or_default()
    }

    /// Whether a song is heard at some moment between two times.
    fn heard_between(&self, song: usize, from: f64, to: f64) -> bool {
        let at = |t: f64| ((t / share::STEP).round().max(0.0) as usize).min(self.shares.len());
        self.shares[at(from)..at(to).max(at(from))].iter().any(|s| s.heard(song))
    }

    /// Whether a song is heard before and after a moment. Only then its record can excuse what happens there: where
    /// one song goes and the other comes, the change itself is asked.
    fn through(&self, song: usize, time: f64, reach: f64) -> bool {
        self.heard_between(song, time - reach, time - reach / 4.0) && self.heard_between(song, time + reach / 4.0, time + reach)
    }

    /// The times of the change in steps.
    fn times(&self, step: f64) -> impl Iterator<Item = f64> {
        (0..(self.heard.seconds / step) as usize).map(move |i| i as f64 * step)
    }
}

fn worst(found: impl Iterator<Item = (f64, f64)>) -> Found {
    found.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(figure, at)| (figure, Some(at)))
}

/// Below this a sound is silent: 45 dB under its loud moments.
fn silence(levels: &[f64]) -> f64 {
    let mut sorted = levels.to_vec();
    sorted.sort_by(f64::total_cmp);
    (sorted.get(sorted.len() * 9 / 10).copied().unwrap_or(-120.0) - 45.0).max(-80.0)
}

fn hole(case: &Case) -> Found {
    let quiet = silence(&case.heard.levels);
    let records = [0, 1].map(|s| silence(&case.songs[s].heard.levels));
    let on_a_record = |time: f64| (0..2).any(|s| {
        let song = &case.songs[s];
        let level = song.heard.levels.get((song.track.at(time) / BLOCK).max(0.0) as usize);
        level.is_some_and(|l| *l < records[s]) && case.through(s, time, 1.5)
    });
    let (mut longest, mut run) = ((0.0, None), 0usize);
    for (i, level) in case.heard.levels.iter().enumerate() {
        let time = i as f64 * BLOCK;
        run = if *level < quiet && !on_a_record(time) { run + 1 } else { 0 };
        let seconds = run as f64 * BLOCK;
        if seconds > longest.0 { longest = (seconds, Some(time - seconds + BLOCK)); }
    }
    Some(longest)
}

/// How far the level falls for 0.3 s below what is before and after it.
fn dip(heard: &Heard, time: f64) -> Option<f64> {
    if time < 1.0 || time > heard.seconds - 1.0 { return None; }
    let before = heard.level(time - 2.0, time - 0.2)?;
    let after = heard.level(time + 0.2, time + 2.0)?;
    Some((before.min(after) - heard.level(time - 0.15, time + 0.15)?).clamp(0.0, 60.0))
}

fn drop(case: &Case) -> Found {
    worst(case.times(0.05).filter_map(|time| {
        let here = dip(&case.heard, time)?;
        Some((here - excuse(case, time, |song, at| dip(song, at).unwrap_or(0.0)), time))
    }).map(|(d, t)| (d.max(0.0), t)))
}

/// What the records do by themselves at this moment, within a tenth of a second.
fn excuse(case: &Case, time: f64, figure: impl Fn(&Heard, f64) -> f64) -> f64 {
    (0..2).filter(|s| case.through(*s, time, 1.0)).map(|s| {
        let song = &case.songs[s];
        let at = song.track.at(time);
        [-0.1, 0.0, 0.1].into_iter().map(|off| figure(&song.heard, at + off)).fold(0.0, f64::max)
    }).fold(0.0, f64::max)
}

/// How much louder the 2 s after a moment are than the 2 s before it.
fn jump(heard: &Heard, time: f64) -> Option<f64> {
    Some(heard.loudness(time, time + 2.0)?.max(-70.0) - heard.loudness(time - 2.0, time)?.max(-70.0))
}

fn loudness(case: &Case) -> Found {
    worst(case.times(0.1).filter_map(|time| {
        let here = jump(&case.heard, time)?;
        let same = excuse(case, time, |song, at| (jump(song, at).unwrap_or(0.0) * here.signum()).max(0.0));
        Some(((here.abs() - same).max(0.0), time))
    }))
}

/// The seconds at which three samples or more in a row are at full scale, or one is above it.
fn flat(take: &Take) -> Vec<f64> {
    const FULL: f32 = 0.999;
    let channels = take.channels();
    let mut places: Vec<f64> = Vec::new();
    for channel in 0..channels {
        let mut run = 0i32;
        for (i, s) in take.samples().iter().skip(channel).step_by(channels).enumerate() {
            run = if s.abs() < FULL { 0 } else if run != 0 && (run > 0) == (*s > 0.0) { run + run.signum() } else if *s > 0.0 { 1 } else { -1 };
            if run.abs() == 3 || s.abs() > 1.0001 { places.push(i as f64 / f64::from(take.rate())); }
        }
    }
    places.sort_by(f64::total_cmp);
    // One clipped wave is one place, however many of its samples are flat.
    places.dedup_by(|a, b| *a - *b < 0.002);
    places
}

fn clipping(case: &Case) -> Found {
    let there = flat(case.change);
    if there.is_empty() { return Some((0.0, None)); }
    let records = [0, 1].map(|s| flat(&case.records[s]));
    let new: Vec<f64> = there.into_iter().filter(|time| !(0..2).any(|s| {
        let at = case.songs[s].track.at(*time);
        case.heard_between(s, time - 0.1, time + 0.1) && records[s].iter().any(|r| (r - at).abs() < 0.06)
    })).collect();
    Some((new.len() as f64, new.first().copied()))
}

/// Steps between neighbouring samples, against the largest step in the 13 ms on either side: the second and the figure.
/// A deep voice is a row of small steps that far apart.
fn steps(take: &Take) -> Vec<(f64, f64)> {
    /// A smaller step is not heard.
    const STEP_LEAST: f32 = 0.01;
    let (channels, rate) = (take.channels(), take.rate() as usize);
    let reach = rate * 13 / 1000;
    let mut found = Vec::new();
    for channel in 0..channels {
        let samples: Vec<f32> = take.samples().iter().skip(channel).step_by(channels).copied().collect();
        let steps: Vec<f32> = samples.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let largest = |from: usize, to: usize| steps[from.min(steps.len())..to.min(steps.len())].iter().copied().fold(0.0f32, f32::max);
        for (i, s) in steps.iter().enumerate() {
            // Most steps are nothing beside their nearest neighbours; only the rest is worth a longer look.
            if *s < STEP_LEAST || *s < 2.0 * largest((i + 3).min(steps.len()), i + 9) || *s < 2.0 * largest(i.saturating_sub(8), i.saturating_sub(2)) { continue; }
            let around = largest(i.saturating_sub(reach), i.saturating_sub(2)).max(largest(i + 3, i + reach)).max(STEP_LEAST / 4.0);
            found.push((i as f64 / rate as f64, f64::from(s / around)));
        }
    }
    found
}

fn click(case: &Case) -> Found {
    let records = [0, 1].map(|s| steps(&case.records[s]));
    let found = steps(case.change).into_iter().filter(|(time, figure)| !(0..2).any(|s| {
        let at = case.songs[s].track.at(*time);
        case.heard_between(s, time - 0.1, time + 0.1) && records[s].iter().any(|r| (r.0 - at).abs() < 0.02 && r.1 > 0.6 * figure)
    }));
    worst(found.map(|(time, figure)| (figure, time))).or(Some((0.0, None)))
}

/// The longest stretch in which both songs are heard; short breaks belong to it.
fn both(case: &Case) -> Option<(f64, f64)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, _) in case.shares.iter().enumerate().filter(|(_, s)| s.heard(0) && s.heard(1)) {
        match runs.last_mut() {
            Some(run) if i - run.1 <= 5 => run.1 = i + 1,
            _ => runs.push((i, i + 1)),
        }
    }
    let longest = runs.into_iter().max_by_key(|r| r.1 - r.0)?;
    Some((longest.0 as f64 * share::STEP, longest.1 as f64 * share::STEP))
}

fn drums(case: &Case) -> Found {
    let together = both(case)?;
    // The hits of the records, at the seconds of the change at which they are heard.
    let heard = [0, 1].map(|s| {
        let song = &case.songs[s];
        let hits = drums::hits(&song.heard);
        let mut placed = Vec::new();
        for time in case.times(0.05) {
            let (from, to) = (song.track.at(time), song.track.at(time + 0.05));
            placed.extend(hits.iter().filter(|h| (from..to).contains(h)).map(|h| time + 0.05 * (h - from) / (to - from)));
        }
        placed
    });
    drums::apart(&heard[0], &heard[1], together).map(|(ms, at)| (ms, Some(at)))
}

fn voices(case: &Case) -> Found {
    let speaks = |s: usize, time: f64| {
        let line = case.voices[s].line(case.songs[s].track.at(time));
        line.is_some_and(|l| l.spoken) && case.shares(time).middle(s).gain > 0.1
    };
    let mut at = None;
    let mut seconds = 0.0;
    for time in case.times(0.02).filter(|t| speaks(0, *t) && speaks(1, *t)) {
        at = at.or(Some(time));
        seconds += 0.02;
    }
    Some((seconds, at))
}

/// Where a song is cut off or cut in: from when to when its gain has changed.
fn cuts(case: &Case, song: usize) -> Vec<f64> {
    const REACH: usize = 3;
    // The mean of three, so that one stretch that was misjudged is no cut.
    let gain = |k: usize| case.shares[k - 1..k + 2].iter().map(|s| s.middle(song).gain).sum::<f64>() / 3.0;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for k in REACH + 1..case.shares.len().saturating_sub(REACH + 1) {
        let (low, high) = (gain(k - REACH).min(gain(k + REACH)), gain(k - REACH).max(gain(k + REACH)));
        if high < 0.4 || low > 0.2 * high { continue; }
        match runs.last_mut() {
            Some(run) if k - run.1 <= 1 => run.1 = k,
            _ => runs.push((k, k)),
        }
    }
    runs.into_iter().map(|(from, to)| exact_cut(case, from.saturating_sub(REACH), to + REACH)).collect()
}

/// The 10 ms at which the shares before and the shares after explain the change best.
fn exact_cut(case: &Case, before: usize, after: usize) -> f64 {
    const BINS: core::ops::Range<usize> = 26..128;
    let step = case.heard.fine.step();
    let (from, to) = (before as f64 * share::STEP, (after + 1) as f64 * share::STEP);
    let gains = [before, after.min(case.shares.len() - 1)].map(|k| [0, 1].map(|s| case.shares[k].middle(s).gain.powi(2) as f32));
    let first = (from / step).round() as usize;
    let frames: Vec<[f64; 2]> = (first..(to / step) as usize).filter_map(|i| {
        let (there, old, new) = (case.heard.fine.row(i)?, case.laid.fine(0, i)?, case.laid.fine(1, i)?);
        Some(gains.map(|g| BINS.map(|k| f64::from((there[k].sqrt() - (g[0] * old[k] + g[1] * new[k]).sqrt()).powi(2))).sum()))
    }).collect();
    let off = |cut: usize| frames[..cut].iter().map(|f| f[0]).sum::<f64>() + frames[cut..].iter().map(|f| f[1]).sum::<f64>();
    let best = (0..=frames.len()).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(0);
    (first + best) as f64 * step - step / 2.0
}

fn word(case: &Case) -> Found {
    let mut deepest: (f64, Option<f64>) = (0.0, None);
    for song in 0..2 {
        for time in cuts(case, song) {
            let at = case.songs[song].track.at(time);
            for word in &case.voices[song].words {
                let depth = (at - word.from).min(word.to - at) * 1000.0;
                if depth > deepest.0 { deepest = (depth, Some(time)); }
            }
        }
    }
    Some(deepest)
}

fn bass(case: &Case) -> Found {
    let mut usual: Vec<f64> = case.shares.iter().map(|s| s.bass[0].power + s.bass[1].power).collect();
    usual.sort_by(f64::total_cmp);
    let usual = usual.get(usual.len() * 3 / 4).copied().unwrap_or(0.0);
    let two = |s: &Shares| s.bass[0].power + s.bass[1].power > 0.05 * usual && s.of_bass(0).min(s.of_bass(1)) > 0.1;
    let at = case.shares.iter().position(two).map(|k| k as f64 * share::STEP);
    Some((case.shares.iter().filter(|s| two(s)).count() as f64 * share::STEP, at))
}

fn fading(case: &Case) -> Found {
    let (from, to) = both(case)?;
    // A short overlap is not carried by anybody: a last chord may ring out under the next song.
    if to - from < 2.0 { return None; }
    let old = &case.songs[0];
    let begin = old.track.at(from);
    let level = |at: f64| old.heard.loudness(at - 0.75, at + 0.75);
    let mut before: Vec<f64> = (0..20).filter_map(|i| level(begin - f64::from(i) * 0.5)).collect();
    before.sort_by(f64::total_cmp);
    let usual = *before.get(before.len() / 2)?;
    let carried = case.times(0.1).filter(|t| (from..to).contains(t)).take_while(|t| {
        case.songs[1].heard.loudness(case.songs[1].track.at(*t) - 0.75, case.songs[1].track.at(*t) + 0.75).is_none_or(|new| {
            // From here on the new song is nearly as loud as the old one was: it carries.
            new + decibels(case.shares(*t).middle(1).gain.powi(2)) < usual - 6.0
        })
    });
    worst(carried.map(|t| ((usual - level(old.track.at(t)).unwrap_or(-70.0)).max(0.0), t))).or(Some((0.0, None)))
}

/// The times at which a song is heard and its speed is known.
fn measured<'a>(case: &'a Case, song: usize, reach: f64) -> impl Iterator<Item = (f64, f64)> + 'a {
    case.times(0.25).filter_map(move |t| {
        // Near the ends less is compared, and the place is not known well enough for a speed.
        let inside = t > reach + 0.5 && t < case.heard.seconds - reach - 0.5;
        let heard = inside && case.through(song, t, reach) && case.shares(t).heard(song);
        if heard { Some((t, case.songs[song].track.speed(t - reach, t + reach)?)) } else { None }
    })
}

fn speed(case: &Case) -> Found {
    worst((0..2).flat_map(|s| measured(case, s, 1.0).map(move |(time, speed)| {
        let off = (speed - 1.0).abs() * 100.0;
        let at = case.songs[s].track.at(time);
        // Drums alone may be bent twice as far. The plan allows it for a voice alone too, but over a loud voice the
        // chords are not told apart well enough, so a voice always gets the full figure.
        let drums_alone = !case.voices[s].near(at, 0.5) && !notes::held(&case.songs[s].heard, at - 1.0, at + 1.0);
        (if off > 5.0 && drums_alone { off / 2.0 } else { off }, time)
    })))
}

fn speed_under_voice(case: &Case) -> Found {
    let found = (0..2).flat_map(|s| case.times(0.25).filter_map(move |time| {
        let track = &case.songs[s].track;
        if !case.voices[s].near(track.at(time), 0.5) || !case.through(s, time, 1.5) { return None; }
        let (before, after) = (track.speed(time - 1.5, time - 0.25)?, track.speed(time + 0.25, time + 1.5)?);
        Some(((after - before).abs() * 100.0, time))
    }));
    worst(found).or(Some((0.0, None)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_clipped_wave_is_one_place_and_a_step_is_seen_in_its_channel() {
        let wave = |gain: f64| (0..4_800).flat_map(move |i| {
            let s = (gain * (f64::from(i) * 0.01).sin()).clamp(-1.0, 1.0) as f32;
            [s * 0.5, s]
        }).collect::<Vec<f32>>();
        assert!(flat(&Take::new(48_000, 2, wave(0.99)).unwrap()).is_empty());
        // 48 radians are 7 waves and a little more than half of the next: 8 tops and 8 bottoms.
        assert_eq!(flat(&Take::new(48_000, 2, wave(1.5)).unwrap()).len(), 16);
        let mut cut = wave(0.5);
        for s in cut.iter_mut().skip(2 * 2_400).step_by(2) { *s += 0.1; }
        let found = steps(&Take::new(48_000, 2, cut).unwrap());
        assert_eq!(found.len(), 1);
        assert!((found[0].0 - 0.05).abs() < 1e-3 && found[0].1 > 30.0, "{found:?}");
    }
}
