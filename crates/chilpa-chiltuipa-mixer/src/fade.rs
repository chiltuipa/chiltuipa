//! The crossfade: what each deck gives at each frame, and the guard against clipping.
//!
//! ```text
//!              begin                         middle                           end
//! old song     | in  |                         :                         |     |
//!   highs      1 ------ cos -------------------:------------------------------ 0
//!   bass       1 ------------------------------|0
//! new song     |                               :                         | out |
//!   highs      0 ------ sin -------------------:------------------------------ 1
//!   bass                                      0|------------------------------ 1
//! ```
//!
//! "in" and "out" are the settling parts: there the crossover comes into the old song and leaves the new one (see
//! `filter`). At the first frame the sound is the old song itself, behind the last frame it is the new one itself.
use crate::filter::{warped, Crossover};
use crate::gain::Gain;
use crate::{Error, Result, Sample, CHANNELS_MOST};
use core::f64::consts::FRAC_PI_2;

/// Below this the bass changes over at once in the middle of the fade.
pub const BASS_HZ: f64 = 190.0;
/// The shortest crossfade. In less the crossover cannot come and go unheard.
pub const SHORTEST_SECONDS: u32 = 1;

/// Where the corner of the crossover begins and ends its way: far below hearing.
const UNHEARD_HZ: f64 = 2.0;
/// The settling parts: an eighth of the fade each, at most this long.
const SETTLE_SECONDS: f64 = 1.5;
/// The bass changes over in this time.
const SWAP_SECONDS: f64 = 0.1;
/// The guard lets go in a straight line: from silence to full in this time.
const RELEASE_SECONDS: f64 = 0.2;
/// Larger than any song. What is above it, or no number, must not stay in the filters for the rest of the fade.
const ABSURD: f64 = 1e6;

type Frame = [f64; CHANNELS_MOST];

#[derive(Debug, Clone)]
pub(crate) struct Fade {
    /// Frames until it begins.
    wait: u64,
    /// The frame that comes next, of `length`.
    at: u64,
    length: u64,
    /// The length of a settling part; its outer part, `edge`, blends the song itself with the crossover's sum.
    settle: u64,
    edge: u64,
    swap_from: u64,
    swap: u64,
    /// The factor that takes the corner up in one settling part, frame by frame.
    slide: f64,
    bass: f64,
    old: Crossover,
    new: Crossover,
    /// What the guard leaves of the level now, and how much it gives back with each frame.
    guard: f64,
    release: f64,
}

impl Fade {
    pub fn new(wait: u64, length: u64, rate: u32) -> Result<Fade> {
        let least = u64::from(rate) * u64::from(SHORTEST_SECONDS);
        if length < least { return Err(Error::TooShort { frames: length, least }); }
        let rate = f64::from(rate);
        let settle = (length / 8).min((rate * SETTLE_SECONDS) as u64);
        let edge = settle / 8;
        let swap = (rate * SWAP_SECONDS) as u64;
        let (unheard, bass) = (warped(UNHEARD_HZ, rate), warped(BASS_HZ, rate));
        Ok(Fade {
            wait,
            at: 0,
            length,
            settle,
            edge,
            swap_from: length / 2 - swap / 2,
            swap,
            slide: ((bass / unheard).ln() / (settle - edge) as f64).exp(),
            bass,
            old: Crossover::new(unheard),
            new: Crossover::new(bass),
            guard: 1.0,
            release: 1.0 / (rate * RELEASE_SECONDS),
        })
    }

    pub fn begun(&self) -> bool { self.wait == 0 }

    pub fn over(&self) -> bool { self.at >= self.length }

    /// Lets frames go by before the beginning.
    pub fn pass(&mut self, frames: usize) { self.wait = self.wait.saturating_sub(frames as u64); }

    /// How many of `frames` go by until something changes: the beginning or the end.
    pub fn run(&self, frames: usize) -> usize {
        let until = if self.wait > 0 { self.wait } else { self.length - self.at };
        usize::try_from(until).map_or(frames, |u| u.min(frames))
    }

    /// The frames of the old and of the new song in the next `frames`.
    pub fn needed(&self, frames: usize) -> (usize, usize) {
        let until_end = self.wait.saturating_add(self.length - self.at);
        let old = usize::try_from(until_end).map_or(frames, |u| u.min(frames));
        let new = usize::try_from(self.wait).map_or(0, |w| frames.saturating_sub(w));
        (old, new)
    }

