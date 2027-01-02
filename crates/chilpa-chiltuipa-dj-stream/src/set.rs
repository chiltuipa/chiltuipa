//! Makes a DJ set song by song, as files that a player with a queue plays one behind the other.
//!
//! For each song there are two files. The first has the change out of the song before it and the song itself, up to the
//! place where the change into the next one begins. The second, the tail, has what is left of it. Behind the first
//! file the player puts the next song's first file, or the tail when there is none: both go on with the very next
//! sample, so there is no gap either way, and a set that cannot go on ends as the song itself does.
//!
//! Nothing here has a clock, a thread or a player. One song is decoded at a time, in a stream, so the memory does not
//! grow with its length.
use crate::convert::{notes_to_plan, sheet_from_plan};
use crate::echo::JOINT_MS;
use crate::error::{Error, Result};
use crate::look::{look_source, LookOptions};
use crate::pace::entering;
use crate::render::{render_sheet_with_sources, DeckReader, RenderOptions};
use crate::source::{AudioFormat, AudioSource, FileSource, ReadState};
use crate::wav::{SampleOut, StreamSink, WavSink};
pub use chilpa_chiltuipa_beats::{Model as BeatsModel, THREAD as BEATS_THREAD};
pub use chilpa_chiltuipa_dj::Kind;
use chilpa_chiltuipa_dj::{Change, MixSheet, Song, SongNotes};
use chilpa_chiltuipa_dj_plan as plan;
pub use chilpa_chiltuipa_dj_plan::Reason;
use chilpa_chiltuipa_tempo::Speeds;
pub use chilpa_chiltuipa_voices::Model as VoicesModel;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A longer song is a mix, a concert or a book: it is played as it is. In seconds.
pub const LONGEST_SONG: f64 = 20.0 * 60.0;
/// What is left of a song behind the change is not worth a file when it is shorter than this, in seconds.
const SHORTEST_TAIL: f64 = 0.25;
/// A beat is counted for the tempo when it is at least this certain.
const SURE: f64 = 0.6;
/// From so many sure beats on a song has a tempo.
const BEATS_LEAST: usize = 8;
/// The set is not made softer than this because it began with a soft song, in LUFS.
const SOFTEST: f64 = -20.0;
/// A change that shall come later begins at least this much later, in seconds.
const LATER: f64 = 8.0;
const CHANNELS: usize = 2;
const TOO_LONG: &str = "the song is longer than 20 minutes";

/// One song of the queue, as the player knows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    /// The caller's name for this place in the queue.
    pub id: u64,
    pub file: PathBuf,
    /// The album and the place on it, when they are known.
    pub album: Option<(u64, u32)>,
    pub title: String,
    pub artist: String,
    pub album_title: String,
}

impl Entry {
    /// The next song of the same album.
    pub fn leads_to(&self, next: &Entry) -> bool {
        matches!((self.album, next.album), (Some(a), Some(b)) if a.0 == b.0 && a.1.checked_add(1) == Some(b.1))
    }
}

/// How the files are written. The same as the sound that plays when the set begins, so that a player can go on without
/// opening its output again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound {
    pub rate: u32,
    pub sample: SampleOut,
}

/// One written file, and which place of the song is heard at which second of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub file: PathBuf,
    pub seconds: f64,
    /// The second of the file at which the song comes in.
    lead: f64,
    /// The place in the song that is heard then.
    from: f64,
    /// How fast the song is played from there on; `None` when it has its own speed all the time. Where it has that again
    /// the place is told up to about 35 ms off: the stretch ends where it is heard least.
    speeds: Option<Speeds>,
}

impl Part {
    /// A file that is a song and nothing else.
    pub fn whole(file: PathBuf, seconds: f64) -> Part { Part { file, seconds, lead: 0.0, from: 0.0, speeds: None } }

    /// The place in the song at this second of the file.
    pub fn place(&self, second: f64) -> f64 {
        let heard = (second - self.lead).max(0.0);
        self.from + self.speeds.as_ref().map_or(heard, |speeds| speeds.song_at(heard))
    }

    /// The second of the file for a place in the song, or `None` when it is not in this file.
    pub fn second(&self, place: f64) -> Option<f64> {
        let passed = place - self.from;
        // Before its first sound there is nothing of the song that could be faster.
        let second = self.lead + self.speeds.as_ref().filter(|_| passed > 0.0).map_or(passed, |speeds| speeds.heard_at(passed));
        (place >= 0.0 && second < self.seconds).then_some(second.max(0.0))
    }
}

/// The change a file begins with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    /// The place in the song before that is heard at the first second of the file.
    pub place: f64,
    /// The seconds of the file at which the change begins and at which it is over. Until it begins only the song before is
    /// heard.
    pub begin: f64,
    pub end: f64,
    pub why: Reason,
}

/// The song that is heard, when the change out of it is planned once more.
#[derive(Debug, Clone, PartialEq)]
pub struct Playing {
    pub entry: Entry,
    /// What it is played at ([`Made::gain`]; 1 for a file that is not of a set).
    pub gain: f64,
    /// The first frame of it that may be in the next song's file, in the rate of the set. Where the file that plays ends
    /// ([`Made::cut`]), or for [`Wish::Now`] any place before that.
    pub from: u64,
}

/// What the listener wants of a change that is planned once more.
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    /// The next song as soon as it can be.
    Now,
    /// Later than at this place of the song that is heard.
    Later(f64),
    /// Some change that is none of these kinds.
    Other(Vec<Kind>),
}

