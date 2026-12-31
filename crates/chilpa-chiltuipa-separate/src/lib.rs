//! Voice and music separator behind an exchangeable interface, with Spleeter 2-stems as the first model.
//!
//! Stereo samples at any supported sample rate go in; voice and music of the exact same length and rate
//! come out, with `voice + music == input` (after clamping non-finite samples to silence). A future model
//! implements [`Separator`] behind the same boundary.
//!
//! This crate opens no file, asks no server, needs no GPU and carries no Python. Callers pass the bytes
//! of the model file to [`Spleeter::read`], which verifies the SHA-256 before parsing.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod error;
mod fft;
mod format;
mod gemm;
#[cfg(test)]
mod properties;
mod scformer;
mod sound;
mod spleeter;
mod unet;

pub use error::{Error, Result};
pub use format::{MODEL_FP16_BYTES, MODEL_FP16_SHA256, SOURCE_ARCHIVE_SHA256};
pub use scformer::{
    scformer_frame_count, ScFormer, ScFormerRunner, SCFORMER_DEFAULT_CHUNK,
    SCFORMER_DEFAULT_OVERLAP, SCFORMER_FREQ_BINS, SCFORMER_STEMS,
};
#[cfg(feature = "scformer-ort")]
pub use scformer::OrtRunner;
#[cfg(feature = "scformer-rten")]
pub use scformer::RtenRunner;
pub use sound::{FourStems, Separated, Sound, MAX_SECONDS, RATE_LEAST, RATE_MOST};
pub use spleeter::{HighBand, Spleeter, DEFAULT_THREADS};

use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Cooperative cancellation handle checked between chunks, layers and matrix tiles.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn flag(&self) -> &AtomicBool {
        &self.0
    }
}

/// Exchangeable voice separator interface: a better model in 0.5.3 implements this same trait.
pub trait Separator {
    /// Short name identifying the separator model.
    fn name(&self) -> &str;

    /// Separates the given stereo excerpt into voice and music stems.
    ///
    /// Only the audio slice passed in is processed; callers hand in only the few seconds needed.
    /// Returns [`Error::Cancelled`] promptly when `cancel` is triggered.
    fn separate(&self, sound: Sound<'_>, cancel: &Cancel) -> Result<Separated>;
}
