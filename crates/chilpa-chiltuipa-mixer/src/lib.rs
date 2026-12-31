//! Two songs in, one stream out.
//!
//! The mixer has two decks. One of them plays; the song of the other is cued, and a crossfade of a length and
//! at a position the caller gives carries the sound over. Mids and highs cross with constant power. The bass
//! does not: two bass lines at once are mud, so below 190 Hz the old song plays on until the middle of the fade
//! and the new one takes over there, once.
//!
//! It knows samples and nothing else, so that the same code can feed this computer, a stream to a speaker or a
//! player on another machine. [`Mixer::process`] is the part that runs while music plays: it takes no lock,
//! allocates nothing and does not panic. Outside a fade a song at gain 1 passes bit for bit.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing))]

mod error;
mod fade;
mod filter;
mod gain;
mod sample;

pub use error::{Error, Result};
pub use fade::{BASS_HZ, SHORTEST_SECONDS};
pub use gain::{GAIN_MOST, GAIN_SECONDS};
pub use sample::Sample;

use core::ops::RangeInclusive;
use fade::Fade;
use gain::Gain;

/// The sample rates the mixer takes, in Hz.
pub const RATES: RangeInclusive<u32> = 8_000..=768_000;
/// The most channels of a song.
pub const CHANNELS_MOST: usize = 8;

/// What a song is made of: frames a second, and samples in a frame (interleaved).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: usize,
}

/// One of the two places a song can play from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deck {
    A,
    B,
}

impl Deck {
    pub fn other(self) -> Deck {
        match self {
            Deck::A => Deck::B,
            Deck::B => Deck::A,
        }
    }
}

/// Frames of each deck.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Frames {
    pub a: usize,
    pub b: usize,
}

impl Frames {
    fn of(live: Deck, playing: usize, next: usize) -> Frames {
        match live {
            Deck::A => Frames { a: playing, b: next },
            Deck::B => Frames { a: next, b: playing },
        }
    }
}

/// The two decks and the fade between them. Deck A plays first.
#[derive(Debug, Clone)]
pub struct Mixer {
    format: Format,
    live: Deck,
    /// The gain of the deck that plays, and of the other one.
    playing: Gain,
    next: Gain,
    cued: bool,
    fade: Option<Fade>,
}

impl Mixer {
    /// A mixer for songs of this format. Deck A plays, at gain 1.
    pub fn new(format: Format) -> Result<Mixer> {
        if !RATES.contains(&format.rate) { return Err(Error::Rate(format.rate)); }
        if !(1..=CHANNELS_MOST).contains(&format.channels) { return Err(Error::Channels(format.channels)); }
        Ok(Mixer { format, live: Deck::A, playing: Gain::new(1.0), next: Gain::new(1.0), cued: false, fade: None })
    }

    pub fn format(&self) -> Format { self.format }

    /// The deck that plays; during a fade the one that is on its way out.
    pub fn live(&self) -> Deck { self.live }

    /// Whether both decks sound now.
    pub fn fading(&self) -> bool { self.fade.as_ref().is_some_and(Fade::begun) }

    /// Puts the next song on the deck that does not play, at `gain`. A song of another rate or another number of
    /// channels is refused: nothing here resamples.
    pub fn cue(&mut self, song: Format, gain: f64) -> Result<Deck> {
        if song.rate != self.format.rate {
            return Err(Error::RatesDiffer { playing: self.format.rate, next: song.rate });
        }
        if song.channels != self.format.channels {
            return Err(Error::ChannelsDiffer { playing: self.format.channels, next: song.channels });
        }
        if self.fading() { return Err(Error::Fading); }
        self.next = Gain::new(gain::checked(gain)?);
        self.cued = true;
        Ok(self.live.other())
    }

    /// Moves the gain of a deck. One that is heard gets there in [`GAIN_SECONDS`], without a step.
    pub fn set_gain(&mut self, deck: Deck, gain: f64) -> Result<()> {
        let to = gain::checked(gain)?;
        let heard = deck == self.live || self.fading();
        let which = if deck == self.live { &mut self.playing } else { &mut self.next };
        if heard { which.move_to(to, self.format.rate) } else { *which = Gain::new(to) }
        Ok(())
    }

