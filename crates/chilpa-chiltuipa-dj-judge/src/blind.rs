//! The blind test: people hear a change made by DJ mode and a plain crossfade of the same two songs, in mixed order
//! and at the same loudness, and are not told which is which.
//!
//! The page is made of plain lines and answers that end with Enter. Nothing is redrawn and nothing depends on
//! colour or place, so a screen reader reads it as it is. Every answer is kept at once; who stops goes on later.
use crate::heard::Heard;
use crate::{wav, Take};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The pairs that are needed for a judgement.
pub const PAIRS: usize = 20;
/// Of these, how many of ours have to be good, and how many no worse than the plain crossfade.
pub const GOOD_LEAST: usize = 16;
pub const NO_WORSE_LEAST: usize = 15;
/// The loudness all clips are played at, in decibels of full scale. A clip whose peaks do not allow it takes the
/// other one of its pair down with it.
const LOUDNESS: f64 = -18.0;

/// Plays a sound file. A test puts something in its place that makes no sound.
pub trait Player {
    /// Begins to play, and stops what played before.
    fn play(&mut self, file: &Path) -> io::Result<()>;
    fn stop(&mut self);
}

/// Two clips of the same two songs: `NAME.ours.wav` and `NAME.plain.wav`.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    pub name: String,
    pub ours: PathBuf,
    pub plain: PathBuf,
}

/// What a listener said about one clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opinion {
    pub good: bool,
    pub hurt: bool,
}

/// Which clip was better.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Better {
    Ours,
    Plain,
    Same,
}

/// The answers to one pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub ours: Opinion,
    pub plain: Opinion,
    pub better: Better,
}

/// One listener: the file that is kept.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Listener {
    /// Whether the listener has worked as a DJ. The two groups are counted apart: they hear differently.
    pub dj: bool,
    /// What the order was mixed with.
    pub seed: u64,
    pub answers: BTreeMap<String, Answer>,
}

/// The pairs of a folder, by name. A clip without its partner is left out and named.
pub fn pairs(folder: &Path) -> io::Result<(Vec<Pair>, Vec<String>)> {
    let mut found: BTreeMap<String, [Option<PathBuf>; 2]> = BTreeMap::new();
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let Some(file) = path.file_name().and_then(|n| n.to_str()) else { continue };
        for (i, end) in [".ours.wav", ".plain.wav"].into_iter().enumerate() {
            // The result is a line of words between tabs, so a name with a control character has no place in it.
            let name = file.strip_suffix(end).filter(|n| !n.is_empty() && !n.contains(char::is_control));
            if let Some(name) = name { found.entry(name.into()).or_default()[i] = Some(path.clone()); }
        }
    }
    let (mut pairs, mut alone) = (Vec::new(), Vec::new());
    for (name, files) in found {
        match files {
            [Some(ours), Some(plain)] => pairs.push(Pair { name, ours, plain }),
            _ => alone.push(name),
        }
    }
    Ok((pairs, alone))
}

impl Listener {
    /// Reads a result file.
    pub fn read(text: &str) -> Option<Listener> {
        let mut listener = Listener::default();
        let mut known = false;
        for line in text.lines() {
            let words: Vec<&str> = line.split('\t').collect();
            match words[..] {
                ["chiltuipa-dj-judge blind", "1"] => known = true,
                ["dj", dj] => listener.dj = yes(dj)?,
                ["seed", seed] => listener.seed = seed.parse().ok()?,
                ["pair", name, "ours", good, hurt, "plain", good_plain, hurt_plain, "better", better] => {
                    let better = match better {
                        "ours" => Better::Ours,
                        "plain" => Better::Plain,
                        "same" => Better::Same,
                        _ => return None,
                    };
                    let answer = Answer {
                        ours: Opinion { good: good_word(good)?, hurt: hurt_word(hurt)? },
                        plain: Opinion { good: good_word(good_plain)?, hurt: hurt_word(hurt_plain)? },
                        better,
                    };
                    listener.answers.insert(name.into(), answer);
                }
                [""] => {}
                _ => return None,
            }
        }
        known.then_some(listener)
    }