/// A song that is ready to be played.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub id: u64,
    pub song: Part,
    /// What follows when the next song is not ready. `None`: the first file has the song to its end.
    pub tail: Option<Part>,
    /// The change into this song; `None` for the first one, which follows without one.
    pub kind: Option<Kind>,
    /// Where that change is in the file, and why it was chosen.
    pub opening: Option<Opening>,
    /// What the song is played at, a factor.
    pub gain: f64,
    /// The frame of the song at which its first file ends, when it does not have all of it.
    pub cut: Option<u64>,
    /// The length of the song itself, in seconds.
    pub length: f64,
    /// The loudness of the set it was made for, in LUFS.
    pub loudness: f64,
}

/// The files that are being written. They go again when that does not come to its end.
#[derive(Default)]
struct Unfinished(Vec<PathBuf>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        for file in &self.0 { let _ = std::fs::remove_file(file); }
    }
}

/// The models that are there. Without them the changes are plain.
#[derive(Default)]
pub struct Models {
    pub beats: Option<BeatsModel>,
    pub voices: Option<VoicesModel>,
}

/// The change into the song that is made next.
struct Incoming {
    old: PathBuf,
    old_gain: f64,
    /// The first frame of the old song that is in the new song's file.
    cut: u64,
    change: Change,
}

struct Current {
    entry: Entry,
    gain: f64,
    length: f64,
    desk: plan::Desk,
    incoming: Option<Incoming>,
}

/// Looks at songs, chooses the next one and writes the files.
pub struct SetMaker {
    dir: PathBuf,
    sound: Sound,
    /// The loudness of the song the set began with.
    reference: f64,
    models: Models,
    stop: Arc<AtomicBool>,
    /// What was found out about the songs of the queue; the error is kept too, so nothing is tried twice.
    known: HashMap<PathBuf, std::result::Result<Arc<SongNotes>, Error>>,
    current: Option<Current>,
    /// Why the change into the current song was chosen.
    why: Reason,
    written: u64,
}

impl SetMaker {
    /// The files are written into `dir`, which has to be there and is for this maker alone: it counts its files from one,
    /// and does not write over any. When `stop` is set, a call that is under way returns an
    /// error soon.
    pub fn new(dir: PathBuf, sound: Sound, models: Models, stop: Arc<AtomicBool>) -> SetMaker {
        SetMaker { dir, sound, reference: plan::LOUDNESS, models, stop, known: HashMap::new(), current: None, why: Reason::NothingKnown, written: 0 }
    }

    /// The files written from now on are like this: the song the set goes on behind may have another rate.
    pub fn sounds_like(&mut self, sound: Sound) { self.sound = sound; }

    /// The set begins behind this song: the others are made as loud as it is, never louder than they are.
    pub fn as_loud_as(&mut self, file: &Path) {
        if let Some(loud) = self.look(file).ok().and_then(|notes| notes.loudness) { self.reference = loud.max(SOFTEST); }
    }

    /// The set goes on with the loudness another maker gave it ([`Made::loudness`]).
    pub fn goes_on_as_loud_as(&mut self, loudness: f64) { self.reference = loudness; }

    /// What is known about a song, which is looked at when it was not yet.
    pub fn look(&mut self, file: &Path) -> Result<Arc<SongNotes>> {
        if let Some(known) = self.known.get(file) { return known.clone(); }
        let found = self.look_at(file).map(Arc::new);
        // A look that was stopped found nothing out about the song.
        self.go_on()?;
        self.known.insert(file.to_path_buf(), found.clone());
        found
    }

    pub fn is_known(&self, file: &Path) -> bool { self.known.contains_key(file) }

    /// Forgets the songs that are not in the queue any more.
    pub fn keep_only(&mut self, files: &[&Path]) { self.known.retain(|file, _| files.contains(&file.as_path())); }

    fn look_at(&self, file: &Path) -> Result<SongNotes> {
        self.look_through(Box::new(FileSource::open(file)?))
    }

    fn look_through(&self, source: Box<dyn AudioSource>) -> Result<SongNotes> {
        if source.total_duration_seconds().is_some_and(|s| s > LONGEST_SONG) { return Err(Error::Format(TOO_LONG.to_string())); }
        let left = (LONGEST_SONG * f64::from(source.format().rate)) as u64;
        let mut source = LookSource { source, left, stop: self.stop.clone() };
        let options = LookOptions { beats: true, beats_model: self.models.beats.as_ref(), voices_model: self.models.voices.as_ref() };
        let notes = look_source(&mut source, &options)?;
        match notes.duration {
            Some(s) if s > 0.0 => Ok(notes),
            _ => Err(Error::Decode("the song has no sound".to_string())),
        }
    }

    /// Which of these songs should follow `before`: the one with the nearest tempo among those already looked at. The
    /// next song of the same album always follows, and a song that stands before its album's next one goes first.
    pub fn choose(&self, before: &Entry, next: &[Entry]) -> usize {
        let Some(front) = next.first() else { return 0 };
        if before.leads_to(front) { return 0; }
        // A song that cannot be mixed stays where the listener put it.
        let Some(Ok(_)) = self.known.get(&front.file) else { return 0 };
        let tempo = |entry: &Entry| match self.known.get(&entry.file) {
            Some(Ok(notes)) => tempo(notes),
            _ => None,
        };
        let Some(now) = tempo(before) else { return 0 };
        let mut best: Option<(usize, f64)> = None;
        for (n, entry) in next.iter().enumerate() {
            // Not out of the middle of an album.
            if next.iter().take(n).any(|earlier| same_album(earlier, entry)) { continue; }
            let Some(step) = tempo(entry).map(|t| tempo_step(now, t)) else { continue };
            if best.is_none_or(|(_, least)| step < least - 1e-9) { best = Some((n, step)); }
        }
        best.map_or(0, |(n, _)| n)
    }

