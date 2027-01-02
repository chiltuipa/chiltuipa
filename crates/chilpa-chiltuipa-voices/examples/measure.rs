//! How often what is found is right, against marks:
//! `cargo run --release -p chilpa-chiltuipa-voices --example measure -- MODEL.pt FOLDER...`
//! A folder holds `NAME.wav` (16 bit) and beside it `NAME.txt` with a line `FROM TO` in seconds for each voice.
//! `NAME.lines`, where there is one, has a line `FROM TO` for each line of the lyrics; the voices are its words then. A name `Jazz-something` is
//! also counted under Jazz.
mod common;
use chilpa_chiltuipa_voices::{Curve, Found, Line, Shift, Sound, Word, STEP};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

type Times = Vec<(f64, f64)>;

struct Song {
    group: Option<String>,
    marks: Times,
    lines: Times,
    curve: Curve,
}

fn times(path: &Path) -> Times {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().filter_map(|l| { let mut n = l.split_whitespace().map(str::parse::<f64>); Some((n.next()?.ok()?, n.next()?.ok()?)) }).collect()
}

/// For each step whether a voice is there.
fn steps(times: &Times, count: usize) -> Vec<bool> {
    let mut steps = vec![false; count];
    for (from, to) in times {
        let at = |s: f64| ((s / STEP).round() as usize).min(count);
        steps[at(*from)..at(*to).max(at(*from))].fill(true);
    }
    steps
}

/// The pauses of at least 0.4 s between two voices.
fn pauses(sung: &[bool]) -> Times {
    let (mut pauses, mut from) = (Vec::new(), None);
    for (n, pair) in sung.windows(2).enumerate() {
        let now = (n + 1) as f64 * STEP;
        if pair == [true, false] { from = Some(now); }
        if pair == [false, true] { pauses.extend(from.take().filter(|f| now - f >= 0.399).map(|f| (f, now))); }
    }
    pauses
}

#[derive(Default)]
struct Sums {
    songs: usize,
    /// Steps: all, right, with a voice, of these found.
    steps: [usize; 4],
    pauses: usize,
    ends: Vec<f64>,
    begins: Vec<f64>,
    /// Certainty and whether it was right.
    places: Vec<(f64, bool)>,
    voices: Vec<(f64, bool)>,
    best: Vec<bool>,
}

impl Sums {
    fn add(&mut self, song: &Song, found: &Found) {
        let count = song.curve.values().len();
        let truth = steps(&song.marks, count);
        let said = steps(&found.voices.iter().map(|v| (v.from, v.to)).collect(), count);
        self.songs += 1;
        for (t, s) in truth.iter().zip(&said) { for (sum, yes) in self.steps.iter_mut().zip([true, t == s, *t, *t && *s]) { *sum += usize::from(yes); } }
        let free = |time: f64| { let at = (time / STEP) as usize; truth[at.saturating_sub(5)..(at + 5).min(count)].iter().all(|t| !t) };
        self.places.extend(found.places.iter().map(|p| (p.certainty, free(p.time))));
        self.voices.extend(found.voices.iter().map(|v| {
            let part = &truth[(v.from / STEP) as usize..((v.to / STEP) as usize).min(count)];
            (v.certainty, part.iter().filter(|t| **t).count() * 2 > part.len())
        }));
        // For each 45 s the place that would be taken.
        for piece in 0..(count as f64 * STEP / 45.0) as usize {
            self.best.extend(found.places.iter().find(|p| (p.time / 45.0) as usize == piece).map(|p| free(p.time)));
        }
        let truth = pauses(&truth);
        self.pauses += truth.len();
        for (from, to) in truth {
            let Some(p) = found.places.iter().find(|p| p.to.min(to) - p.from.max(from) > (to - from) / 2.0) else { continue };
            self.ends.push(p.from - from);
            self.begins.push(p.to - to);
        }
    }

    fn print(&self, name: &str) {
        let part = |a: usize, b: usize| if b == 0 { "  - ".into() } else { format!("{:4.1}", 100.0 * a as f64 / b as f64) };
        let near = |errors: &[f64]| {
            let mut sorted = errors.to_vec();
            sorted.sort_by(f64::total_cmp);
            let within = |most: f64| part(errors.iter().filter(|e| e.abs() <= most + 1e-9).count(), errors.len());
            format!("{} / {} / {} ({:+.2})", within(0.1), within(0.2), within(0.3), sorted.get(sorted.len() / 2).copied().unwrap_or(0.0))
        };
        let right = |all: &[bool]| part(all.iter().filter(|r| **r).count(), all.len());
        println!("\n{name}: {} songs, {:.0} min", self.songs, self.steps[0] as f64 * STEP / 60.0);
        println!("  moments right {} %, of the voice found {} %, of the rest left free {} %", part(self.steps[1], self.steps[0]), part(self.steps[3], self.steps[2]), part(self.steps[0] - self.steps[2] - (self.steps[0] - self.steps[1] - (self.steps[2] - self.steps[3])), self.steps[0] - self.steps[2]));
        println!("  pauses of 0.4 s and more: {}, found {} %", self.pauses, part(self.ends.len(), self.pauses));
        println!("  within 0.1 / 0.2 / 0.3 s: lines end {}, begin {}", near(&self.ends), near(&self.begins));
        println!("  the best place in each 45 s was free: {} % of {}", right(&self.best), self.best.len());
        for (what, list) in [("places", &self.places), ("lines", &self.voices)] {
            let levels: Vec<String> = [0.0, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95]
                .iter()
                .zip([0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95, 1.1])
                .map(|(least, most)| (least, list.iter().filter(|p| (*least..most).contains(&p.0)).map(|p| p.1).collect::<Vec<bool>>()))
                .filter(|l| !l.1.is_empty())
                .map(|(least, all)| format!("{least}: {} of {}", right(&all), all.len()))
                .collect();
            println!("  {what} right by certainty: {}", levels.join(", "));
        }
    }
}

