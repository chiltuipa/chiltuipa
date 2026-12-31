//! How right, how fast and how large: `cargo run --release -p chilpa-chiltuipa-beats --example measure -- [WAV BEATS]...`
//!
//! Each WAV file (16 bit or 32 bit float) comes with a text file of the beats people tapped, one on a line: the
//! second, and if known the place in the bar. Without files only the time and memory for 45 s of drums are shown.
use chilpa_chiltuipa_beats::{look, Beat, Found};
use std::error::Error;
use std::time::Instant;

const PIECE: usize = 45;

fn main() -> Result<(), Box<dyn Error>> {
    println!("{} {}", std::env::consts::ARCH, std::env::consts::OS);
    let files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() { cost(&drums(44_100), 44_100)?; }
    let mut all = Vec::new();
    for pair in files.chunks(2) {
        let [wav, beats] = pair else { return Err("each WAV file needs a file of beats".into()) };
        let (samples, rate) = read_wav(&std::fs::read(wav)?).ok_or("not a WAV file of 16 bit or 32 bit float")?;
        let truth = read_beats(&std::fs::read_to_string(beats)?)?;
        println!("{wav}");
        // The song is looked at in pieces of 45 s, as DJ mode does.
        for (n, piece) in samples.chunks(rate as usize * PIECE).enumerate() {
            let begins_at = (n * PIECE) as f64;
            let found = cost_at(piece, rate, begins_at)?;
            let end = begins_at + piece.len() as f64 / f64::from(rate);
            let truth: Vec<_> = truth.iter().copied().filter(|b| b.0 >= begins_at && b.0 < end).collect();
            for ms in [70.0, 40.0, 15.0] { println!("    F within {ms} ms: {:.2}", f_measure(&found.beats, &truth, ms / 1000.0)); }
            all.extend(found.beats.iter().map(|b| (*b, truth.iter().copied().find(|t| (t.0 - b.time).abs() <= 0.04))));
        }
    }
    if !all.is_empty() { by_certainty(&all); }
    Ok(())
}

/// For each level of certainty, how many beats claimed it and how many of them were right.
fn by_certainty(all: &[(Beat, Option<(f64, u8)>)]) {
    println!("certainty   beats  right within 40 ms   places  right");
    for tenth in 1..10u8 {
        let level = |c: f64| (c * 10.0) as u8 == tenth;
        let beats: Vec<_> = all.iter().filter(|(b, _)| level(b.certainty)).collect();
        let places: Vec<_> = all.iter().filter_map(|(b, t)| t.filter(|t| t.1 > 0 && b.place > 0 && level(b.place_certainty)).map(|t| t.1 == b.place)).collect();
        let right = beats.iter().filter(|(_, t)| t.is_some()).count();
        let first = places.iter().filter(|right| **right).count();
        println!("0.{tenth}       {:>7}  {right:>18}  {:>7}  {first:>5}", beats.len(), places.len());
    }
}

fn f_measure(beats: &[Beat], truth: &[(f64, u8)], reach: f64) -> f64 {
    if beats.is_empty() && truth.is_empty() { return 1.0; }
    let hit = beats.iter().filter(|b| truth.iter().any(|t| (t.0 - b.time).abs() <= reach)).count();
    let met = truth.iter().filter(|t| beats.iter().any(|b| (t.0 - b.time).abs() <= reach)).count();
    let (precision, recall) = (hit as f64 / beats.len().max(1) as f64, met as f64 / truth.len().max(1) as f64);
    2.0 * precision * recall / (precision + recall).max(1e-9)
}

fn cost(samples: &[f32], rate: u32) -> Result<Found, Box<dyn Error>> { cost_at(samples, rate, 0.0) }

fn cost_at(samples: &[f32], rate: u32, begins_at: f64) -> Result<Found, Box<dyn Error>> {
    let start = Instant::now();
    let found = look(samples, rate, begins_at)?;
    let seconds = start.elapsed().as_secs_f64();
    println!("  {:.0} s of music from {begins_at} s: {} beats in {seconds:.3} s, {}", samples.len() as f64 / f64::from(rate), found.beats.len(), memory());
    Ok(found)
}

/// The most memory this program has used so far, where Linux tells it.
fn memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).map(str::trim);
    format!("peak memory {}", peak.unwrap_or("not known"))
}

/// A hit of noise twice a second.
fn drums(rate: usize) -> Vec<f32> {
    let mut x = 1u32;
    (0..rate * PIECE).map(|i| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let since = (i % (rate / 2)) as f32 / rate as f32;
        x as i32 as f32 / 2_147_483_648.0 * (-25.0 * since).exp()
    }).collect()
}

fn read_beats(text: &str) -> Result<Vec<(f64, u8)>, Box<dyn Error>> {
    text.lines().filter(|l| !l.trim().is_empty()).map(|line| -> Result<(f64, u8), Box<dyn Error>> {
        let mut words = line.split_whitespace();
        let time = words.next().unwrap_or_default().parse()?;
        Ok((time, words.next().and_then(|w| w.parse().ok()).unwrap_or(0)))
    }).collect()
}

/// The mean of the channels, and the rate.
fn read_wav(bytes: &[u8]) -> Option<(Vec<f32>, u32)> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" { return None; }
    let (mut at, mut format) = (12, None);
    loop {
        let size = u32::from_le_bytes(bytes.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        match bytes.get(at..at + 4)? {
            b"fmt " => {
                let short = |i: usize| Some(u16::from_le_bytes([*body.get(i)?, *body.get(i + 1)?]));
                format = Some((short(0)?, short(2)?, u32::from_le_bytes(body.get(4..8)?.try_into().ok()?), short(14)?));
            }
            b"data" => {
                let (kind, channels, rate, bits) = format?;
                let samples: Vec<f32> = match (kind, bits) {
                    (1, 16) => body.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0).collect(),
                    (3, 32) => body.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
                    _ => return None,
                };
                if channels == 0 { return None; }
                let mean = |frame: &[f32]| frame.iter().sum::<f32>() / f32::from(channels);
                return Some((samples.chunks_exact(usize::from(channels)).map(mean).collect(), rate));
            }
            _ => {}
        }
        at += 8 + size + size % 2;
    }
}