    /// The set goes on with this song, which follows the one before it without a change.
    pub fn begin(&mut self, entry: Entry) -> Result<()> {
        self.current = None;
        let notes = self.look(&entry.file)?;
        let length = notes.duration.unwrap_or(0.0);
        let gain = self.gain(&notes);
        let desk = plan::Desk::new(planned(&entry, &notes), []);
        self.current = Some(Current { entry, gain, length, desk, incoming: None });
        Ok(())
    }

    /// Plans the change out of the song that is heard into `next` once more, as the listener wants it. `next` is the
    /// current song then, and [`make`](SetMaker::make) writes its file, which begins with the frame `playing.from`, or for
    /// [`Wish::Now`] with the one where the change begins. False when there is no such change; then nothing is different.
    pub fn begin_again(&mut self, playing: &Playing, next: Entry, wish: &Wish) -> Result<bool> {
        let (old, new) = (self.look(&playing.entry.file)?, self.look(&next.file)?);
        let rate = f64::from(self.sound.rate);
        let from = playing.from as f64 / rate;
        let mut desk = plan::Desk::new(planned(&playing.entry, &old), [planned(&next, &new)]);
        let length = desk.playing().length;
        desk.jumped(match wish {
            Wish::Now => from,
            Wish::Later(than) => than + LATER,
            // The file is written long before it is heard, so a change may begin where the file that plays ends.
            Wish::Other(_) => from - plan::PREPARE - 1.0,
        });
        if *wish == Wish::Now && !desk.skip() { return Ok(false); }
        let mut found = None;
        for _ in 0..=plan::TRIES {
            let Some(ready) = desk.ready() else { break };
            let change = as_planned(ready.change.clone(), length)?;
            let unwanted = matches!(wish, Wish::Other(kinds) if kinds.contains(&change.kind));
            // The place was rounded to a frame.
            let too_early = first_needed(&change) < from - 1.0 / rate;
            let fault = match (unwanted, too_early) {
                (true, _) => plan::Fault::Unwanted,
                (_, true) => plan::Fault::TailCut,
                _ => {
                    found = Some((change, ready.why));
                    break;
                }
            };
            if !desk.refuse(fault) { break; }
        }
        let Some((change, why)) = found else { return Ok(false) };
        if matches!(wish, Wish::Later(than) if change.leave.begin < than + LATER / 2.0) { return Ok(false); }

        let gain = if playing.entry.leads_to(&next) { playing.gain } else { self.gain(&new) };
        let cut = if *wish == Wish::Now { (first_needed(&change) * rate).round() as u64 } else { playing.from };
        desk.changed(change.enter.from);
        let incoming = Some(Incoming { old: playing.entry.file.clone(), old_gain: playing.gain, cut, change });
        self.current = Some(Current { entry: next, gain, length: new.duration.unwrap_or(0.0), desk, incoming });
        self.why = why;
        Ok(true)
    }

    /// The song that is made next.
    pub fn current(&self) -> Option<&Entry> { self.current.as_ref().map(|c| &c.entry) }

    /// Writes the files of the current song, which the change into `next` leaves. `next` is the current song then; with
    /// none the song is written to its end, and the set has to [`begin`](SetMaker::begin) again. After an error there is no
    /// new file.
    pub fn make(&mut self, next: Option<Entry>) -> Result<Made> {
        let next = match next {
            Some(entry) => {
                let notes = self.look(&entry.file)?;
                Some((entry, notes))
            }
            None => None,
        };
        // Taken out: after an error nobody knows what is on the disc, so the set begins again.
        let Some(mut current) = self.current.take() else { return Err(Error::NoSongs) };
        let rate = f64::from(self.sound.rate);
        let leaving = match &next {
            Some((entry, notes)) => Some(leave(&mut current.desk, planned(entry, notes))?),
            None => None,
        };
        let cut = leaving.as_ref().map(|change| (first_needed(change) * rate).round() as u64);
        let next_why = current.desk.ready().map_or(Reason::NothingKnown, |ready| ready.why);

        self.written += 1;
        let (song_file, tail_file) = (self.dir.join(format!("{}-song.wav", self.written)), self.dir.join(format!("{}-tail.wav", self.written)));
        let mut files = Unfinished::default();
        let song = self.write_song(&current, cut, song_file, &mut files)?;
        let tail = match cut {
            Some(cut) if current.length - cut as f64 / rate >= SHORTEST_TAIL => {
                let source = self.part(&current.entry.file, cut, None)?;
                let frames = self.write_plain(source, current.gain, &current.entry, &tail_file, &mut files)?;
                Some(Part { file: tail_file, seconds: frames as f64 / rate, lead: 0.0, from: cut as f64 / rate, speeds: None })
            }
            _ => None,
        };
        files.0.clear();
        let kind = current.incoming.as_ref().map(|i| i.change.kind);
        let opening = current.incoming.as_ref().map(|incoming| opening(&incoming.change, incoming.cut as f64 / rate, self.why));
        let made = Made { id: current.entry.id, song, tail, kind, opening, gain: current.gain, cut, length: current.length, loudness: self.reference };

        if let (Some((entry, notes)), Some(change), Some(cut)) = (next, leaving, cut) {
            // Songs that follow each other on an album keep their loudness, as on the record.
            let gain = if current.entry.leads_to(&entry) { current.gain } else { self.gain(&notes) };
            let length = notes.duration.unwrap_or(0.0);
            let mut desk = current.desk;
            desk.changed(change.enter.from);
            let incoming = Some(Incoming { old: current.entry.file, old_gain: current.gain, cut, change });
            self.current = Some(Current { entry, gain, length, desk, incoming });
            self.why = next_why;
        }
        Ok(made)
    }

    fn gain(&self, notes: &SongNotes) -> f64 {
        let loud = notes.loudness.filter(|l| (-70.0..=10.0).contains(l)).unwrap_or(self.reference);
        10f64.powf((self.reference - loud) / 20.0).min(1.0)
    }