/// Lyrics as they often come: all lines late or early by the same time, each a little beside its place.
fn moved(lines: &Times, by: f64) -> Vec<Line> {
    lines.iter().enumerate().map(|(n, l)| Line { from: l.0 + by + 0.12 * ((n * 7) as f64).sin(), ..Line::default() }).collect()
}

/// The same with the words of each line, as unsteady as their line.
fn worded(song: &Song, by: f64, ends: bool) -> Vec<Line> {
    let mut lines = moved(&song.lines, by);
    for (line, (from, to)) in lines.iter_mut().zip(&song.lines) {
        let off = line.from - from;
        let inside = song.marks.iter().filter(|w| (from - 0.01..to - 0.01).contains(&w.0));
        line.words = inside.map(|w| Word { from: w.0 + off, to: ends.then_some(w.1 + off) }).collect();
    }
    lines
}

fn main() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let model = common::model(&arguments.next().ok_or("measure MODEL.pt FOLDER...")?)?;
    for folder in arguments {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&folder).map_err(|e| format!("{folder}: {e}"))?.flatten().map(|f| f.path()).collect();
        files.retain(|f| f.extension().is_some_and(|e| e == "wav"));
        files.sort();
        let (next, songs) = (AtomicUsize::new(0), Mutex::new(BTreeMap::new()));
        std::thread::scope(|threads| {
            for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
                threads.spawn(|| {
                    while let Some((n, file)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|n| Some((n, files.get(n)?))) {
                        let heard = common::wav(file).and_then(|w| model.listen(Sound { samples: &w.samples, channels: w.channels, rate: w.rate }).map_err(|e| e.to_string()));
                        let Ok(curve) = heard.inspect_err(|e| eprintln!("{e}")) else { continue };
                        let name = file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let group = name.rsplit_once('-').map(|g| g.0.split('-').next().unwrap_or_default().to_owned());
                        let song = Song { group, marks: times(&file.with_extension("txt")), lines: times(&file.with_extension("lines")), curve };
                        if let Ok(mut songs) = songs.lock() { songs.insert(n, song); }
                    }
                });
            }
        });
        let songs = songs.into_inner().unwrap_or_default();
        let (mut all, mut groups, mut lyrics) = (Sums::default(), BTreeMap::<&str, Sums>::new(), [(); 3].map(|()| Sums::default()));
        let (mut shifts, mut false_ones) = (Vec::<(Shift, f64)>::new(), Vec::new());
        for (n, song) in &songs {
            let found = song.curve.look();
            all.add(song, &found);
            if let Some(group) = &song.group { groups.entry(group).or_default().add(song, &found); }
            if song.lines.is_empty() { continue; }
            for (k, by) in [-2.7, 0.0, 1.3, 3.9].into_iter().enumerate() {
                let (found, shift) = song.curve.with_lyrics(&moved(&song.lines, by));
                if k == n % 4 {
                    lyrics[0].add(song, &found);
                    lyrics[1].add(song, &song.curve.with_lyrics(&worded(song, by, false)).0);
                    lyrics[2].add(song, &song.curve.with_lyrics(&worded(song, by, true)).0);
                }
                shifts.extend(shift.map(|s| (s, by)));
            }
            // The lyrics of the next song.
            if let Some(other) = songs.range(n + 1..).map(|s| &s.1.lines).find(|l| !l.is_empty()) { false_ones.extend(song.curve.shift(&moved(other, 0.0))); }
        }
        all.print(&folder);
        for (name, sums) in &groups { sums.print(name); }
        if shifts.is_empty() { continue; }
        for (sums, what) in lyrics.iter().zip(["lines alone", "where words begin", "where words begin and end"]) {
            sums.print(&format!("the same songs with their lyrics, {what}, shifted by -2.7 to 3.9 s and unsteady by 0.12 s"));
        }
        for (least, most) in [(0.0, 0.7), (0.7, 0.8), (0.8, 0.9), (0.9, 0.95), (0.95, 1.1)] {
            let these: Vec<f64> = shifts.iter().filter(|s| (least..most).contains(&s.0.certainty)).map(|s| (s.0.seconds - s.1).abs()).collect();
            let wrong = false_ones.iter().filter(|s| (least..most).contains(&s.certainty)).count();
            println!("  shift, certainty from {least}: {} of {} within 0.2 s; lyrics of another song {wrong} times", these.iter().filter(|e| **e <= 0.2).count(), these.len());
        }
    }
    Ok(())
}