    /// Mixes the frames of `out`, no more than [`Fade::run`] allows. A song that is shorter goes on as silence.
    pub fn mix<S: Sample>(&mut self, old: &[S], new: &[S], out: &mut [S], channels: usize, gains: [&mut Gain; 2]) {
        let (mut old, mut new) = (old.chunks_exact(channels), new.chunks_exact(channels));
        let [old_gain, new_gain] = gains;
        for frame in out.chunks_exact_mut(channels) {
            let was = heard(old.next(), old_gain.next());
            let comes = heard(new.next(), new_gain.next());
            let sum = self.frame(&was, &comes, channels);
            for (o, s) in frame.iter_mut().zip(sum) { *o = S::from_f64(s); }
        }
    }

    fn frame(&mut self, was: &Frame, comes: &Frame, channels: usize) -> Frame {
        let (at, to_end) = (self.at, self.length - self.at);
        self.move_corners(at, to_end);

        let (new_high, old_high) = (FRAC_PI_2 * at as f64 / self.length as f64).sin_cos();
        let (new_low, old_low) = if at < self.swap_from {
            (0.0, 1.0)
        } else if at < self.swap_from + self.swap {
            (FRAC_PI_2 * (at - self.swap_from) as f64 / self.swap as f64).sin_cos()
        } else {
            (1.0, 0.0)
        };
        let (mut a, mut b) = ([0.0; CHANNELS_MOST], [0.0; CHANNELS_MOST]);
        self.old.frame(was, channels, old_low, old_high, &mut a);
        self.new.frame(comes, channels, new_low, new_high, &mut b);

        // 0 at the first frame and behind the last, 1 between the two edges.
        let inside = (at.min(to_end) as f64 / self.edge as f64).min(1.0);
        // At the edges the song that is (nearly) alone is blended with itself behind the crossover.
        let mut loudest_alone = 0.0_f64;
        if inside < 1.0 {
            let (dry, level, wet) = if at < self.edge { (was, old_high, &mut a) } else { (comes, new_high, &mut b) };
            for (w, d) in wet.iter_mut().zip(dry) {
                *w = d * level + (*w - d * level) * inside;
                loudest_alone = loudest_alone.max(d.abs());
            }
        }

        let mut sum = [0.0; CHANNELS_MOST];
        for ((s, a), b) in sum.iter_mut().zip(a).zip(b) { *s = a + b; }
        self.hold_down(&mut sum, inside, loudest_alone);
        self.at += 1;
        if self.at.is_multiple_of(1024) {
            self.old.settle();
            self.new.settle();
        }
        sum
    }

    /// The corner of the old song's crossover comes up behind the first edge, that of the new one goes down
    /// before the last.
    fn move_corners(&mut self, at: u64, to_end: u64) {
        if at == self.settle {
            self.old.set(self.bass);
        } else if (self.edge..self.settle).contains(&at) {
            self.old.slide(self.slide);
        }
        if (self.edge..self.settle).contains(&to_end) { self.new.slide(1.0 / self.slide); }
    }

    /// The guard against clipping, on all channels alike so that nothing moves to one side. A frame above full
    /// scale is taken down to it at once and the level comes back slowly; what never reaches full scale is not
    /// touched. At the edges it comes in and goes out with the rest, so a song that is itself above full scale
    /// (`alone`) is not cut there from one sample to the next.
    fn hold_down(&mut self, sum: &mut Frame, inside: f64, alone: f64) {
        let peak = sum.iter().fold(0.0_f64, |p, s| p.max(s.abs()));
        self.guard = (self.guard + self.release).min(1.0);
        if peak * self.guard > 1.0 { self.guard = 1.0 / peak; }
        let level = 1.0 - inside * (1.0 - self.guard);
        let most = ((1.0 - inside) * alone).max(1.0);
        for s in sum { *s = (*s * level).min(most).max(-most); }
    }
}

/// A frame at its gain, as numbers the filters can take.
#[inline]
fn heard<S: Sample>(song: Option<&[S]>, gain: f64) -> Frame {
    let mut frame = [0.0; CHANNELS_MOST];
    for (f, s) in frame.iter_mut().zip(song.unwrap_or(&[])) {
        let x = s.to_f64();
        *f = if x.is_nan() { 0.0 } else { x.clamp(-ABSURD, ABSURD) * gain };
    }
    frame
}