    fn go_on(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) { return Err(Error::Io("stopped".to_string())); }
        Ok(())
    }

    fn part(&self, file: &Path, from: u64, until: Option<u64>) -> Result<Box<dyn AudioSource>> {
        let deck = DeckReader::new(Box::new(FileSource::open(file)?), self.sound.rate, CHANNELS);
        Ok(Box::new(PartSource { deck, rate: self.sound.rate, from, until, stop: self.stop.clone() }))
    }

    fn create(&self, file: &Path, files: &mut Unfinished) -> Result<WavSink> {
        let sink = WavSink::create_new(file, self.sound.rate, CHANNELS, self.sound.sample)?;
        // Only now: one that was there before is not ours to delete.
        files.0.push(file.to_path_buf());
        Ok(sink)
    }

    /// The song up to the frame `cut`, with the change into it. What is faster or slower in the change has its own speed
    /// again before the next one begins, so the file ends on that very sample.
    fn write_song(&self, current: &Current, cut: Option<u64>, file: PathBuf, files: &mut Unfinished) -> Result<Part> {
        let rate = f64::from(self.sound.rate);
        let Some(incoming) = &current.incoming else {
            let source = self.part(&current.entry.file, 0, cut)?;
            let frames = self.write_plain(source, current.gain, &current.entry, &file, files)?;
            return Ok(Part { file, seconds: frames as f64 / rate, lead: 0.0, from: 0.0, speeds: None });
        };
        let before = incoming.cut as f64 / rate;
        let mut change = incoming.change.clone();
        change.leave.begin = (change.leave.begin - before).max(0.0);
        change.leave.end = (change.leave.end - before).max(change.leave.begin);
        for repeat in &mut change.repeats {
            repeat.from = (repeat.from - before).max(0.0);
            repeat.to -= before;
        }
        let (lead, from) = (change.leave.begin + change.enter.after, change.enter.from);
        let speeds = if change.enter.speed.is_empty() { None } else { Some(entering(&change)?) };
        let song = |gain| Song { file: String::new(), duration: None, gain };
        let sheet = MixSheet::new(vec![song(incoming.old_gain), song(current.gain)], vec![change]);
        let options = RenderOptions { rate: Some(self.sound.rate), channels: Some(CHANNELS), base_dir: None };
        let mut open = |n: usize, _: &str| match n {
            0 => self.part(&incoming.old, incoming.cut, None),
            _ => self.part(&current.entry.file, 0, cut),
        };
        let sink = self.create(&file, files)?;
        let report = render_sheet_with_sources(&sheet, &options, Box::new(sink), &mut open)?;
        self.go_on()?;
        add_tags(&file, &current.entry, Some(self.reference))?;
        Ok(Part { file, seconds: report.total_frames as f64 / rate, lead, from, speeds })
    }

    fn write_plain(&self, mut source: Box<dyn AudioSource>, gain: f64, entry: &Entry, file: &Path, files: &mut Unfinished) -> Result<u64> {
        let mut sink: Box<dyn StreamSink> = Box::new(self.create(file, files)?);
        let mut buffer = vec![0.0; 4096 * CHANNELS];
        let mut frames = 0;
        loop {
            match source.read_frames(&mut buffer) {
                ReadState::Frames(0) | ReadState::Ended => break,
                ReadState::Frames(n) => {
                    let Some(samples) = buffer.get_mut(..n * CHANNELS) else { break };
                    if gain != 1.0 { samples.iter_mut().for_each(|s| *s *= gain); }
                    sink.write_samples(samples)?;
                    frames += n as u64;
                }
                ReadState::Waiting => std::thread::yield_now(),
                ReadState::Failed(why) => return Err(Error::Decode(why)),
            }
        }
        self.go_on()?;
        sink.finish()?;
        add_tags(file, entry, Some(self.reference))?;
        Ok(frames)
    }
}

/// A song that is looked at. What a file says of its length need not be true, so what was read is counted.
struct LookSource {
    source: Box<dyn AudioSource>,
    /// So many frames may still come.
    left: u64,
    stop: Arc<AtomicBool>,
}

impl AudioSource for LookSource {
    fn format(&self) -> AudioFormat { self.source.format() }

    fn total_frames(&self) -> Option<u64> { self.source.total_frames() }

    fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
        if self.stop.load(Ordering::Relaxed) { return ReadState::Failed("stopped".to_string()); }
        let state = self.source.read_frames(out);
        if let ReadState::Frames(n) = state {
            let Some(left) = self.left.checked_sub(n as u64) else { return ReadState::Failed(TOO_LONG.to_string()) };
            self.left = left;
        }
        state
    }
}

/// A piece of a song in the set's own format. What is before it is decoded and dropped: a jump in a lossy file does not
/// land on the exact sample, and the piece has to begin where the one before it ended.
struct PartSource {
    deck: DeckReader,
    rate: u32,
    from: u64,
    until: Option<u64>,
    stop: Arc<AtomicBool>,
}

impl AudioSource for PartSource {
    fn format(&self) -> AudioFormat { AudioFormat { rate: self.rate, channels: CHANNELS } }

    fn total_frames(&self) -> Option<u64> { None }

    fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
        loop {
            if self.stop.load(Ordering::Relaxed) { return ReadState::Failed("stopped".to_string()); }
            let at = self.deck.pos_frames();
            let end = if at < self.from { self.from } else { self.until.unwrap_or(u64::MAX) };
            let want = (out.len() / CHANNELS).min(usize::try_from(end.saturating_sub(at)).unwrap_or(usize::MAX));
            let Some(space) = out.get_mut(..want * CHANNELS) else { return ReadState::Ended };
            match self.deck.pull_frames(space) {
                0 => return ReadState::Ended,
                n if at >= self.from => return ReadState::Frames(n),
                _ => {}
            }
        }
    }
}

