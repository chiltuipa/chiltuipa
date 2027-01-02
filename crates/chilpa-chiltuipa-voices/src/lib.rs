//! Where somebody sings, raps or speaks in a song, for DJ mode: when each line begins and ends, and the places where
//! a change touches no word.
//!
//! A small open model listens ([`Model::listen`]) and says for every hundredth of a second how surely a voice is there
//! ([`Curve`]). A line begins and ends where the curve crosses the way between its own voice and the pause beside it,
//! not at one fixed level, so a singer who starts quietly is not taken for silence. Lyrics with times
//! ([`Curve::with_lyrics`]) add where one line ends and the next begins without a pause; they are checked against the
//! sound first, and put right when all of them are shifted.
//!
//! The model is not part of this crate. Who has fetched [`MODEL_URL`], because the listener asked for it, hands its
//! bytes to [`Model::read`]. This crate opens no file, asks no server and starts no thread.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod archive;
mod curve;
mod error;
mod lyrics;
#[cfg(test)]
#[path = "../tests/common/made.rs"]
mod made;
mod net;
#[cfg(test)]
mod properties;
mod sound;
mod spectrum;
#[cfg(test)]
mod speed;

pub use curve::{Curve, Found, Place, Voice, STEP};
pub use error::{Error, Result};
pub use lyrics::{Line, Shift, Word, SHIFT_MOST};
pub use sound::{Sound, RATE_LEAST, RATE_MOST};

use sha2::{Digest, Sha256};
use spectrum::{Spectrum, HOP};

/// Where the authors of the model keep it: `frame_mn10` of PretrainedSED, code and weights under the MIT licence.
pub const MODEL_URL: &str = "https://github.com/fschmid56/PretrainedSED/releases/download/v0.0.1/frame_mn10_strong_1.pt";
/// The size of the file in bytes, to say it before it is fetched.
pub const MODEL_BYTES: u64 = 15_537_114;
/// The SHA-256 of the file. [`Model::read`] takes no other.
pub const MODEL_SHA256: &str = "4a0fe320d5369987b772394c51881fb20a602967e6842f72f3e5c8181065ece7";

/// The model was taught with pieces of this many seconds.
const PIECE: usize = 10;
/// Of each piece the first and the last second are only there to be known: the answers between them are taken.
const MARGIN: usize = 1;

/// The model, ready to listen. About 14 MB.
pub struct Model {
    net: net::Net,
    spectrum: Spectrum,
}

impl Model {
    /// Reads the file from [`MODEL_URL`].
    pub fn read(file: &[u8]) -> Result<Model> {
        let sum = Sha256::digest(file);
        let same = sum.iter().zip(MODEL_SHA256.as_bytes().as_chunks::<2>().0).all(|(b, hex)| format!("{b:02x}").as_bytes() == hex);
        if !same { return Err(Error::OtherModel); }
        Model::unchecked(file)
    }

    /// Reads a file of the same layout without asking for the checksum. For tests, which bring weights of their own.
    #[doc(hidden)]
    pub fn unchecked(file: &[u8]) -> Result<Model> {
        Ok(Model { net: net::Net::read(&mut archive::Archive::open(file)?)?, spectrum: Spectrum::new() })
    }

    /// Listens to a song or a piece of one. Takes about a fifteenth of its length on one core; nothing is kept.
    pub fn listen(&self, sound: Sound<'_>) -> Result<Curve> {
        let sound = sound.mono()?;
        let (piece, margin) = (PIECE * sound::RATE, MARGIN * sound::RATE);
        let mut answers = Vec::with_capacity(sound.len() / (4 * HOP) + 1);
        for begin in (0..sound.len()).step_by(piece - 2 * margin) {
            // Silence before the beginning and behind the end.
            let mut heard = vec![0.0; piece];
            let (skip, from) = (margin.saturating_sub(begin), begin.saturating_sub(margin));
            heard[skip..].iter_mut().zip(&sound[from..]).for_each(|(h, s)| *h = *s);
            let piece = self.raw(&heard);
            let least = MARGIN * piece.len() / PIECE;
            answers.extend_from_slice(&piece[least..piece.len() - least]);
        }
        Ok(Curve::from_answers(&answers, sound.len() / HOP))
    }

    /// What the model says to one piece at 16 kHz, one answer for each 40 ms.
    #[doc(hidden)]
    pub fn raw(&self, piece: &[f32]) -> Vec<f32> { self.net.run(self.spectrum.bands(piece)) }
}
