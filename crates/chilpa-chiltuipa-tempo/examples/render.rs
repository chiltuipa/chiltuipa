//! Plays a file at another speed or a voice at another pitch, for measuring and for listening.
//!
//! `render speed 1.05 44100 2 < song.f32 > out.f32` and `render pitch -1 44100 1 < voice.f32 > out.f32`: raw samples,
//! 32-bit floats of this machine. Without arguments: the processor time for a minute of made-up music.
use chilpa_chiltuipa_tempo::{shift, Speeds, Stretch};
use std::io::{Read, Write};
use std::time::Instant;

type Done<T> = Result<T, Box<dyn std::error::Error>>;

fn stretch(song: &[f32], rate: u32, channels: usize, speed: f64) -> Done<Vec<f32>> {
    let mut stretch = Stretch::new(rate, channels, Speeds::steady(speed)?)?;
    // Half a frame at the end is left out.
    let song = &song[..song.len() - song.len() % channels];
    let (mut out, mut block) = (Vec::new(), vec![0.0; 1024 * channels]);
    let mut pieces = song.chunks(1024 * channels);
    loop {
        match pieces.next() { Some(piece) => stretch.push(piece), None => stretch.end() }
        loop {
            let got = stretch.pull(&mut block);
            if got == 0 { break; }
            out.extend_from_slice(&block[..got]);
        }
        if pieces.len() == 0 && stretch.place() * channels >= song.len() { return Ok(out); }
    }
}

fn main() -> Done<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [what, value, rate, channels] = args.as_slice() else { return cost(); };
    let (value, rate, channels) = (value.parse()?, rate.parse()?, channels.parse()?);
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    let song: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_ne_bytes(*b)).collect();
    let begin = Instant::now();
    let out = if what == "pitch" { shift(&song, rate, channels, value)? } else { stretch(&song, rate, channels, value)? };
    eprintln!("{:.4}", begin.elapsed().as_secs_f64());
    let bytes: Vec<u8> = out.iter().flat_map(|s| s.to_ne_bytes()).collect();
    Ok(std::io::stdout().write_all(&bytes)?)
}

fn cost() -> Done<()> {
    let sample = |i: usize| {
        let (t, beat) = (i as f32 / 44_100.0, (i % 11_025) as f32 / 44_100.0);
        0.2 * (t * 345.6).sin() + 0.1 * (t * 1382.3).sin() + 0.1 * (t * 2071.0).sin() + 0.4 * (beat * 380.0).sin() * (-beat * 25.0).exp()
    };
    let one: Vec<f32> = (0..60 * 44_100).map(sample).collect();
    let two: Vec<f32> = one.iter().flat_map(|s| [*s, *s]).collect();
    for speed in [0.94, 1.0, 1.06] {
        let begin = Instant::now();
        let heard = stretch(&two, 44_100, 2, speed)?;
        println!("speed {speed}: {:.2} s for 60 s of two channels, {:.1} s heard", begin.elapsed().as_secs_f64(), heard.len() as f64 / 88_200.0);
    }
    let begin = Instant::now();
    shift(&one[..10 * 44_100], 44_100, 1, 1.0)?;
    println!("a semitone: {:.2} s for 10 s of one channel", begin.elapsed().as_secs_f64());
    Ok(())
}
