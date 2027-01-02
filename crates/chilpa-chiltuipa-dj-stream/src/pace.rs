//! The speed of one song over its whole time in the stream: the `enter.speed` of the change that brings it in and the
//! `leave.speed` of the change it goes with.
//!
//! [`Pace`] sits between the decoded song and the buffer of its deck. Where the song has its own speed the samples go
//! through untouched; where it has another one they go through `chilpa-chiltuipa-tempo`. Everything behind it counts in
//! frames that are heard.
use crate::echo::PeakGuard;
use crate::error::{Error, Result};
use chilpa_chiltuipa_dj::{Change, MixSheet, Point};
use chilpa_chiltuipa_tempo::{Point as SpeedPoint, Speeds, Stretch};
use std::collections::VecDeque;

/// A speed this near to 1 is the song's own.
const OWN: f64 = 1e-6;
/// Frames taken from the stretch at a time. Once the song may go on without the stretch it is one at a time, so that it
/// is let go at the same frame whatever the size of the blocks that come in.
const BLOCK: usize = 1024;
/// What is kept of the song behind the place that is heard, in seconds. A crossing never leads further back.
const KEPT: f64 = 0.25;
/// A song that ends this little before the place where it should be left ends there, in seconds.
const ENDS_THERE: f64 = 0.05;
/// A piece that is repeated lies at least this far behind the last change of speed, in seconds: the song leaves the
/// stretch a few milliseconds after that.
const SETTLED: f64 = 0.1;

fn own(speed: f64) -> bool { (speed - 1.0).abs() <= OWN }

/// Whether the song is played at any other speed than its own.
fn moves(points: &[Point]) -> bool { points.iter().any(|p| !own(p.value)) }

/// The speed a song keeps once the change that brought it in is over.
fn kept(enter: &[Point]) -> f64 { enter.last().map_or(1.0, |p| p.value) }

/// Points in order; one at the time of the one before it, or earlier, takes its place. The times of a sheet may miss
/// each other by a microsecond.
fn line(points: impl IntoIterator<Item = SpeedPoint>) -> Result<Speeds> {
    let mut out: Vec<SpeedPoint> = Vec::new();
    for p in points {
        let p = SpeedPoint { at: p.at.max(0.0), value: p.value };
        while out.last().is_some_and(|last| last.at >= p.at) { out.pop(); }
        out.push(p);
    }
    Speeds::new(&out).map_err(|e| Error::BadSheet(e.to_string()))
}

/// Points on the clock of the change, moved by `by` seconds.
fn moved(points: &[Point], by: f64) -> impl Iterator<Item = SpeedPoint> + '_ {
    points.iter().map(move |p| SpeedPoint { at: p.at + by, value: p.value })
}

/// The speeds of the song that comes in, from its first sample on.
pub(crate) fn entering(change: &Change) -> Result<Speeds> { line(moved(&change.enter.speed, -change.enter.after)) }

/// The speeds of the song that leaves, from where the change begins.
fn leaving(held: f64, points: &[Point]) -> Result<Speeds> { line([SpeedPoint { at: 0.0, value: held }].into_iter().chain(moved(points, 0.0))) }

/// How long the old song is heard from `leave.begin` to `leave.end`, in seconds. `before` is the change that brought it in.
pub(crate) fn leave_seconds(before: Option<&Change>, change: &Change) -> Result<f64> {
    let (held, seconds) = (before.map_or(1.0, |c| kept(&c.enter.speed)), change.leave.end - change.leave.begin);
    if own(held) && !moves(&change.leave.speed) { return Ok(seconds); }
    Ok(leaving(held, &change.leave.speed)?.heard_at(seconds))
}

/// Refuses pieces that would be repeated from a song that is not at its own speed there: they are taken from what is
/// heard, and a piece at another speed is another piece.
pub(crate) fn check_repeats(sheet: &MixSheet) -> Result<()> {
    for (n, pair) in sheet.changes.windows(2).enumerate() {
        let [before, change] = pair else { continue };
        if change.repeats.is_empty() || !moves(&before.enter.speed) { continue; }
        let enter = &before.enter;
        let over = change_seconds(sheet.changes[..n].last(), before)?;
        let free = enter.from + entering(before)?.song_at(over - enter.after) + SETTLED;
        if !own(kept(&enter.speed)) || change.repeats.iter().any(|r| r.from < free) {
            return Err(Error::Unsupported {
                change: n + 1,
                field: "repeats",
                detail: "a piece can only be repeated from where the song has its own speed again".to_string(),
            });
        }
    }
    Ok(())
}

