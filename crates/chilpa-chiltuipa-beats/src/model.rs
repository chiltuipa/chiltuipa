//! The way with a model: what the small network of Beat This! hears.
use crate::archive::Archive;
use crate::{mel, net, resample, Error, Found, Result, THREAD};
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
    /// Uses one thread; see [`Model::look_with_threads`] for multi-core execution.
    pub fn look(&self, samples: &[f32], rate: u32, begins_at: f64) -> Result<Found> {
        crate::search(samples, rate, begins_at, Some(self), 1)
    }

    /// The same as [`Model::look`], using up to `threads` OS threads (clamped to `1..=16`).
    /// Parallelism runs inside each 30 s piece (a scoped `rayon::ThreadPool` for the network and
    /// `std::thread::scope` for resampling and spectrum frames), keeping peak memory flat and
    /// producing bit-for-bit identical output for every thread count. The scoped pool is dropped
    /// before this call returns, signalling its worker threads to stop; no global thread pool is
    /// initialized.
    pub fn look_with_threads(&self, samples: &[f32], rate: u32, begins_at: f64, threads: usize) -> Result<Found> {
        crate::search(samples, rate, begins_at, Some(self), threads.clamp(1, 16))
    }

    /// What the network itself says to samples at 22,050 Hz: for each fiftieth of a second the logarithm of the odds
    /// for a beat and for the first beat of a bar. For a comparison with the original.
    #[doc(hidden)]
    pub fn raw(&self, samples: &[f64]) -> Vec<(f64, f64)> {
        let f32s: Vec<f32> = samples.iter().map(|&x| x as f32).collect();
        self.listen(&f32s, mel::RATE, 1).unwrap_or_default().iter().map(|a| (a.beat, a.first)).collect()
    }

    /// Same as [`Model::raw`], running with up to `threads` OS threads (clamped to `1..=16`).
    #[doc(hidden)]
    pub fn raw_with_threads(&self, samples: &[f64], threads: usize) -> Result<Vec<(f64, f64)>> {
        let f32s: Vec<f32> = samples.iter().map(|&x| x as f32).collect();
        Ok(self.listen(&f32s, mel::RATE, threads)?.iter().map(|a| (a.beat, a.first)).collect())
    }

    /// Resamples, computes mel frames, and runs the network piece by piece so long songs never
    /// allocate full-song `f64` audio or spectrogram buffers.
    pub(crate) fn listen(&self, samples: &[f32], rate: f64, threads: usize) -> Result<Vec<Answer>> {
        let total_len = resample::output_len(samples.len(), rate, mel::RATE);
        if total_len <= mel::SIZE / 2 {
            return Ok(Vec::new());
        }
        let moments = total_len / mel::HOP + 1;
        let step = PIECE - 2 * EDGE;
        let filter = mel::MelFilter::new();
        let threads = threads.clamp(1, 16);
        // Always build a scoped pool, even for `threads == 1`, so rten-gemm's calls to
        // `rayon::current_num_threads()` never initialize rayon's global thread pool.
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).thread_name(|_| THREAD.to_string()).build().map_err(|_| Error::Threads)?;
        let mut answers: Vec<Answer> = Vec::with_capacity(moments);
        while answers.len() < moments {
            // The last piece reaches back, so that it is a whole one.
            let begin = if moments > step { answers.len().min(moments - step) } else { 0 };
            let end = (begin + step + EDGE).min(moments);
            let m_lo = begin.saturating_sub(EDGE);
            let lead_zeros = EDGE.saturating_sub(begin);
            let tail_zeros = (begin + step + EDGE - end).min(EDGE);
            let spec = filter.spectrum_chunk(total_len, m_lo, end, |lo, hi| {
                resample::resample_range(samples, rate, mel::RATE, lo, hi, threads)
            });
            let mut piece = vec![0.0f32; lead_zeros * mel::BANDS];
            piece.extend_from_slice(&spec);
            piece.resize(piece.len() + tail_zeros * mel::BANDS, 0.0);
            let heard = pool.install(|| self.0.run(&piece, threads))?;
            let known = answers.len() - begin;
            answers.extend_from_slice(&heard[EDGE + known..heard.len() - EDGE]);
        }
        drop(pool);
        Ok(answers)
    }
}
