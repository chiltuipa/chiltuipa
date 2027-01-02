//! The clips of a blind test: for each two neighbours of a list of songs the change DJ mode makes, and a plain
//! crossfade of the same two songs.
//!
//! The names are those `chiltuipa-dj-judge` reads: `01.ours.wav` and `01.plain.wav` for its page, `01.old.wav` and
//! `01.new.wav`, the parts of the records the clips are made of, for its `limits`. What is in a pair stands in
//! `pairs.txt` and not on the screen, as whoever makes the clips may be a listener too.
use crate::convert::plan_songs;
use crate::error::{sanitize_terminal_text, Error, Result};
use crate::look::{look_file, LookOptions};
use crate::pace::{change_seconds, entering};
use crate::render::{prepare_sheet_files, render_sheet_files, DeckReader, RenderOptions};
use crate::source::FileSource;
use crate::wav::{SampleOut, StreamSink, WavSink};
use chilpa_chiltuipa_dj::{Change, Enter, Kind, Leave, MixSheet, Point, Song, SongNotes};
use core::f64::consts::FRAC_PI_2;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// What is heard of a song before the change and after it, in seconds.
const AROUND: f64 = 10.0;
/// So much of each song has to be heard alone, or there is nothing to judge the change against.
const ALONE_LEAST: f64 = 5.0;
/// The length of the plain crossfade, in seconds.
const CROSSFADE: f64 = 10.0;
/// Its gains are straight lines between so many points, which is within 0.01 dB of equal power.
const STEPS: u32 = 32;
/// The parts of the records go this much further than the clips, in seconds.
const MARGIN: f64 = 1.0;
const CHANNELS: usize = 2;

/// What was made.
#[derive(Debug)]
pub struct Pairs {
    /// The names of the pairs: `01`, `02` and so on, by the place of the first song in the list.
    pub made: Vec<String>,
    /// The pairs that could not be made, and why. Nothing of them is in the folder.
    pub left_out: Vec<(String, Error)>,
}

/// Plans the songs as one set and writes the four files for each change into `folder`, which is made when it is
/// missing and has to be empty otherwise.
pub fn make(files: &[String], folder: &Path, look: &LookOptions<'_>) -> Result<Pairs> {
    if files.len() < 2 { return Err(Error::Args("pairs needs two songs or more".to_string())); }
    let io = |e: std::io::Error| Error::Io(format!("{}: {e}", folder.display()));
    fs::create_dir_all(folder).map_err(io)?;
    if fs::read_dir(folder).map_err(io)?.next().is_some() {
        return Err(Error::Args(format!("'{}' is not empty; name a new folder", folder.display())));
    }
    let songs = files.iter().map(|f| Ok((f.clone(), look_file(Path::new(f), look)?))).collect::<Result<Vec<_>>>()?;
    let sheet = plan_songs(&songs, false)?;
    let (mut pairs, mut list) = (Pairs { made: Vec::new(), left_out: Vec::new() }, String::new());
    for (n, change) in sheet.changes.iter().enumerate() {
        let name = format!("{:02}", n + 1);
        let mut written = Vec::new();
        match pair(&sheet.songs[n..n + 2], [&songs[n].1, &songs[n + 1].1], change, &folder.join(&name), &mut written) {
            Ok(()) => {
                let words = [&files[n], &files[n + 1], &format!("{:?}", change.kind), &change.reason].map(|w| sanitize_terminal_text(w));
                let _ = writeln!(list, "{name}\t{}", words.join("\t"));
                pairs.made.push(name);
            }
            Err(e) => {
                for file in written { let _ = fs::remove_file(file); }
                pairs.left_out.push((name, e));
            }
        }
    }
    if !pairs.made.is_empty() {
        fs::File::create_new(folder.join("pairs.txt")).and_then(|mut file| file.write_all(list.as_bytes())).map_err(io)?;
    }
    Ok(pairs)
}

/// The crossfade a player without a DJ makes: the last seconds of the old song over the first ones of the new song.
/// Silence at the end of the one and the beginning of the other is left out, so the plain clip is not worse than it
/// has to be.
fn plain(old: &SongNotes, new: &SongNotes) -> Change {
    let length = old.duration.unwrap_or(0.0);
    let end = old.marks.last_sound.map_or(length, |m| m.time.min(length));
    let gain = |of: fn(f64) -> f64| -> Vec<Point> {
        (0..=STEPS).map(|n| f64::from(n) / f64::from(STEPS))
            .map(|way| Point { at: way * CROSSFADE, value: of(way * FRAC_PI_2).clamp(0.0, 1.0) }).collect()
    };
    Change {
        kind: Kind::Fade,
        reason: "A plain crossfade.".to_string(),
        leave: Leave { begin: (end - CROSSFADE).max(0.0), end, gain: gain(f64::cos), music: Vec::new(), speed: Vec::new() },
        enter: Enter {
            after: 0.0, from: new.marks.first_sound.map_or(0.0, |m| m.time), gain: gain(f64::sin), music: Vec::new(), speed: Vec::new(),
        },
        bass: None,
        repeats: Vec::new(),
    }
}

