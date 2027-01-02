//! A song at another speed and the same pitch.
//!
//! The song is played as it is. When it has run away from where it should be, it goes on a little further ahead or
//! back, at a place that sounds the same, with a short crossing. So a drum hit is the recorded one, sample by sample.
use crate::hits::Hits;
use crate::splice::{gains, sound, unlike};
use crate::{Error, Result, Speeds, CHANNELS_MOST, RATES};

/// How far ahead or back the song may go on, in seconds: one period of the lowest bass note of 40 Hz.
const REACH: f64 = 0.025;
/// The length of a crossing.
const CROSSING: f64 = 0.024;
/// How often a crossing is thought about.
const LOOK: f64 = 0.005;
/// The sound around a hit that is never part of a crossing, before and behind it.
const HIT_BEFORE: f64 = 0.004;
const HIT_AFTER: f64 = 0.012;
/// Being this far from where the song should be costs as much as a crossing of two sounds with nothing in common.
const FAR: f64 = 0.020;
/// The same shortly before a hit: the hit is to fall on its place.
const FAR_AT_HIT: f64 = 0.009;
/// How far ahead hits are looked for: behind a crossing there has to be time for another try before the hit.
const AHEAD: f64 = 0.070;
/// What a crossing costs by itself, so that there are few of them.
const COST: f32 = 0.03;
/// Further away than this the song goes on at the right place, also through a hit.
const LOST: f64 = 0.035;
/// The sample rate the first, rough search works at.
const ROUGH: f64 = 11_025.0;

/// Plays a song at the speeds of a change. Samples of the song go in, from the frame where the change begins on;
/// samples to be heard come out.
#[derive(Debug)]
pub struct Stretch {
    channels: usize,
    rate: f64,
    speeds: Speeds,
    hits: Hits,
    /// The samples that are still needed; the first of them is frame `first` of the song.
    kept: Vec<f32>,
    first: usize,
    /// The same in one channel and a lower rate, for the rough search: one value for every `rough` frames.
    small: Vec<f32>,
    rough: usize,
    ended: bool,
    /// The next frame of the song to be heard, and how many were heard.
    at: usize,
    heard: u64,
    /// The crossing that is under way.
    crossing: Option<Crossing>,
    lengths: Lengths,
}

#[derive(Debug, Clone, Copy)]
struct Crossing {
    /// The frame of the song that is heard next on the new side.
    to: usize,
    done: usize,
    unlike: f32,
}

/// The times above, in frames.
#[derive(Debug, Clone, Copy)]
struct Lengths {
    reach: usize,
    crossing: usize,
    look: u64,
    before: i64,
    after: i64,
    ahead: usize,
    /// How far behind the place that is heard the samples have to reach before a crossing is thought about: over the
    /// furthest place the song can go on at, and the hits known until there.
    needed: usize,
}

impl Stretch {
    /// One channel, or up to [`CHANNELS_MOST`] whose samples take turns.
    pub fn new(rate: u32, channels: usize, speeds: Speeds) -> Result<Stretch> {
        if !RATES.contains(&rate) { return Err(Error::Rate(rate)); }
        if !(1..=CHANNELS_MOST).contains(&channels) { return Err(Error::Channels(channels)); }
        let rate = f64::from(rate);
        let frames = |seconds: f64| (seconds * rate) as usize;
        let hits = Hits::new(rate, channels);
        let rough = ((rate / ROUGH) as usize).max(1);
        let ahead = frames(AHEAD);
        let lengths = Lengths {
            reach: frames(REACH),
            crossing: frames(CROSSING),
            look: frames(LOOK) as u64,
            before: frames(HIT_BEFORE) as i64,
            after: frames(HIT_AFTER) as i64,
            ahead,
            needed: frames(REACH) + frames(CROSSING) + ahead + hits.delay() + 2 * rough,
        };
        Ok(Stretch { channels, rate, speeds, hits, kept: Vec::new(), first: 0, small: Vec::new(), rough, ended: false, at: 0, heard: 0, crossing: None, lengths })
    }

    /// More of the song. A sample that is no number, or above 1e10, counts as silence.
    pub fn push(&mut self, samples: &[f32]) {
        debug_assert_eq!(samples.len() % self.channels, 0, "half a frame");
        let samples = &samples[..samples.len() - samples.len() % self.channels];
        let begin = self.kept.len();
        self.kept.extend(samples.iter().map(|s| sound(*s)));
        self.hits.push(&self.kept[begin..]);
        let piece = self.rough * self.channels;
        let from = (self.small.len() * piece).min(self.kept.len());
        self.small.extend(self.kept[from..].chunks_exact(piece).map(|p| p.iter().sum::<f32>() / piece as f32));
    }

    /// The song has no more samples.
    pub fn end(&mut self) { self.ended = true; }

    /// How many frames of the song this keeps ready, at most, before it can go on.
    pub fn delay(&self) -> usize { self.lengths.needed + 1 }

    /// The frame of the song that is heard next, counted from where the change begins. When the speed is 1 again, the
    /// song can be played on from here without this.
    pub fn place(&self) -> usize { self.crossing.map_or(self.at, |c| c.to) }

    /// Whether the song is between two places just now.
    pub fn is_crossing(&self) -> bool { self.crossing.is_some() }

