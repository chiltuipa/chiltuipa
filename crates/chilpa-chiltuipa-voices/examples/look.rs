//! What is found in one song, and what it cost:
//! `cargo run --release -p chilpa-chiltuipa-voices --example look -- MODEL.pt SONG.wav [FROM SECONDS]`
//! The song is a WAV file with 16-bit samples.
mod common;
use chilpa_chiltuipa_voices::Sound;
use std::time::Instant;

fn main() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (Some(model), Some(song)) = (arguments.first(), arguments.get(1)) else { return Err("look MODEL.pt SONG.wav [FROM SECONDS]".into()) };
    let seconds = |n: usize, other: f64| arguments.get(n).map_or(Ok(other), |a| a.parse::<f64>().map_err(|e| format!("{a}: {e}")));
    let (from, length) = (seconds(2, 0.0)?.max(0.0), seconds(3, 1e6)?.max(0.0));

    let begin = Instant::now();
    let model = common::model(model)?;
    let read = begin.elapsed();
    let song = common::wav(song.as_ref())?;
    let frame = |s: f64| ((s * f64::from(song.rate)) as usize * song.channels).min(song.samples.len());
    let samples = &song.samples[frame(from)..frame(from + length)];
    let begin = Instant::now();
    let curve = model.listen(Sound { samples, channels: song.channels, rate: song.rate }).map_err(|e| e.to_string())?;
    let found = curve.look();
    let took = begin.elapsed();

    for v in &found.voices { println!("voice {:8.2} {:8.2}  {:.2}", from + v.from, from + v.to, v.certainty); }
    for p in &found.places { println!("place {:8.2} {:8.2} {:8.2}  {:.2}", from + p.time, from + p.from, from + p.to, p.certainty); }
    let heard = samples.len() as f64 / song.channels as f64 / f64::from(song.rate);
    println!("{}: {heard:.1} s of music in {:.2} s on one core, the model read in {:.2} s", std::env::consts::ARCH, took.as_secs_f64(), read.as_secs_f64());
    if let Some(most) = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| Some(s.lines().find(|l| l.starts_with("VmHWM"))?.to_owned())) {
        println!("most memory at once, with the whole song in it: {}", most.trim_start_matches("VmHWM:").trim());
    }
    Ok(())
}