/// One clip: its change, and from when to when it is heard in the stream of the two songs.
struct Clip<'a> {
    change: &'a Change,
    from: f64,
    to: f64,
    /// The place in the new song at the end of the clip.
    new_to: f64,
}

impl Clip<'_> {
    fn of<'a>(change: &'a Change, new: &SongNotes) -> Result<Clip<'a>> {
        let over = change_seconds(None, change)?;
        let speeds = entering(change)?;
        let place = |alone: f64| change.enter.from + speeds.song_at(over + alone - change.enter.after);
        if change.leave.begin < ALONE_LEAST || new.duration.is_some_and(|d| place(ALONE_LEAST) > d) {
            return Err(Error::Args(format!("a song is too short: {ALONE_LEAST} s of each have to be heard alone")));
        }
        let begin = change.leave.begin;
        Ok(Clip { change, from: (begin - AROUND).max(0.0), to: begin + over + AROUND, new_to: place(AROUND) })
    }
}

/// Writes the four files of a pair; `written` gets each one that was begun.
fn pair(songs: &[Song], notes: [&SongNotes; 2], ours: &Change, name: &Path, written: &mut Vec<PathBuf>) -> Result<()> {
    let plain = plain(notes[0], notes[1]);
    let clips = [(Clip::of(ours, notes[1])?, "ours"), (Clip::of(&plain, notes[1])?, "plain")];
    let sheet = |change: &Change| MixSheet::new(songs.to_vec(), vec![change.clone()]);
    let options = RenderOptions { rate: None, channels: Some(CHANNELS), base_dir: None };
    let (_, rate, _) = prepare_sheet_files(&sheet(ours), &options)?;
    let mut file = |which: &str| -> Result<WavSink> {
        let mut path = name.as_os_str().to_owned();
        path.push(format!(".{which}.wav"));
        let sink = WavSink::create_new(Path::new(&path), rate, CHANNELS, SampleOut::I16)?;
        written.push(path.into());
        Ok(sink)
    };
    for (clip, which) in &clips {
        let sink = Window { to: Box::new(file(which)?), skip: samples(clip.from, rate), left: samples(clip.to - clip.from, rate) };
        let report = render_sheet_files(&sheet(clip.change), &options, Box::new(sink))?;
        if report.changes.iter().any(|c| c.fallback_early) { return Err(Error::Decode("a song ended before its change".to_string())); }
    }
    let [(a, _), (b, _)] = &clips;
    let (old, new) = (&songs[0].file, &songs[1].file);
    let entered = a.change.enter.from.min(b.change.enter.from);
    record(old, a.from.min(b.from) - MARGIN, a.change.leave.end.max(b.change.leave.end) + MARGIN, rate, file("old")?)?;
    record(new, entered - MARGIN, a.new_to.max(b.new_to) + MARGIN, rate, file("new")?)
}

/// A piece of a song as it is on the record.
fn record(song: &str, from: f64, to: f64, rate: u32, mut sink: WavSink) -> Result<()> {
    let mut deck = DeckReader::new(Box::new(FileSource::open(Path::new(song))?), rate, CHANNELS);
    let frame = |seconds: f64| (seconds.max(0.0) * f64::from(rate)).round() as u64;
    deck.skip_to(frame(from));
    let mut left = frame(to).saturating_sub(deck.pos_frames());
    let mut block = vec![0.0; 4096 * CHANNELS];
    while left > 0 {
        let got = deck.pull_frames(&mut block[..left.min(4096) as usize * CHANNELS]);
        if got == 0 { break; }
        sink.write_samples(&block[..got * CHANNELS])?;
        left -= got as u64;
    }
    if let Some(why) = deck.failed() { return Err(Error::Decode(why.to_string())); }
    Box::new(sink).finish()
}

fn samples(seconds: f64, rate: u32) -> usize { (seconds * f64::from(rate)).round() as usize * CHANNELS }

/// Lets only a piece of the stream through.
struct Window {
    to: Box<dyn StreamSink>,
    skip: usize,
    left: usize,
}

impl StreamSink for Window {
    fn write_samples(&mut self, samples: &[f64]) -> Result<()> {
        let from = self.skip.min(samples.len());
        self.skip -= from;
        let count = self.left.min(samples.len() - from);
        self.left -= count;
        if count == 0 { return Ok(()); }
        self.to.write_samples(&samples[from..from + count])
    }

    fn finish(self: Box<Self>) -> Result<()> { self.to.finish() }
}