/// When a change is over on its own clock: the old song and the repeats are gone, and the new song has come to rest.
pub(crate) fn change_seconds(before: Option<&Change>, change: &Change) -> Result<f64> {
    let gone = leave_seconds(before, change)?;
    let echo = change.repeats.iter().map(|r| r.at + r.every * f64::from(r.times.saturating_sub(1)) + (r.to - r.from));
    let rest = [change.enter.gain.last(), change.enter.speed.last()].into_iter().flatten().map(|p| p.at);
    Ok(echo.chain(rest).fold(gone.max(change.enter.after), f64::max))
}

/// What a song does between the decoder and the buffer of its deck.
pub(crate) struct Pace {
    rate: f64,
    channels: usize,
    /// The next frame of the song that comes in, while it has its own speed.
    song: u64,
    /// Frames given out so far, and the number the first of them has.
    given: u64,
    /// The frame of the song where the next change begins, and the speeds from there on.
    leave: Option<(u64, Option<Speeds>)>,
    /// Which frame given out that is, as soon as it is known.
    leaves_at: Option<u64>,
    /// How far `given` is ahead of `song` where the song has its own speed; `None` until it has it.
    ahead: Option<i64>,
    stretched: Option<Stretched>,
}

struct Stretched {
    stretch: Stretch,
    /// The frame of the song the stretch began with.
    begin: u64,
    /// The samples as they came, for when the song leaves the stretch. The first is frame `first` of the stretch.
    came: VecDeque<f64>,
    first: usize,
    heard: u64,
    /// After so many heard frames the song goes on without the stretch; `None` when it never has its own speed again.
    rest: Option<u64>,
    /// A crossing of two places can be louder than each of them.
    guard: PeakGuard,
    small: Vec<f32>,
}

impl Pace {
    /// For song `n` of the sheet, whose first frame here is frame `from` of its file. `None`: it has its own speed all
    /// the time.
    pub fn of_song(sheet: &MixSheet, n: usize, from: u64, rate: u32, channels: usize) -> Result<Option<Pace>> {
        let before = n.checked_sub(1).and_then(|i| sheet.changes.get(i));
        let change = sheet.changes.get(n);
        let (enters, leaves) = (before.is_some_and(|c| moves(&c.enter.speed)), change.is_some_and(|c| moves(&c.leave.speed)));
        if !enters && !leaves { return Ok(None); }
        let hz = f64::from(rate);
        let begin = change.map(|c| (c.leave.begin * hz).round().max(0.0) as u64);
        let mut pace = Pace { rate: hz, channels, song: from, given: from, leave: None, leaves_at: None, ahead: (!enters).then_some(0), stretched: None };
        let held = before.map_or(1.0, |c| kept(&c.enter.speed));
        if let (true, Some(before)) = (enters, before) {
            let after = before.enter.after;
            let speeds = entering(before)?;
            if own(held) {
                // Not before the change is over: until then the beats are held together.
                let over = change_seconds(n.checked_sub(2).and_then(|i| sheet.changes.get(i)), before)? - after;
                pace.stretch(speeds, Some((over * hz).ceil().max(0.0) as u64), rate)?;
            } else if let (Some(change), Some(begin)) = (change, begin) {
                // It keeps another speed and leaves from there: one line from its first sample to its last.
                let leaves = speeds.heard_at(begin.saturating_sub(from) as f64 / hz);
                pace.leaves_at = Some(from + (leaves * hz).round().max(0.0) as u64);
                let mut points = speeds.points().to_vec();
                if !change.leave.speed.is_empty() {
                    points.push(SpeedPoint { at: leaves, value: held });
                    points.extend(moved(&change.leave.speed, leaves));
                }
                pace.stretch(line(points)?, None, rate)?;
                return Ok(Some(pace));
            } else {
                pace.stretch(speeds, None, rate)?;
            }
        }
        if let (Some(change), Some(begin)) = (change, begin) {
            let speeds = if leaves { Some(leaving(1.0, &change.leave.speed)?) } else { None };
            pace.leave = Some((begin, speeds));
            if pace.stretched.is_none() { pace.leaves_at = Some(begin.max(from)); }
        }
        Ok(Some(pace))
    }