    /// The result file.
    pub fn text(&self) -> String {
        let mut out = format!("chiltuipa-dj-judge blind\t1\ndj\t{}\nseed\t{}\n", if self.dj { "yes" } else { "no" }, self.seed);
        let words = |h: Opinion| format!("{}\t{}", if h.good { "good" } else { "bad" }, if h.hurt { "hurt" } else { "fine" });
        for (name, a) in &self.answers {
            let better = match a.better {
                Better::Ours => "ours",
                Better::Plain => "plain",
                Better::Same => "same",
            };
            let _ = writeln!(out, "pair\t{name}\tours\t{}\tplain\t{}\tbetter\t{better}", words(a.ours), words(a.plain));
        }
        out
    }

    /// The order of the pairs for this listener, and whether ours is the first clip of each.
    pub fn order(&self, pairs: &[Pair]) -> Vec<(usize, bool)> {
        let mixed = |name: &str, salt: u64| {
            // FNV, and a last stir so that names that are nearly the same end up far apart.
            let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325 ^ self.seed ^ salt, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
            let hash = (hash ^ (hash >> 31)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            hash ^ (hash >> 29)
        };
        let mut order: Vec<usize> = (0..pairs.len()).collect();
        order.sort_by_key(|i| mixed(&pairs[*i].name, 1));
        // Half of the pairs begin with ours, so that who always likes the first clip better decides nothing.
        let mut first = order.clone();
        first.sort_by_key(|i| mixed(&pairs[*i].name, 2));
        order.into_iter().map(|i| (i, first.iter().position(|f| *f == i).is_some_and(|at| at % 2 == 0))).collect()
    }
}

fn yes(word: &str) -> Option<bool> { either(word, "yes", "no") }
fn good_word(word: &str) -> Option<bool> { either(word, "good", "bad") }
fn hurt_word(word: &str) -> Option<bool> { either(word, "hurt", "fine") }

fn either(word: &str, yes: &str, no: &str) -> Option<bool> {
    if word == yes { Some(true) } else if word == no { Some(false) } else { None }
}

/// Both clips of a pair at one loudness, without clipping.
pub fn same_loudness(clips: [Take; 2]) -> [Take; 2] {
    let gains = clips.each_ref().map(|clip| {
        let loudness = Heard::new(clip).loudness(0.0, clip.seconds()).unwrap_or(LOUDNESS);
        10f64.powf((LOUDNESS - loudness.max(-60.0)) / 20.0)
    });
    let peak = |clip: &Take| f64::from(clip.samples().iter().fold(0.0f32, |p, s| p.max(s.abs())));
    let most = (peak(&clips[0]) * gains[0]).max(peak(&clips[1]) * gains[1]);
    let less = if most > 0.99 { 0.99 / most } else { 1.0 };
    let mut gains = gains.into_iter();
    clips.map(|clip| {
        let gain = (gains.next().unwrap_or(1.0) * less) as f32;
        let samples = clip.samples().iter().map(|s| s * gain).collect();
        Take::new(clip.rate(), clip.channels(), samples).unwrap_or(clip)
    })
}

/// The files of one test.
pub struct Test<'a> {
    pub pairs: &'a [Pair],
    /// Where the answers are kept.
    pub result: &'a Path,
    /// A folder of this program alone, for the clips at one loudness. Their names say nothing about which is which.
    pub work: &'a Path,
    /// What the order is mixed with when the test begins.
    pub seed: u64,
}

/// What stopped the page.
enum Stop {
    /// The listener wants to go on later, or the input has ended.
    Later,
    Broken(io::Error),
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Stop { Stop::Broken(e) }
}

struct Page<'a, I, O> {
    input: I,
    out: O,
    player: &'a mut dyn Player,
}

