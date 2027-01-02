//! How right, how fast and how large, without the model and with it:
//!
//!     cargo run --release -p chilpa-chiltuipa-beats --example measure -- [--model FILE] [WAV BEATS]...
//!
//! Each WAV file (16, 24 or 32 bit) comes with a text file of the beats people marked, one on a line: the second, and
//! if known the place in the bar, and after that `part` where a part of the song begins. Without files only the time and memory for 45 s of drums are shown, and what is found
//! in made-up songs and where there is no beat.
#[path = "../tests/common/mod.rs"]
mod common;

use chilpa_chiltuipa_beats::{look, Beat, Found, Model, Phrase, STRETCH};
use common::{without_beat, Song, RATE};
use std::error::Error;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

type Failure = Box<dyn Error + Send + Sync>;

/// Songs are looked at in pieces of so many seconds, as DJ mode does.
const PIECE: usize = 45;
const LEVELS: [f64; 9] = [0.1, 0.2, 0.4, 0.6, 0.7, 0.8, 0.85, 0.9, 1.01];

fn main() -> Result<(), Failure> {
    println!("{} {}", std::env::consts::ARCH, std::env::consts::OS);
    let mut files: Vec<String> = std::env::args().skip(1).collect();
    let model = if files.first().is_some_and(|f| f == "--model") {
        let file = files.get(1).ok_or("--model needs a file")?;
        let model = Model::read(&std::fs::read(file)?)?;
        files.drain(..2);
        Some(model)
    } else { None };
    let ways: Vec<Option<&Model>> = if model.is_some() { vec![None, model.as_ref()] } else { vec![None] };
    for way in ways {
        println!("\n{}", if way.is_some() { "with the model" } else { "without the model" });
        if files.is_empty() { cost(way)?; made_up(way)?; } else { songs(&files, way)?; }
    }
    Ok(())
}

fn hear(way: Option<&Model>, samples: &[f32], rate: u32, begins_at: f64) -> chilpa_chiltuipa_beats::Result<Found> {
    match way { Some(model) => model.look(samples, rate, begins_at), None => look(samples, rate, begins_at) }
}

fn cost(way: Option<&Model>) -> Result<(), Failure> {
    let samples = drums(44_100);
    let start = Instant::now();
    let found = hear(way, &samples, 44_100, 0.0)?;
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    // Where Linux tells it: the most memory this program has used so far.
    let peak = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).map_or("not known", str::trim);
    println!("{PIECE} s of drums: {} beats in {:.2} s on one core, peak memory {peak}", found.beats.len(), start.elapsed().as_secs_f64());
    Ok(())
}

fn made_up(way: Option<&Model>) -> Result<(), Failure> {
    let most = |found: &Found| found.beats.iter().map(|b| b.certainty).fold(0.0, f64::max);
    for (what, song) in [
        ("100 beats a minute", Song::at(100.0)), ("128 beats a minute", Song::at(128.0)), ("70 beats a minute", Song::at(70.0)),
        ("from 95 to 113", Song { tempo: (95.0, 113.0), ..Song::default() }), ("from 120 to 106", Song { tempo: (120.0, 106.0), ..Song::default() }),
        ("a loose drummer", Song { wobble: 0.025, ..Song::at(105.0) }),
    ] {
        let (samples, truth) = song.play();
        let found = hear(way, &samples, song.rate, 0.0)?;
        let met = truth.iter().filter(|t| found.beats.iter().any(|b| (b.time - t.0).abs() <= 0.015)).count();
        println!("  {what}: {met} of {} beats within 15 ms, {} found, certainty at most {:.2}", truth.len(), found.beats.len(), most(&found));
    }
    for (what, samples) in without_beat() {
        let found = hear(way, &samples, RATE, 0.0)?;
        println!("  {what}: {} beats, certainty at most {:.2}", found.beats.len(), most(&found));
    }
    Ok(())
}

/// A piece with the beats that were found and those that people marked.
struct Heard {
    beats: Vec<Beat>,
    phrases: Vec<Phrase>,
    truth: Vec<(f64, u8)>,
    bars: Vec<Bar>,
}