/// A song that is left before it is over, without a change.
#[derive(Debug, Clone, PartialEq)]
pub struct Leaving {
    pub entry: Entry,
    /// The file that plays: the song itself or one of a set.
    pub plays: PathBuf,
    /// The second of that file at which the fade begins, and the place in the song that is heard there.
    pub second: f64,
    pub place: f64,
    /// The loudness of the set, when it is known ([`Made::loudness`]).
    pub loudness: Option<f64>,
}

/// Writes the next `seconds` of what plays, which get softer to silence, into `file`. Nothing has to be known about the song,
/// and what is before the place is jumped over, so it is there soon in a long song too. After an error there is no file.
pub fn fade_out(leaving: &Leaving, seconds: f64, sound: Sound, file: PathBuf) -> Result<Part> {
    let rate = f64::from(sound.rate);
    let mut deck = DeckReader::new(Box::new(FileSource::open(&leaving.plays)?), sound.rate, CHANNELS);
    deck.skip_to((leaving.second.max(0.0) * rate) as u64);
    let mut files = Unfinished::default();
    let mut sink = WavSink::create_new(&file, sound.rate, CHANNELS, sound.sample)?;
    files.0.push(file.clone());
    let (whole, mut frames) = ((seconds * rate).round() as u64, 0);
    let mut buffer = vec![0.0; 4096 * CHANNELS];
    while frames < whole {
        let want = (buffer.len() / CHANNELS).min(usize::try_from(whole - frames).unwrap_or(usize::MAX));
        let Some(space) = buffer.get_mut(..want * CHANNELS) else { break };
        let got = deck.pull_frames(space);
        let Some(samples) = space.get_mut(..got * CHANNELS).filter(|samples| !samples.is_empty()) else { break };
        for (n, frame) in samples.chunks_mut(CHANNELS).enumerate() {
            let passed = (frames + n as u64) as f64 / whole as f64;
            let gain = (1.0 + (passed * std::f64::consts::PI).cos()) / 2.0;
            frame.iter_mut().for_each(|sample| *sample *= gain);
        }
        sink.write_samples(samples)?;
        frames += got as u64;
    }
    // A song that ends here or cannot be read on would stop at once.
    if frames < whole { return Err(Error::Decode(deck.failed().unwrap_or("the song ends there").to_string())); }
    Box::new(sink).finish()?;
    add_tags(&file, &leaving.entry, leaving.loudness)?;
    files.0.clear();
    Ok(Part { file, seconds: frames as f64 / rate, lead: 0.0, from: leaving.place, speeds: None })
}

fn planned(entry: &Entry, notes: &SongNotes) -> plan::Song {
    plan::Song {
        id: entry.id,
        file: String::new(),
        length: notes.duration.unwrap_or(0.0),
        album: entry.album.map(|(album, number)| plan::Place { album, number }),
        as_is: false,
        notes: notes_to_plan(notes),
    }
}

/// The change out of the song at the desk into `next`.
fn leave(desk: &mut plan::Desk, next: plan::Song) -> Result<Change> {
    desk.queue([next]);
    let Some(change) = desk.ready().map(|ready| ready.change.clone()) else { return Err(Error::NoSongs) };
    as_planned(change, desk.playing().length)
}

/// A change of the planner as the mixer plays it, out of a song of `length` seconds.
fn as_planned(change: plan::Change, length: f64) -> Result<Change> {
    let sheet = sheet_from_plan(&plan::MixSheet { songs: Vec::new(), changes: vec![change] });
    let Some(mut change) = sheet.changes.into_iter().next() else { return Err(Error::NoSongs) };
    change.leave.end = change.leave.end.min(length);
    Ok(change)
}

/// The first place of the old song that the change needs. What lies before a piece that is heard again is in its joints:
/// twice their length, so that no frame is missing after rounding.
fn first_needed(change: &Change) -> f64 {
    let joint = 2.0 * JOINT_MS / 1000.0;
    change.repeats.iter().map(|r| r.from - joint).fold(change.leave.begin, f64::min).max(0.0)
}

/// Where the change is in a file that begins at `place` of the old song.
fn opening(change: &Change, place: f64, why: Reason) -> Opening {
    let begin = (change.leave.begin - place).max(0.0);
    let echoes = change.repeats.iter().map(|r| r.at + r.every * f64::from(r.times));
    let points = [change.enter.gain.last(), change.enter.speed.last()].into_iter().flatten().map(|p| p.at);
    let lasts = echoes.chain(points).fold((change.leave.end - change.leave.begin).max(change.enter.after), f64::max);
    Opening { place, begin, end: begin + lasts, why }
}

fn same_album(a: &Entry, b: &Entry) -> bool { matches!((a.album, b.album), (Some(a), Some(b)) if a.0 == b.0) }

/// Beats in a minute, or `None` when too few are certain.
pub fn tempo(notes: &SongNotes) -> Option<f64> {
    let beats = notes.beats.as_ref()?;
    let mut steps: Vec<f64> = beats
        .windows(2)
        .filter_map(|pair| match pair {
            [a, b] if a.certainty >= SURE && b.certainty >= SURE => Some(b.time - a.time),
            _ => None,
        })
        .filter(|step| (0.2..=2.0).contains(step))
        .collect();
    if steps.len() + 1 < BEATS_LEAST { return None; }
    steps.sort_by(f64::total_cmp);
    steps.get(steps.len() / 2).map(|step| 60.0 / step)
}

/// How far two tempos are apart, from 0 to 0.5; half and double the tempo count as the same.
fn tempo_step(a: f64, b: f64) -> f64 {
    let step = (a / b).log2().rem_euclid(1.0);
    step.min(1.0 - step)
}