    /// Fills whole frames and says how many samples there were: fewer than asked for when the song has to go on first,
    /// none after its end.
    pub fn pull(&mut self, out: &mut [f32]) -> usize {
        let frames = out.len() / self.channels;
        let mut done = 0;
        while done < frames {
            let have = self.first + self.kept.len() / self.channels;
            if !self.ended && self.at + self.lengths.needed >= have { break; }
            if self.at >= have { break; }
            if self.crossing.is_none() && self.heard.is_multiple_of(self.lengths.look) { self.think(have); }
            // Up to the next moment something can change.
            let until = (self.lengths.look - self.heard % self.lengths.look) as usize;
            let mut run = until.min(frames - done).min(have - self.at);
            if !self.ended { run = run.min(have - self.lengths.needed - self.at); }
            let to = &mut out[done * self.channels..];
            run = match self.crossing { Some(c) => self.cross(c, run, to), None => self.copy(run, to) };
            done += run;
            self.heard += run as u64;
        }
        self.forget();
        done * self.channels
    }

    fn sample(&self, frame: usize) -> usize { (frame - self.first) * self.channels }

    fn copy(&mut self, run: usize, out: &mut [f32]) -> usize {
        let from = self.sample(self.at);
        let samples = run * self.channels;
        out[..samples].copy_from_slice(&self.kept[from..from + samples]);
        self.at += run;
        run
    }

    fn cross(&mut self, mut c: Crossing, run: usize, out: &mut [f32]) -> usize {
        let run = run.min(self.lengths.crossing - c.done);
        let (old, new) = (self.sample(self.at), self.sample(c.to));
        for i in 0..run {
            let place = (c.done + i + 1) as f32 / self.lengths.crossing as f32;
            let (before, after) = gains(place, c.unlike);
            for ch in 0..self.channels {
                let k = i * self.channels + ch;
                out[k] = self.kept[old + k] * before + self.kept[new + k] * after;
            }
        }
        self.at += run;
        c.to += run;
        c.done += run;
        self.crossing = Some(c);
        if c.done == self.lengths.crossing {
            self.at = c.to;
            self.crossing = None;
        }
        run
    }

    /// Decides whether the song goes on somewhere else, and where.
    fn think(&mut self, have: usize) {
        let l = self.lengths;
        // Where the song is against where it should be at the end of a crossing, in frames; above 0 is too far ahead.
        let then = (self.heard as f64 + l.crossing as f64) / self.rate;
        let should = self.speeds.song_at(then) * self.rate;
        let off = (self.at + l.crossing) as f64 - should;
        if off.abs() < 1.0 { return; }
        let at = self.at as i64;
        let near = self.hits.between(at + l.crossing as i64, at + l.ahead as i64);
        let far = self.rate * if near { FAR_AT_HIT } else { FAR };
        let price = |jump: i64| { let d = (off + jump as f64) / far; (d * d) as f32 };
        let lost = off.abs() > LOST * self.rate;
        let stay = price(0);
        if stay <= COST { return; }

        // Only towards the right place, and as far past it as it was off.
        let most = ((2.0 * off.abs()) as i64).min((l.reach + if lost { l.ahead } else { 0 }) as i64);
        let back = at - (self.first as i64);
        let room = have as i64 - at - l.crossing as i64;
        let (low, high) = if off > 0.0 { (-most.min(back), -1) } else { (1, most.min(room)) };
        if room <= 0 || low > high { return; }
        let clear = |jump: i64| {
            let (from, to) = (at.min(at + jump) - l.after, at.max(at + jump) + l.crossing as i64 + l.before);
            !self.hits.between(from, to)
        };
        if lost {
            // Nothing alike may be near. The place that is wanted counts more than how it sounds.
            let jump = (-off as i64).clamp(low, high);
            self.go(jump);
            return;
        }

        // A rough search first, then every frame around the best.
        let step = self.rough as i64;
        let small = l.crossing / self.rough;
        let begin = (self.at - self.first) / self.rough;
        let mut best: Option<(f32, i64)> = None;
        if let Some(here) = self.small.get(begin..begin + small) {
            for k in low / step..=high / step {
                let jump = k * step;
                if jump == 0 || jump < low || jump > high { continue; }
                let cost = COST + price(jump);
                if cost >= best.map_or(stay, |b| b.0) || !clear(jump) { continue; }
                let Some(there) = (begin as i64 + k).try_into().ok().and_then(|b: usize| self.small.get(b..b + small)) else { continue };
                let cost = cost + unlike(here, there);
                if best.is_none_or(|b| cost < b.0) { best = Some((cost, jump)); }
            }
        }
        let Some((_, rough)) = best else { return };
        let mut best = (stay, 0);
        for jump in (rough - step).max(low)..=(rough + step).min(high) {
            if jump == 0 || !clear(jump) { continue; }
            let cost = COST + price(jump) + self.unlike(jump);
            if cost < best.0 { best = (cost, jump); }
        }
        if best.1 != 0 { self.go(best.1); }
    }

    /// How unlike the place `jump` frames away is, over a crossing.
    fn unlike(&self, jump: i64) -> f32 {
        let (old, new) = (self.sample(self.at), self.sample((self.at as i64 + jump) as usize));
        let length = self.lengths.crossing * self.channels;
        unlike(&self.kept[old..old + length], &self.kept[new..new + length])
    }

    fn go(&mut self, jump: i64) {
        self.crossing = Some(Crossing { to: (self.at as i64 + jump) as usize, done: 0, unlike: self.unlike(jump) });
    }

    /// Lets go of what is not needed any more, in pieces of a second or so.
    fn forget(&mut self) {
        let l = self.lengths;
        let least = self.at.min(self.place()).saturating_sub(2 * l.reach + (LOST * self.rate) as usize);
        let gone = (least - self.first.min(least)) / self.rough * self.rough;
        if gone < self.rate as usize { return; }
        self.kept.drain(..gone * self.channels);
        self.small.drain(..gone / self.rough);
        self.first += gone;
        self.hits.forget(self.first);
    }
}
