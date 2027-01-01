//! The way with a model: what the small network of Beat This! hears.
use crate::archive::Archive;
use crate::{mel, net, resample, Error, Found, Result};
use sha2::{Digest, Sha256};

/// Where the authors of the model keep it: `small0` of Beat This!, code and weights under the MIT licence.
pub const MODEL_URL: &str = "https://cloud.cp.jku.at/public.php/dav/files/7ik4RrBKTS273gp/small0.ckpt";
/// The size of the file in bytes, to say it before it is fetched.
pub const MODEL_BYTES: u64 = 8_451_101;
/// The SHA-256 of the file. [`Model::read`] takes no other.
pub const MODEL_SHA256: &str = "6074be2c4d490c5f6101fcc374a1ec72ae93456e23bb6019783b849f5dc7d47b";

/// What the model says to one moment: the logarithms of the odds for a beat, and for the first beat of a bar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Answer {
    pub beat: f64,
    pub first: f64,
}

/// The model was taught with pieces of this many moments, and not on their edges.
const PIECE: usize = 1500;
const EDGE: usize = 6;

/// The model, ready to listen. About 8 MB.
pub struct Model(net::Net);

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
    pub fn unchecked(file: &[u8]) -> Result<Model> { Ok(Model(net::Net::read(&mut Archive::open(file)?)?)) }

    /// The same as [`crate::look`], with the model: right far more often, and it knows better when it is not.
    pub fn look(&self, samples: &[f32], rate: u32, begins_at: f64) -> Result<Found> { crate::search(samples, rate, begins_at, Some(self)) }

    /// What the network itself says to samples at 22,050 Hz: for each fiftieth of a second the logarithm of the odds
    /// for a beat and for the first beat of a bar. For a comparison with the original.
    #[doc(hidden)]
    pub fn raw(&self, samples: &[f64]) -> Vec<(f64, f64)> { self.listen(samples, mel::RATE).iter().map(|a| (a.beat, a.first)).collect() }

    pub(crate) fn listen(&self, samples: &[f64], rate: f64) -> Vec<Answer> { self.hear(&mel::spectrum(&resample::resample(samples, rate, mel::RATE))) }

    /// In pieces that overlap by their edges, as the original does it; where two know an answer, the first is taken.
    fn hear(&self, spectrum: &[f32]) -> Vec<Answer> {
        let moments = spectrum.len() / mel::BANDS;
        let step = PIECE - 2 * EDGE;
        let mut answers: Vec<Answer> = Vec::with_capacity(moments);
        while answers.len() < moments {
            // The last piece reaches back, so that it is a whole one.
            let begin = if moments > step { answers.len().min(moments - step) } else { 0 };
            let end = (begin + step + EDGE).min(moments);
            // Silence in front of the beginning and behind the end.
            let mut piece = vec![0.0; EDGE.saturating_sub(begin) * mel::BANDS];
            piece.extend_from_slice(&spectrum[begin.saturating_sub(EDGE) * mel::BANDS..end * mel::BANDS]);
            piece.resize(piece.len() + (begin + step + EDGE - end).min(EDGE) * mel::BANDS, 0.0);
            let heard = self.0.run(&piece);
            let known = answers.len() - begin;
            answers.extend_from_slice(&heard[EDGE + known..heard.len() - EDGE]);
        }
        answers
    }
}