/// A bar that people marked, and how many bars after the beginning of a part of the song it begins.
#[derive(Clone, Copy)]
struct Bar {
    time: f64,
    into: usize,
}

fn songs(files: &[String], way: Option<&Model>) -> Result<(), Failure> {
    let (turn, heard) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let work = || -> Result<(), Failure> {
        loop {
            let n = turn.fetch_add(1, Ordering::Relaxed);
            let Some(pair) = files.chunks(2).nth(n) else { return Ok(()) };
            let [wav, beats] = pair else { return Err("each WAV file needs a file of beats".into()) };
            let (samples, rate) = read_wav(&std::fs::read(wav)?).ok_or_else(|| format!("{wav} is not a WAV file of 16, 24 or 32 bit"))?;
            let marks = std::fs::read_to_string(beats)?;
            let (truth, bars) = (read_beats(&marks)?, read_bars(&marks));
            for (k, piece) in samples.chunks(rate as usize * PIECE).enumerate() {
                let from = (k * PIECE) as f64;
                let to = from + piece.len() as f64 / f64::from(rate);
                let truth: Vec<_> = truth.iter().copied().filter(|b| b.0 >= from && b.0 < to).collect();
                if truth.len() < 4 { continue; }
                let bars = bars.iter().copied().filter(|b| b.time >= from && b.time < to).collect();
                let found = hear(way, piece, rate, from)?;
                heard.lock().map_err(|_| "another thread has failed")?.push(((n, k), Heard { beats: found.beats, phrases: found.phrases, truth, bars }));
            }
        }
    };
    std::thread::scope(|s| -> Result<(), Failure> {
        let threads: Vec<_> = (0..std::thread::available_parallelism().map_or(1, usize::from)).map(|_| s.spawn(work)).collect();
        threads.into_iter().try_for_each(|t| t.join().map_err(|_| "a thread has failed")?)
    })?;
    let mut heard = heard.into_inner()?;
    heard.sort_by_key(|h| h.0);
    report(&heard.into_iter().map(|h| h.1).collect::<Vec<_>>());
    Ok(())
}

fn report(heard: &[Heard]) {
    let mean = |v: Vec<f64>| v.iter().sum::<f64>() / v.len().max(1) as f64;
    println!("{} pieces with {} marked beats", heard.len(), heard.iter().map(|h| h.truth.len()).sum::<usize>());
    for ms in [70.0, 40.0, 15.0] { println!("  F within {ms} ms: {:.3}", mean(heard.iter().map(|h| f_measure(h, ms / 1000.0)).collect())); }
    // People mark a beat a little early or late, each in a way of their own; the rest is this program's.
    let near: Vec<f64> = heard.iter().filter_map(|h| {
        let mut away: Vec<f64> = h.beats.iter().map(|b| b.time - nearest(&h.truth, b.time).0).filter(|d| d.abs() < 0.05).collect();
        away.sort_by(f64::total_cmp);
        let middle = *away.get(away.len() / 2).filter(|_| away.len() >= 8)?;
        Some(away.iter().filter(|d| (*d - middle).abs() <= 0.015).count() as f64 / away.len() as f64)
    }).collect();
    println!("  within 15 ms, less what the whole piece is early or late: {:.3} of the beats within 50 ms", mean(near));

    let judged: Vec<(&Beat, Judged)> = heard.iter().flat_map(|h| h.beats.iter().zip(judge(h))).collect();
    println!("  certainty     beats  right  or half/double |  places  right  or half a bar off");
    for level in LEVELS.windows(2) {
        let within = |c: f64| c >= level[0] && c < level[1];
        let beats: Vec<&Judged> = judged.iter().filter(|(b, _)| within(b.certainty)).map(|j| &j.1).collect();
        let places: Vec<(u8, u8)> = judged.iter().filter(|(b, j)| b.place > 0 && j.place > 0 && j.right && within(b.place_certainty)).map(|(b, j)| (b.place, j.place)).collect();
        let share = |n: usize, of: usize| if of == 0 { "    -".into() } else { format!("{:.3}", n as f64 / of as f64) };
        println!("  {:.2} to {:.2}  {:>6}  {}  {}          |  {:>6}  {}  {}", level[0], level[1].min(1.0), beats.len(),
            share(beats.iter().filter(|j| j.right).count(), beats.len()), share(beats.iter().filter(|j| j.right || j.half).count(), beats.len()),
            places.len(), share(places.iter().filter(|p| p.0 == p.1).count(), places.len()), share(places.iter().filter(|p| p.0 % 2 == p.1 % 2).count(), places.len()));
    }
    println!("  stretches of {STRETCH} beats: how many, all right, within 70 ms, or half/double");
    let whole = |beats: &[Beat]| beats[0].stretch_certainty;
    let each = |beats: &[Beat]| beats.iter().map(|b| b.certainty).fold(1.0, f64::min);
    stretches(heard, "by the certainty of the stretch", &[0.5, 0.6, 0.7, 0.8, 0.85, 0.9, 0.925, 0.95], whole);
    stretches(heard, "by the least certain of its beats", &[0.6, 0.7, 0.8, 0.85, 0.9], each);
    if heard.iter().any(|h| !h.bars.is_empty()) { phrases(heard); }
}