    fn stretch(&mut self, speeds: Speeds, rest: Option<u64>, rate: u32) -> Result<()> {
        let stretch = Stretch::new(rate, self.channels, speeds).map_err(|e| Error::Format(e.to_string()))?;
        self.stretched = Some(Stretched { stretch, begin: self.song, came: VecDeque::new(), first: 0, heard: 0, rest, guard: PeakGuard::new(rate), small: Vec::new() });
        Ok(())
    }

    /// The heard frame with which the next change begins; `None` while it is not known, which it is before it is given
    /// out.
    pub fn leaves_at(&self) -> Option<u64> { self.leaves_at }

    /// The frame of the song that is heard at a frame between the last change of speed and the next one.
    pub fn song_frame(&self, heard: u64) -> Option<u64> { self.ahead.map(|ahead| heard.saturating_add_signed(-ahead)) }

    /// More of the song, as whole frames.
    pub fn push(&mut self, samples: &[f64], out: &mut VecDeque<f64>) -> Result<()> {
        let mut samples = samples;
        if self.stretched.is_none() {
            // Its own speed until the change begins, and from there on the speeds of the change.
            if let Some((begin, Some(_))) = &self.leave {
                let until = begin.saturating_sub(self.song).min((samples.len() / self.channels) as u64) as usize;
                let (before, behind) = samples.split_at(until * self.channels);
                self.pass(before, out);
                if behind.is_empty() { return Ok(()); }
                samples = behind;
                if let Some((_, Some(speeds))) = self.leave.take() { self.stretch(speeds, None, self.rate as u32)?; }
            }
        }
        let Some(s) = self.stretched.as_mut() else {
            self.pass(samples, out);
            return Ok(());
        };
        s.came.extend(samples.iter().copied());
        s.small.clear();
        s.small.extend(samples.iter().map(|x| *x as f32));
        s.stretch.push(&s.small);
        self.pull(out)
    }

    /// The song has no more samples.
    pub fn end(&mut self, out: &mut VecDeque<f64>) -> Result<()> {
        // Twice: the song may leave the stretch of the last change and begin that of the next one.
        for _ in 0..2 {
            if let Some(s) = self.stretched.as_mut() { s.stretch.end(); }
            self.pull(out)?;
        }
        // The stretch may be over a few milliseconds before the end it was asked for.
        let missing = self.leaves_at.map_or(0, |at| at.saturating_sub(self.given));
        if missing > 0 && missing as f64 <= ENDS_THERE * self.rate { self.leaves_at = Some(self.given); }
        Ok(())
    }

    fn pass(&mut self, samples: &[f64], out: &mut VecDeque<f64>) {
        out.extend(samples.iter().copied());
        let frames = (samples.len() / self.channels) as u64;
        self.song += frames;
        self.given += frames;
    }

    /// Takes all the stretch has, and leaves it when the song has its own speed again.
    fn pull(&mut self, out: &mut VecDeque<f64>) -> Result<()> {
        let (mut block, mut frame) = (vec![0.0f32; BLOCK * self.channels], vec![0.0f64; self.channels]);
        while let Some(s) = self.stretched.as_mut() {
            let left = s.rest.map(|rest| rest.saturating_sub(s.heard));
            // Not while the guard still holds the song down, or its level would jump. A file that is too loud by itself
            // keeps the guard busy; that one waits a second at the most.
            let held = s.guard.is_active() && s.rest.is_some_and(|rest| s.heard < rest + self.rate as u64);
            if left == Some(0) && !held && !s.stretch.is_crossing() { return self.let_go(out); }
            let frames = match left {
                None => BLOCK,
                Some(0) => 1,
                Some(left) => left.min(BLOCK as u64) as usize,
            };
            let got = s.stretch.pull(&mut block[..frames * self.channels]);
            if got == 0 { break; }
            for samples in block[..got].chunks_exact(self.channels) {
                for (to, x) in frame.iter_mut().zip(samples) { *to = f64::from(*x); }
                s.guard.apply(&mut frame);
                out.extend(frame.iter().copied());
            }
            let heard = (got / self.channels) as u64;
            s.heard += heard;
            self.given += heard;
            let gone = s.stretch.place().saturating_sub((KEPT * self.rate) as usize).saturating_sub(s.first);
            s.came.drain(..(gone * self.channels).min(s.came.len()));
            s.first += gone;
        }
        Ok(())
    }

