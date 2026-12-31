//! Reads a WAV file with 16-bit samples, which is all the examples need.
pub struct Wav {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
}

pub fn wav(path: &std::path::Path) -> Result<Wav, String> {
    let file = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let wrong = || format!("{}: not a WAV file with 16-bit samples", path.display());
    let number = |at: usize, bytes: usize| file.get(at..at + bytes).map(|b| b.iter().rev().fold(0usize, |n, b| n << 8 | usize::from(*b)));
    if !file.starts_with(b"RIFF") { return Err(wrong()); }
    let (mut at, mut form) = (12, None);
    while let (Some(name), Some(size)) = (file.get(at..at + 4), number(at + 4, 4)) {
        let body = at + 8;
        if name == b"fmt " { form = number(body, 2).zip(number(body + 2, 2)).zip(number(body + 4, 4)).zip(number(body + 14, 2)); }
        if name == b"data" {
            let Some((((1, channels), rate), 16)) = form else { return Err(wrong()) };
            let bytes = &file[body..file.len().min(body + size)];
            let samples = bytes.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0).collect::<Vec<_>>();
            let whole = samples.len() / channels.max(1) * channels;
            return Ok(Wav { samples: samples[..whole].to_vec(), channels, rate: rate as u32 });
        }
        at = body + size + size % 2;
    }
    Err(wrong())
}

/// The model file, given on the command line.
pub fn model(path: &str) -> Result<chilpa_chiltuipa_voices::Model, String> {
    let file = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    chilpa_chiltuipa_voices::Model::read(&file).map_err(|e| format!("{path}: {e} (it comes from {})", chilpa_chiltuipa_voices::MODEL_URL))
}