/// How many phrases begin where a part of the song does, or 4, 8, 12... bars after that, by what they claim.
fn phrases(heard: &[Heard]) {
    let share = |n: usize, of: usize| if of == 0 { "    -".into() } else { format!("{:.3}", n as f64 / of as f64) };
    let all: Vec<Bar> = heard.iter().flat_map(|h| h.bars.iter().copied()).collect();
    let (parts, fourth) = (all.iter().filter(|b| b.into == 0).count(), all.iter().filter(|b| b.into % 4 == 0).count());
    println!("  {} marked bars, {} of them begin a part, {} are a multiple of four bars into one", all.len(), share(parts, all.len()), share(fourth, all.len()));
    println!("  phrases that claim    how many  on a first beat  4, 8, 12... bars into a part  where a part begins");
    // The marked bar that begins at a phrase, if one does.
    let at = |h: &Heard, p: &Phrase| h.bars.iter().find(|b| (b.time - p.time).abs() <= 0.07).copied();
    for level in [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 1.01].windows(2) {
        let met: Vec<Option<Bar>> = heard.iter().flat_map(|h| h.phrases.iter().map(move |p| (p, at(h, p))))
            .filter(|(p, _)| p.certainty >= level[0] && p.certainty < level[1]).map(|m| m.1).collect();
        let count = |like: fn(&Bar) -> bool| share(met.iter().flatten().filter(|b| like(b)).count(), met.len());
        println!("  {:.2} to {:.2}  {:>6}  {}  {}  {}", level[0], level[1].min(1.0), met.len(), count(|_| true), count(|b| b.into % 4 == 0), count(|b| b.into == 0));
    }
    let found = |least: f64| heard.iter().flat_map(|h| h.bars.iter().filter(|b| b.into == 0).map(move |b| (h, b)))
        .filter(|(h, b)| h.phrases.iter().any(|p| p.certainty >= least && (p.time - b.time).abs() <= 0.07)).count();
    println!("  of the {parts} parts a phrase was found at {}, one that claims 0.5 at {}", share(found(0.0), parts), share(found(0.5), parts));
}

/// The stretches that claim at least so much, none of them over another, and how many were right.
fn stretches(heard: &[Heard], by: &str, levels: &[f64], claims: impl Fn(&[Beat]) -> f64) {
    println!("    {by}");
    let judged: Vec<Vec<Judged>> = heard.iter().map(judge).collect();
    for least in levels {
        let mut counts = [0; 4];
        for (h, judged) in heard.iter().zip(&judged) {
            let mut at = 0;
            while at + STRETCH <= h.beats.len() {
                if claims(&h.beats[at..at + STRETCH]) < *least { at += 1; continue; }
                let stretch = &judged[at..at + STRETCH];
                let all = [true, stretch.iter().all(|j| j.right), stretch.iter().all(|j| j.near), stretch.iter().all(|j| j.near || j.half)];
                for (count, yes) in counts.iter_mut().zip(all) { *count += usize::from(yes); }
                at += STRETCH;
            }
        }
        println!("    {least:.3}  {:>5}  {:>5}  {:>5}  {:>5}", counts[0], counts[1], counts[2], counts[3]);
    }
}