    /// From here on the song goes through untouched.
    fn let_go(&mut self, out: &mut VecDeque<f64>) -> Result<()> {
        let Some(mut s) = self.stretched.take() else { return Ok(()) };
        let place = s.stretch.place();
        s.came.drain(..(place.saturating_sub(s.first) * self.channels).min(s.came.len()));
        self.song = s.begin + place as u64;
        self.ahead = Some(self.given as i64 - self.song as i64);
        if let Some((begin, _)) = &self.leave { self.leaves_at = Some(self.given + begin.saturating_sub(self.song)); }
        let rest: Vec<f64> = s.came.into();
        self.push(&rest, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chilpa_chiltuipa_dj::{Enter, Kind, Leave, Repeat, Song};

    const RATE: u32 = 8_000;

    fn p(at: f64, value: f64) -> Point { Point { at, value } }

    fn change(begin: f64, end: f64, leave: Vec<Point>, enter: Vec<Point>) -> Change {
        Change {
            kind: Kind::LongBlend,
            reason: String::new(),
            leave: Leave { begin, end, gain: vec![], music: vec![], speed: leave },
            enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: enter },
            bass: None,
            repeats: vec![],
        }
    }

    fn sheet(changes: Vec<Change>) -> MixSheet {
        let sheet = MixSheet::new((0..=changes.len()).map(|n| Song::new(format!("{n}"))).collect(), changes);
        sheet.check().unwrap();
        sheet
    }

    fn song(seconds: f64) -> Vec<f64> { (0..(seconds * f64::from(RATE)) as usize).map(|i| 0.4 * (i as f64 * 0.11).sin() + 1e-9 * i as f64).collect() }

    /// What is given out, in blocks of `size`.
    fn play(pace: &mut Pace, song: &[f64], size: usize) -> Vec<f64> {
        let mut out = VecDeque::new();
        for block in song.chunks(size) { pace.push(block, &mut out).unwrap(); }
        pace.end(&mut out).unwrap();
        out.into()
    }

    #[test]
    fn a_song_at_its_own_speed_has_no_pace() {
        let sheet = sheet(vec![change(5.0, 7.0, vec![p(1.0, 1.0)], vec![p(0.0, 1.0)]), change(5.0, 7.0, vec![], vec![])]);
        for n in 0..3 { assert!(Pace::of_song(&sheet, n, 0, RATE, 1).unwrap().is_none()); }
    }

    #[test]
    fn behind_the_change_come_the_samples_of_the_file() {
        // 4 % faster for 2 s, back within 2 s, and the next change at second 8 of the file.
        let sheet = sheet(vec![change(5.0, 7.0, vec![], vec![p(0.0, 1.04), p(2.0, 1.04), p(4.0, 1.0)]), change(8.0, 9.0, vec![], vec![])]);
        let song = song(12.0);
        for size in [1, 300, 96_000] {
            let mut pace = Pace::of_song(&sheet, 1, 0, RATE, 1).unwrap().unwrap();
            assert_eq!(pace.leaves_at(), None);
            let heard = play(&mut pace, &song, size);
            let leaves = pace.leaves_at().unwrap() as usize;
            // 4 s are heard while 4.12 s of the song go by.
            assert!((leaves as f64 / 8_000.0 - 7.88).abs() < 0.04, "{leaves}");
            assert_eq!(pace.song_frame(leaves as u64), Some(64_000));
            assert!(heard[leaves - 24_000..] == song[40_000..], "blocks of {size}");
        }
    }

    #[test]
    fn what_a_crossing_makes_louder_is_not_cut_flat() {
        let sheet = sheet(vec![change(5.0, 7.0, vec![], vec![p(0.0, 1.06), p(5.0, 1.06), p(6.0, 1.0)])]);
        // Two channels at full scale that have little in common from one moment to the next.
        let song: Vec<f64> = (0..160_000u64).map(|i| f64::from((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as u32) / f64::from(1u32 << 23) - 1.0).collect();
        let mut pace = Pace::of_song(&sheet, 1, 0, RATE, 2).unwrap().unwrap();
        let heard = play(&mut pace, &song, 4_096);
        assert!(heard.iter().all(|s| s.abs() <= 1.0));
        assert!(heard[heard.len() - 40_000..] == song[120_000..]);
    }

    #[test]
    fn a_song_that_leaves_faster_is_untouched_until_then() {
        let sheet = sheet(vec![change(5.0, 9.0, vec![p(2.0, 1.05)], vec![])]);
        let mut pace = Pace::of_song(&sheet, 0, 0, RATE, 1).unwrap().unwrap();
        assert_eq!(pace.leaves_at(), Some(40_000));
        let song = song(9.0);
        let heard = play(&mut pace, &song, 1_000);
        assert!(heard[..40_000] == song[..40_000]);
        let seconds = leave_seconds(None, &sheet.changes[0]).unwrap();
        assert!((seconds - (2.0 + 1.95 / 1.05)).abs() < 1e-9, "{seconds}");
        assert!((heard.len() as f64 / 8_000.0 - 5.0 - seconds).abs() < 0.04, "{}", heard.len());
    }

    #[test]
    fn a_speed_that_is_kept_leads_into_the_next_change() {
        let changes = vec![change(5.0, 7.0, vec![], vec![p(0.0, 1.04)]), change(8.32, 10.4, vec![p(1.0, 1.0)], vec![])];
        let sheet = sheet(changes);
        let mut pace = Pace::of_song(&sheet, 1, 0, RATE, 1).unwrap().unwrap();
        assert_eq!(pace.leaves_at(), Some(64_000));
        let heard = play(&mut pace, &song(10.4), 777);
        let seconds = leave_seconds(Some(&sheet.changes[0]), &sheet.changes[1]).unwrap();
        assert!((seconds - (1.0 + 1.06)).abs() < 1e-9, "{seconds}");
        assert!((heard.len() as f64 / 8_000.0 - 8.0 - seconds).abs() < 0.04, "{}", heard.len());
    }

    #[test]
    fn a_song_left_at_its_very_end_is_not_over_too_early() {
        let sheet = sheet(vec![change(5.0, 7.0, vec![], vec![p(0.0, 1.05)]), change(9.0, 9.0, vec![], vec![])]);
        let mut pace = Pace::of_song(&sheet, 1, 0, RATE, 1).unwrap().unwrap();
        let heard = play(&mut pace, &song(9.0), 512);
        assert!(pace.leaves_at().unwrap() <= heard.len() as u64);
    }

    #[test]
    fn a_piece_at_another_speed_is_not_repeated() {
        let repeat = |from: f64| Repeat { from, to: from + 0.5, at: 0.0, every: 0.5, times: 2, fade: 0.6, without_bass: false };
        let with = |speed: Vec<Point>, from: f64| {
            let mut last = change(10.0, 10.0, vec![], vec![]);
            last.repeats = vec![repeat(from)];
            check_repeats(&sheet(vec![change(5.0, 7.0, vec![], speed), last]))
        };
        let back = || vec![p(0.0, 1.05), p(4.0, 1.0)];
        assert_eq!(with(back(), 9.5), Ok(()));
        assert_eq!(with(vec![], 0.5), Ok(()));
        for refused in [with(back(), 4.0), with(vec![p(0.0, 1.05)], 9.5)] {
            assert!(matches!(refused, Err(Error::Unsupported { change: 1, field: "repeats", .. })), "{refused:?}");
        }
    }
}