impl<I: BufRead, O: Write> Page<'_, I, O> {
    fn say(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.out, "{text}")?;
        self.out.flush()
    }

    /// One answer. `clips` are what 1 and 2 play again.
    fn ask(&mut self, question: &str, answers: &[(&str, &str)], clips: Option<&[PathBuf; 2]>) -> Result<usize, Stop> {
        let mut help: Vec<String> = answers.iter().map(|(key, word)| format!("{key} {word}")).collect();
        if clips.is_some() { help.push("1 or 2 play that clip again".into()); }
        help.push("q stop and go on later".into());
        let help = help.join(", ");
        loop {
            self.say(&format!("{question} ({help})"))?;
            let mut line = String::new();
            if self.input.read_line(&mut line)? == 0 { return Err(Stop::Later); }
            let key = line.trim().to_lowercase();
            if key == "q" { return Err(Stop::Later); }
            if let (Some(clips), Some(n)) = (clips, ["1", "2"].iter().position(|k| *k == key)) {
                self.say(&format!("Clip {key}."))?;
                self.player.play(&clips[n])?;
                continue;
            }
            if let Some(n) = answers.iter().position(|(k, _)| *k == key) { return Ok(n); }
            self.say("That is not one of the answers.")?;
        }
    }

    fn pair(&mut self, clips: &[PathBuf; 2]) -> Result<[(bool, bool, usize); 2], Stop> {
        let mut said = [(false, false, 0); 2];
        for (n, word) in ["first", "second"].into_iter().enumerate() {
            self.say(&format!("Clip {}.", n + 1))?;
            self.player.play(&clips[n])?;
            let good = self.ask(&format!("The {word} clip: is the change good or bad?"), &[("g", "good"), ("b", "bad")], Some(clips))?;
            let hurt = self.ask("Did anything in it hurt to hear?", &[("y", "yes"), ("n", "no")], Some(clips))?;
            said[n] = (good == 0, hurt == 0, 0);
        }
        let better = self.ask("Which change was better?", &[("f", "the first"), ("s", "the second"), ("e", "both the same")], Some(clips))?;
        said[0].2 = better;
        Ok(said)
    }
}

/// Asks about every pair that has no answer yet. Returns the listener with all answers so far.
pub fn run(test: &Test, input: impl BufRead, out: impl Write, player: &mut dyn Player) -> io::Result<Listener> {
    let mut page = Page { input, out, player };
    let end = go_through(test, &mut page);
    page.player.stop();
    for n in 1..=2 { let _ = std::fs::remove_file(test.work.join(format!("clip-{n}.wav"))); }
    match end {
        Ok(listener) => {
            page.say(&format!("That was the last pair. Thank you. The answers are in {}.", plain(test.result)))?;
            Ok(listener)
        }
        Err((Some(listener), Stop::Later)) => {
            page.say(&format!("{} of {} pairs are done. The same command goes on from here.", done(&listener, test.pairs), test.pairs.len()))?;
            Ok(listener)
        }
        Err((None, Stop::Later)) => Ok(Listener::default()),
        Err((_, Stop::Broken(e))) => Err(e),
    }
}

fn done(listener: &Listener, pairs: &[Pair]) -> usize { pairs.iter().filter(|p| listener.answers.contains_key(&p.name)).count() }

/// A path without what could move the cursor of a terminal.
fn plain(path: &Path) -> String { path.display().to_string().replace(char::is_control, "?") }

fn go_through<I: BufRead, O: Write>(test: &Test, page: &mut Page<I, O>) -> Result<Listener, (Option<Listener>, Stop)> {
    let broken = |e: io::Error| (None, Stop::Broken(e));
    let mut listener = match std::fs::read_to_string(test.result) {
        Ok(text) => Listener::read(&text).ok_or_else(|| {
            // Never written over: it may be something else, or the work of an evening with one bad line.
            broken(io::Error::new(io::ErrorKind::InvalidData, format!("{} is not a result of this test", plain(test.result))))
        })?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            page.say("You hear pairs of clips. Both clips of a pair go from one song to the next, each in another way.").map_err(broken)?;
            page.say("Judge the change and not the songs. Every answer is a letter and Enter.").map_err(broken)?;
            let dj = page.ask("Have you worked as a DJ, or mixed songs for others?", &[("y", "yes"), ("n", "no")], None).map_err(|e| (None, e))?;
            Listener { dj: dj == 0, seed: test.seed, answers: BTreeMap::new() }
        }
        Err(e) => return Err(broken(e)),
    };
    let clips = [1, 2].map(|n| test.work.join(format!("clip-{n}.wav")));
    for (i, ours_first) in listener.order(test.pairs) {
        let pair = &test.pairs[i];
        if listener.answers.contains_key(&pair.name) { continue; }
        let said = (|| {
            let number = done(&listener, test.pairs) + 1;
            page.say(&format!("Pair {number} of {}.", test.pairs.len()))?;
            let mut takes = same_loudness([load(&pair.ours)?, load(&pair.plain)?]);
            if !ours_first { takes.reverse(); }
            page.player.stop();
            for (take, file) in takes.iter().zip(&clips) { std::fs::write(file, wav::write_16(take))?; }
            page.pair(&clips)
        })();
        let said = match said {
            Ok(said) => said,
            Err(stop) => return Err((Some(listener), stop)),
        };
        let heard = said.map(|(good, hurt, _)| Opinion { good, hurt });
        let (ours, plain_one) = if ours_first { (heard[0], heard[1]) } else { (heard[1], heard[0]) };
        let better = match said[0].2 {
            2 => Better::Same,
            n if (n == 0) == ours_first => Better::Ours,
            _ => Better::Plain,
        };
        listener.answers.insert(pair.name.clone(), Answer { ours, plain: plain_one, better });
        if let Err(e) = keep(test.result, &listener.text()) { return Err((Some(listener), Stop::Broken(e))); }
    }
    Ok(listener)
}