    /// Fades to the cued song: the fade begins `start_in` frames from the next frame that comes out and is
    /// `length` frames long. The cued song is taken from its first frame on when the fade begins. After it, that
    /// deck plays and the other one is free.
    pub fn crossfade(&mut self, start_in: u64, length: u64) -> Result<()> {
        if self.fade.is_some() { return Err(Error::Fading); }
        if !self.cued { return Err(Error::NothingCued); }
        self.fade = Some(Fade::new(start_in, length, self.format.rate)?);
        Ok(())
    }

    /// Takes back a fade that has not begun. False when there is none, or it has.
    pub fn cancel(&mut self) -> bool {
        let waits = self.fade.is_some() && !self.fading();
        if waits { self.fade = None; }
        waits
    }

    /// How many frames of each deck the next `frames` frames will take.
    pub fn needed(&self, frames: usize) -> Frames {
        let Some(fade) = &self.fade else { return Frames::of(self.live, frames, 0) };
        let (playing, next) = fade.needed(frames);
        Frames::of(self.live, playing, next)
    }

    /// Fills `out` from the decks (interleaved) and says how many frames of each it took. Each slice begins with
    /// the next frame of its song; [`Mixer::needed`] says how many frames it should hold. A slice that is shorter
    /// is a song that has ended: silence follows. Samples behind the last whole frame of `out` become silence.
    pub fn process<S: Sample>(&mut self, a: &[S], b: &[S], out: &mut [S]) -> Frames {
        let channels = self.format.channels;
        let (mut a, mut b) = (Song { rest: a, channels, taken: 0 }, Song { rest: b, channels, taken: 0 });
        let (mut rest, tail) = out.split_at_mut(out.len() - out.len() % channels);
        tail.fill(S::SILENCE);
        while !rest.is_empty() {
            let frames = rest.len() / channels;
            let run = self.fade.as_ref().map_or(frames, |f| f.run(frames));
            let (now, later) = rest.split_at_mut(run * channels);
            rest = later;
            let (from, to) = match self.live {
                Deck::A => (&mut a, &mut b),
                Deck::B => (&mut b, &mut a),
            };
            match &mut self.fade {
                Some(fade) if fade.begun() => {
                    fade.mix(from.take(run), to.take(run), now, channels, [&mut self.playing, &mut self.next]);
                }
                waiting => {
                    alone(from.take(run), now, channels, &mut self.playing);
                    if let Some(fade) = waiting { fade.pass(run); }
                }
            }
            if self.fade.as_ref().is_some_and(Fade::over) {
                self.live = self.live.other();
                self.playing = self.next;
                self.cued = false;
                self.fade = None;
            }
        }
        Frames { a: a.taken, b: b.taken }
    }
}

/// What is left of a deck's slice.
struct Song<'a, S> {
    rest: &'a [S],
    channels: usize,
    taken: usize,
}

impl<'a, S> Song<'a, S> {
    /// The next frames, at most `frames`: fewer when the song has ended.
    fn take(&mut self, frames: usize) -> &'a [S] {
        let frames = frames.min(self.rest.len() / self.channels);
        let (now, later) = self.rest.split_at(frames * self.channels);
        self.rest = later;
        self.taken += frames;
        now
    }
}

/// One song by itself. At gain 1 the samples are copied, not calculated.
fn alone<S: Sample>(song: &[S], out: &mut [S], channels: usize, gain: &mut Gain) {
    if gain.is_one() {
        let mut song = song.iter();
        for o in out { *o = song.next().copied().unwrap_or(S::SILENCE); }
        return;
    }
    let mut song = song.chunks_exact(channels);
    for frame in out.chunks_exact_mut(channels) {
        let g = gain.next();
        let mut from = song.next().unwrap_or(&[]).iter();
        for o in frame { *o = from.next().map_or(S::SILENCE, |s| S::from_f64(s.to_f64() * g)); }
    }
}