/// What the marks say to one found beat.
struct Judged {
    /// It is within 40 ms of a mark, and its neighbours stand at the marks before and after that one.
    right: bool,
    /// The same within 70 ms: the right beat, but not in its exact place.
    near: bool,
    /// As `right`, with every second mark, or with one more between two marks.
    half: bool,
    /// The place in the bar at the mark, 0 if none is known.
    place: u8,
}

fn judge(h: &Heard) -> Vec<Judged> {
    let times: Vec<f64> = h.truth.iter().map(|t| t.0).collect();
    let mut double: Vec<f64> = times.windows(2).flat_map(|w| [w[0], (w[0] + w[1]) / 2.0]).collect();
    double.extend(times.last());
    let every_second = |from: usize| times.iter().skip(from).step_by(2).copied().collect::<Vec<_>>();
    let others: Vec<Vec<bool>> = [double, every_second(0), every_second(1)].iter().map(|marks| right(&h.beats, marks, 0.04)).collect();
    let near = right(&h.beats, &times, 0.07);
    right(&h.beats, &times, 0.04).into_iter().enumerate().map(|(i, right)| {
        Judged { right, near: near[i], half: others.iter().any(|o| o[i]), place: nearest(&h.truth, h.beats[i].time).1 }
    }).collect()
}

fn right(beats: &[Beat], marks: &[f64], reach: f64) -> Vec<bool> {
    let at: Vec<(usize, bool)> = beats.iter().map(|b| {
        let near = marks.iter().enumerate().map(|(n, m)| (n, (m - b.time).abs())).min_by(|a, b| a.1.total_cmp(&b.1));
        near.map_or((0, false), |(n, away)| (n, away <= reach))
    }).collect();
    (0..beats.len()).map(|i| {
        let next = |j: usize| at.get(j).is_none_or(|other| other.0.abs_diff(at[i].0) == 1);
        at[i].1 && next(i.wrapping_sub(1)) && next(i + 1)
    }).collect()
}

fn nearest(truth: &[(f64, u8)], time: f64) -> (f64, u8) {
    truth.iter().copied().min_by(|a, b| (a.0 - time).abs().total_cmp(&(b.0 - time).abs())).unwrap_or((f64::INFINITY, 0))
}

/// Each mark is met by one beat at most.
fn f_measure(h: &Heard, reach: f64) -> f64 {
    let (mut hits, mut next) = (0, 0);
    for beat in &h.beats {
        while next < h.truth.len() && h.truth[next].0 < beat.time - reach { next += 1; }
        if next < h.truth.len() && h.truth[next].0 <= beat.time + reach { hits += 1; next += 1; }
    }
    2.0 * f64::from(hits) / (h.beats.len() + h.truth.len()) as f64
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

fn read_beats(text: &str) -> Result<Vec<(f64, u8)>, Failure> {
    text.lines().filter(|l| !l.trim().is_empty()).map(|line| -> Result<(f64, u8), Failure> {
        let mut words = line.split_whitespace();
        let time = words.next().unwrap_or_default().parse()?;
        Ok((time, words.next().and_then(|w| w.parse().ok()).unwrap_or(0)))
    }).collect()
}

/// The marked bars from the first part on; none when no part is marked.
fn read_bars(text: &str) -> Vec<Bar> {
    let mut into = None;
    text.lines().filter_map(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.get(1) != Some(&"1") { return None; }
        into = if words.get(2) == Some(&"part") { Some(0) } else { into.map(|n: usize| n + 1) };
        Some(Bar { time: words[0].parse().ok()?, into: into? })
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
                format = Some((if short(0)? == 0xFFFE { 1 } else { short(0)? }, short(2)?, u32::from_le_bytes(body.get(4..8)?.try_into().ok()?), short(14)?));
            }
            b"data" => {
                let (kind, channels, rate, bits) = format?;
                let samples: Vec<f32> = match (kind, bits) {
                    (1, 16) => body.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0).collect(),
                    (1, 24) => body.as_chunks::<3>().0.iter().map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) as f64 / 2_147_483_648.0) as f32).collect(),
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