fn load(file: &Path) -> io::Result<Take> {
    wav::read(&std::fs::read(file)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", plain(file))))
}

/// Writes beside the file and puts it in its place, so that a full disk or a power cut loses no answer.
fn keep(file: &Path, text: &str) -> io::Result<()> {
    let (beside, mut out) = new_beside(file)?;
    let written = out.write_all(text.as_bytes()).and_then(|()| out.sync_all());
    // Closed first: Windows does not move an open file.
    drop(out);
    let end = written.and_then(|()| std::fs::rename(&beside, file));
    if end.is_err() { let _ = std::fs::remove_file(&beside); }
    end
}

/// A new file beside another one. The folder may come from somebody else, so what is there already, a link too, is
/// left alone and the next name is tried.
fn new_beside(file: &Path) -> io::Result<(PathBuf, std::fs::File)> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    loop {
        let mut beside = file.as_os_str().to_owned();
        beside.push(format!(".{}.{}.new", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&beside) {
            Ok(out) => return Ok((beside.into(), out)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// The counts of some listeners, who may have heard different pairs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub listeners: usize,
    pub answers: usize,
    /// Of our changes: good ones, ones that hurt, and ones no worse than the plain crossfade.
    pub good: usize,
    pub hurt: usize,
    pub no_worse: usize,
    /// Of the plain crossfades.
    pub plain_good: usize,
    pub plain_hurt: usize,
}

impl Counts {
    pub fn of<'a>(listeners: impl IntoIterator<Item = &'a Listener>) -> Counts {
        let mut c = Counts::default();
        for listener in listeners {
            c.listeners += 1;
            for a in listener.answers.values() {
                c.answers += 1;
                c.good += usize::from(a.ours.good);
                c.hurt += usize::from(a.ours.hurt);
                c.no_worse += usize::from(a.better != Better::Plain);
                c.plain_good += usize::from(a.plain.good);
                c.plain_hurt += usize::from(a.plain.hurt);
            }
        }
        c
    }

    /// Whether one listener's answers pass: at least 16 of 20 good, none that hurts, at least 15 no worse than the
    /// plain crossfade, and the same shares for more than 20 pairs. None as long as there are fewer.
    pub fn passed(&self) -> Option<bool> {
        let enough = |n: usize, least: usize| n * PAIRS >= least * self.answers;
        (self.answers >= PAIRS).then(|| self.hurt == 0 && enough(self.good, GOOD_LEAST) && enough(self.no_worse, NO_WORSE_LEAST))
    }
}

/// The report: each listener, and those with and without experience as a DJ apart.
pub fn report(listeners: &[(String, Listener)]) -> String {
    let mut out = String::new();
    let line = |out: &mut String, name: &str, c: Counts| {
        let _ = writeln!(
            out, "{name}: {} pairs; ours good {}, hurt {}, no worse than the crossfade {}; the crossfade good {}, hurt {}",
            c.answers, c.good, c.hurt, c.no_worse, c.plain_good, c.plain_hurt,
        );
    };
    for (name, listener) in listeners {
        let c = Counts::of([listener]);
        line(&mut out, &name.replace(char::is_control, "?"), c);
        let _ = writeln!(out, "  {}", match c.passed() {
            None => "not finished: a judgement needs 20 pairs",
            Some(true) => "passed",
            Some(false) => "not passed: 16 of 20 good, none that hurts and 15 of 20 no worse are needed",
        });
    }
    for (dj, name) in [(true, "with DJ experience"), (false, "without DJ experience")] {
        let c = Counts::of(listeners.iter().map(|(_, l)| l).filter(|l| l.dj == dj));
        if c.listeners > 0 { line(&mut out, &format!("{} {name}", c.listeners), c); }
    }
    out
}