/// Writes title, artist and album behind the sound, where players look for them in a WAV file, and a loudness that is
/// the same in all files of a set, so that a player that evens out the loudness does not step where two files meet.
fn add_tags(file: &Path, entry: &Entry, loudness: Option<f64>) -> Result<()> {
    let io = |e: std::io::Error| Error::Io(e.to_string());
    let mut frames = Vec::new();
    for (name, text) in [(b"TIT2", &entry.title), (b"TPE1", &entry.artist), (b"TALB", &entry.album_title)] {
        if !text.is_empty() { frame(&mut frames, name, text); }
    }
    if let Some(loudness) = loudness {
        let gain = format!("{:.2} dB", plan::LOUDNESS - loudness);
        for (name, value) in [("TRACK_GAIN", gain.as_str()), ("ALBUM_GAIN", gain.as_str()), ("TRACK_PEAK", "1.000000"), ("ALBUM_PEAK", "1.000000")] {
            frame(&mut frames, b"TXXX", &format!("REPLAYGAIN_{name}\0{value}"));
        }
    }
    let mut tag = b"ID3\x04\x00\x00".to_vec();
    tag.extend(seven_bits(frames.len()));
    tag.extend(frames);
    let length = u32::try_from(tag.len()).map_err(|_| Error::Format("the tags are too long".to_string()))?;
    if tag.len() % 2 == 1 { tag.push(0); }

    let mut out = std::fs::OpenOptions::new().read(true).write(true).open(file).map_err(io)?;
    out.seek(SeekFrom::End(0)).map_err(io)?;
    out.write_all(b"id3 ").map_err(io)?;
    out.write_all(&length.to_le_bytes()).map_err(io)?;
    out.write_all(&tag).map_err(io)?;
    // The size of the whole, which is written at the front.
    let mut size = [0; 4];
    out.seek(SeekFrom::Start(4)).map_err(io)?;
    out.read_exact(&mut size).map_err(io)?;
    let whole = u32::from_le_bytes(size).saturating_add(8).saturating_add(u32::try_from(tag.len()).unwrap_or(0));
    out.seek(SeekFrom::Start(4)).map_err(io)?;
    out.write_all(&whole.to_le_bytes()).map_err(io)?;
    out.flush().map_err(io)
}

/// One text of an ID3v2.4 tag, in UTF-8.
fn frame(into: &mut Vec<u8>, name: &[u8; 4], text: &str) {
    into.extend(name);
    into.extend(seven_bits(text.len() + 1));
    into.extend([0, 0, 3]);
    into.extend(text.as_bytes());
}

/// A length as ID3v2.4 writes it: seven bits in each byte.
fn seven_bits(length: usize) -> [u8; 4] { [21, 14, 7, 0].map(|shift| ((length >> shift) & 0x7f) as u8) }

#[cfg(test)]
mod tests {
    use super::*;
    use chilpa_chiltuipa_dj::{Beat, Chroma, Enter, Leave, Repeat, Stretch, LEVEL_SECONDS};

    fn maker(tempos: &[(&str, f64)]) -> SetMaker {
        let mut set = SetMaker::new(PathBuf::new(), Sound { rate: 44_100, sample: SampleOut::I16 }, Models::default(), Arc::default());
        for (file, bpm) in tempos {
            let beats = (0..40).map(|n| Beat { time: f64::from(n) * 60.0 / bpm, place: (n % 4 + 1) as u8, certainty: 0.9 }).collect();
            set.known.insert(PathBuf::from(file), Ok(Arc::new(SongNotes { beats: Some(beats), ..SongNotes::default() })));
        }
        set
    }

    fn entry(file: &str, album: Option<(u64, u32)>) -> Entry { Entry { file: PathBuf::from(file), album, ..Entry::default() } }

    /// A song that does not say how long it is, and does not end.
    struct Endless {
        read: Arc<std::sync::atomic::AtomicU64>,
        /// Set when so many frames were read.
        stop: Option<(u64, Arc<AtomicBool>)>,
    }

    impl AudioSource for Endless {
        fn format(&self) -> AudioFormat { AudioFormat { rate: 8_000, channels: 1 } }

        fn total_frames(&self) -> Option<u64> { None }

        fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
            out.fill(0.1);
            let read = self.read.fetch_add(out.len() as u64, Ordering::Relaxed) + out.len() as u64;
            if let Some((_, stop)) = self.stop.as_ref().filter(|(at, _)| read >= *at) { stop.store(true, Ordering::Relaxed); }
            // Without a limit the test would not end.
            if read > 2 * 8_000 * LONGEST_SONG as u64 { ReadState::Ended } else { ReadState::Frames(out.len()) }
        }
    }

    #[test]
    fn a_song_that_hides_its_length_is_not_read_beyond_the_limit() {
        let read = Arc::default();
        let found = maker(&[]).look_through(Box::new(Endless { read: Arc::clone(&read), stop: None }));
        assert!(matches!(&found, Err(Error::Decode(why)) if why == TOO_LONG), "{found:?}");
        let most = 8_000 * LONGEST_SONG as u64;
        assert!((most..most + 10_000).contains(&read.load(Ordering::Relaxed)), "{read:?}");
    }

    #[test]
    fn a_look_ends_when_it_is_stopped() {
        let (set, read) = (maker(&[]), Arc::default());
        let found = set.look_through(Box::new(Endless { read: Arc::clone(&read), stop: Some((80_000, set.stop.clone())) }));
        assert!(matches!(&found, Err(Error::Decode(why)) if why == "stopped"), "{found:?}");
        assert!(read.load(Ordering::Relaxed) < 90_000, "{read:?}");
    }

    #[test]
    fn the_nearest_tempo_comes_next_and_half_of_it_is_the_same() {
        let set = maker(&[("a", 120.0), ("b", 90.0), ("c", 126.0), ("d", 61.0)]);
        let next = ["b", "c", "d"].map(|f| entry(f, None));
        assert_eq!(set.choose(&entry("a", None), &next), 2);
        assert_eq!(set.choose(&entry("a", None), &next[..2]), 1);
        // Nobody knows the tempo of this one, or it cannot be read: the order of the listener.
        assert_eq!(set.choose(&entry("x", None), &next), 0);
        assert_eq!(set.choose(&entry("a", None), &[entry("x", None), entry("c", None)]), 0);
    }

    #[test]
    fn an_album_keeps_its_order() {
        let set = maker(&[("a", 120.0), ("b", 90.0), ("c", 120.0), ("d", 100.0)]);
        // The third is the nearest, but the second of its album.
        let next = [entry("d", None), entry("b", Some((1, 1))), entry("c", Some((1, 2)))];
        assert_eq!(set.choose(&entry("a", None), &next), 0);
        // Begun, it goes on.
        assert_eq!(set.choose(&entry("a", Some((1, 1))), &[entry("b", Some((1, 2))), entry("c", None)]), 0);
    }

    fn write(file: PathBuf, rate: u32, samples: &[f64]) -> PathBuf {
        let mut sink = WavSink::create(&file, rate, CHANNELS, SampleOut::F32).unwrap();
        sink.write_samples(samples).unwrap();
        Box::new(sink).finish().unwrap();
        file
    }

    fn read(file: &Path) -> Vec<f64> {
        let (mut source, mut all, mut buffer) = (FileSource::open(file).unwrap(), Vec::new(), vec![0.0; 8192]);
        while let ReadState::Frames(n @ 1..) = source.read_frames(&mut buffer) { all.extend_from_slice(&buffer[..n * CHANNELS]); }
        all
    }

    /// The new song's file begins in the old song, just before the piece that is heard again: it has to sound as if all
    /// of the old song were in it.
    #[test]
    fn a_loop_in_a_set_has_no_dent() {
        let dir = std::env::temp_dir().join(format!("chiltuipa-set-loop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone = |name: &str, hz: f64| {
            let side = |n: usize| (n as f64 / 44_100.0 * hz * std::f64::consts::TAU).sin() * 0.3;
            write(dir.join(name), 44_100, &(0..6 * 44_100).flat_map(|n| [side(n); CHANNELS]).collect::<Vec<f64>>())
        };
        let (old, new) = (tone("old.wav", 220.0), tone("new.wav", 330.0));
        let change = Change {
            kind: Kind::EchoAndDrop,
            reason: String::new(),
            leave: Leave { begin: 4.5, end: 4.5, gain: Vec::new(), music: Vec::new(), speed: Vec::new() },
            enter: Enter { after: 2.0, from: 0.0, gain: Vec::new(), music: Vec::new(), speed: Vec::new() },
            bass: None,
            repeats: vec![Repeat { from: 4.0, to: 4.5, at: 0.0, every: 0.5, times: 4, fade: 1.0, without_bass: false }],
        };
        let set = SetMaker::new(dir.clone(), Sound { rate: 44_100, sample: SampleOut::F32 }, Models::default(), Arc::default());
        let made = |name: &str, cut: u64| {
            let song = Entry { file: new.clone(), ..Entry::default() };
            let desk = plan::Desk::new(planned(&song, &SongNotes::default()), []);
            let incoming = Some(Incoming { old: old.clone(), old_gain: 1.0, cut, change: change.clone() });
            let current = Current { entry: song, gain: 1.0, length: 6.0, desk, incoming };
            let mut files = Unfinished::default();
            let part = set.write_song(&current, None, dir.join(name), &mut files).unwrap();
            files.0.clear();
            read(&part.file)
        };
        let cut = (first_needed(&change) * 44_100.0).round() as u64;
        let (whole, short) = (made("whole.wav", 0), made("short.wav", cut));
        let want = &whole[cut as usize * CHANNELS..];
        assert_eq!(short.len(), want.len());
        let most = short.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(cut > 0 && most < 1e-4, "{most}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A bass handover out of a song of 120 beats a minute into one of 124, which comes in with its first sample and is
    /// held on the beat for 8 s. Within 8 more it goes back to its own speed.
    fn handover() -> plan::Change {
        let p = |at: f64, value: f64| plan::Point { at, value };
        plan::Change {
            kind: plan::Kind::BassHandover,
            reason: String::new(),
            leave: plan::Leave { begin: 10.0, end: 18.0, gain: vec![p(4.0, 0.75), p(8.0, 0.0)] },
            enter: plan::Enter {
                after: 0.0,
                from: 0.0,
                gain: vec![p(0.0, 0.4), p(4.0, 0.75), p(8.0, 1.0)],
                speed: vec![p(0.0, 120.0 / 124.0), p(8.0, 120.0 / 124.0), p(16.0, 1.0)],
            },
            bass: Some(4.0),
            repeats: Vec::new(),
        }
    }

    #[test]
    fn the_set_plays_the_speeds_of_the_planner() {
        let change = as_planned(handover(), 17.5).unwrap();
        let speeds: Vec<(f64, f64)> = change.enter.speed.iter().map(|p| (p.at, p.value)).collect();
        assert_eq!(speeds, [(0.0, 120.0 / 124.0), (8.0, 120.0 / 124.0), (16.0, 1.0)]);
        assert_eq!((change.kind, change.bass, change.leave.end), (Kind::BassHandover, Some(4.0), 17.5));
    }

    /// Two songs with a steady beat and the same notes, one a little faster: what the listener wants otherwise is still a
    /// blend with the beats together.
    #[test]
    fn a_change_that_is_planned_again_keeps_the_speeds() {
        let mut set = maker(&[]);
        for (file, bpm) in [("a", 120.0), ("b", 124.0)] {
            let beats: Vec<Beat> = (0..470).map(|n| Beat { time: 0.2 + f64::from(n) * 60.0 / bpm, place: (n % 4 + 1) as u8, certainty: 0.9 }).collect();
            let strength = [1.0, 0.0, 0.3, 0.0, 0.8, 0.3, 0.0, 0.9, 0.0, 0.4, 0.0, 0.2];
            let notes = SongNotes {
                duration: Some(240.0),
                loudness: Some(-12.0),
                level: Some(vec![-12.0; (240.0 / LEVEL_SECONDS) as usize]),
                stretches: Some(vec![Stretch { from: 0.2, to: beats[469].time, certainty: 0.95 }]),
                beats: Some(beats),
                voices: Some(Vec::new()),
                notes: Some(vec![Chroma { from: 0.0, to: 240.0, strength, certainty: 0.9 }]),
                ..SongNotes::default()
            };
            set.known.insert(PathBuf::from(file), Ok(Arc::new(notes)));
        }
        let playing = Playing { entry: entry("a", None), gain: 1.0, from: 160 * 44_100 };
        for wish in [Wish::Other(Vec::new()), Wish::Later(200.0)] {
            assert!(set.begin_again(&playing, entry("b", None), &wish).unwrap(), "{wish:?}");
            let incoming = set.current.as_ref().and_then(|c| c.incoming.as_ref()).unwrap();
            let change = &incoming.change;
            assert!(matches!(change.kind, Kind::BassHandover | Kind::LongBlend), "{wish:?}: {change:?}");
            let (first, last) = (change.enter.speed.first().unwrap(), change.enter.speed.last().unwrap());
            assert!((first.value - 120.0 / 124.0).abs() < 1e-4 && last.value == 1.0, "{wish:?}: {change:?}");
            // It is over when the song has its own speed again: before that no other change may come.
            assert!(opening(change, 160.0, set.why).end >= change.leave.begin - 160.0 + last.at, "{wish:?}: {change:?}");
        }
    }

    /// The old song has its drums on the left only and the new one on the right only, so each is found by itself in the
    /// finished file.
    #[test]
    fn a_blend_in_a_set_holds_the_beats_together_and_ends_on_the_sample() {
        const RATE: u32 = 8_000;
        let rate = f64::from(RATE);
        let dir = std::env::temp_dir().join(format!("chiltuipa-set-speed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let drums = |name: &str, side: usize, first: f64, beat: f64, seconds: usize| {
            let sample = |n: usize| {
                let at = n as f64 / rate - first;
                let since = at.rem_euclid(beat);
                if at < 0.0 { 0.0 } else { (since * 1_500.0 * std::f64::consts::TAU).sin() * (-since * 60.0).exp() * 0.5 }
            };
            let samples: Vec<f64> = (0..seconds * RATE as usize).flat_map(|n| [0, 1].map(|ch| if ch == side { sample(n) } else { 0.0 })).collect();
            write(dir.join(name), RATE, &samples)
        };
        // Both begin 50 ms before a beat, as it is heard.
        let (first, beat) = (0.05 * 120.0 / 124.0, 60.0 / 124.0);
        let (old, new) = (drums("old.wav", 0, 0.05, 0.5, 20), drums("new.wav", 1, first, beat, 42));
        let set = SetMaker::new(dir.clone(), Sound { rate: RATE, sample: SampleOut::F32 }, Models::default(), Arc::default());
        let song = Entry { file: new.clone(), ..Entry::default() };
        let desk = plan::Desk::new(planned(&song, &SongNotes::default()), []);
        let incoming = Some(Incoming { old, old_gain: 1.0, cut: 10 * u64::from(RATE), change: as_planned(handover(), 20.0).unwrap() });
        let current = Current { entry: song, gain: 1.0, length: 42.0, desk, incoming };
        let cut = 40 * RATE as usize;
        let mut files = Unfinished::default();
        let part = set.write_song(&current, Some(cut as u64), dir.join("made.wav"), &mut files).unwrap();
        files.0.clear();

        let (made, record) = (read(&part.file), read(&new));
        // A hit: louder than 0.02 after 0.2 s without.
        let hits = |side: usize| {
            let (mut found, mut quiet) = (Vec::new(), 0.2);
            for (n, frame) in made.as_chunks::<CHANNELS>().0.iter().enumerate() {
                if frame[side].abs() <= 0.02 { quiet += 1.0 / rate; continue; }
                if quiet >= 0.2 { found.push(n as f64 / rate); }
                quiet = 0.0;
            }
            found
        };
        let (left, right) = (hits(0), hits(1));
        // Sixteen beats, the last of them perhaps too soft to be found.
        assert!((15..=16).contains(&left.len()), "{left:?}");
        for hit in &left {
            let apart = right.iter().map(|r| (r - hit).abs()).fold(f64::MAX, f64::min);
            assert!(apart <= 0.015, "the drums are {apart} s apart at {hit}");
        }
        // The file ends with the samples of the record before the next change, and where it says that it does.
        let (tail, end) = (5 * RATE as usize * CHANNELS, cut * CHANNELS);
        assert!(made[made.len() - tail..] == record[end - tail..end], "the song does not come back to its own samples");
        assert!((part.place(part.seconds) - 40.0).abs() < 0.04, "{part:?}");
        // No hit is lost or doubled, and each is told as its place in the song.
        assert_eq!(right.len(), ((40.0 - first) / beat).ceil() as usize);
        for (n, second) in right.iter().enumerate() {
            let place = first + n as f64 * beat;
            assert!((part.place(*second) - place).abs() < 0.04, "{} is not {place}", part.place(*second));
            assert!((part.place(part.second(place).unwrap()) - place).abs() < 1e-6, "{place}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
