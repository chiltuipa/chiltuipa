//! Whether a voice that is laid over the other song can still be understood: a speech recogniser listens too.
//!
//! The judge brings no recogniser and no model. It asks a program of the user what is said on the records and what is
//! said in the change, and compares. Where the recogniser writes a word down from the record alone, and no longer
//! from the change, the other song covers it. And where it ends a sentence on the record, the change has to let that
//! sentence begin and end too. The words themselves are never printed.
use crate::share::{Shares, STEP};
use crate::take::{resample, RATE};
use crate::{wav, Case, Check, Error, Line, Result, Take};
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// What recognisers are made for.
const SPEECH_RATE: u32 = 16_000;
/// How far a word may be from its second, as recognisers are some tenths of a second off.
const OFF_MOST: f64 = 1.0;
/// A song that is turned down further than this, as amplitude, is leaving, and nobody has to follow it.
const LEAVES: f64 = 0.25;
/// So many words one after the other are looked at together: a recogniser misses one now and then by itself.
const RUN: usize = 6;
/// Steps of [`STEP`] on either side of a word that have to agree whether it is heard: 0.3 s, as its second is not exact.
const SURE: usize = 3;
/// A singer who rests for longer than this, in seconds, has ended the sentence, with or without a mark.
const REST: f64 = 1.5;
/// Nobody speaks a sentence of more seconds than this: the recogniser wrote no marks there.
const SENTENCE_MOST: f64 = 15.0;
/// How far from a word a song may be cut so that its sentence can be meant, in seconds: there is breath within one too.
const BREATH: f64 = 4.0;

/// Something that was said, and when, in seconds of the sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub at: f64,
    pub text: String,
    /// The sentence ends with it: there is a full stop, a question mark or an exclamation mark behind it.
    pub ends: bool,
}

/// Writes down what is said. A test puts something in its place that needs no model.
pub trait Recogniser {
    /// It is asked for the change first, if a voice lies over the other song. Then for each song whose voice does, or
    /// is heard where that song comes or goes.
    fn write_down(&mut self, sound: &Take) -> Result<Vec<Word>>;
}

/// Another program that gets a WAV file (16 bit, one channel, 16 kHz) as its last word and prints lines such as
/// `[00:00:01.200 --> 00:00:01.600]  word`, as the programs around Whisper do.
pub struct Program {
    command: Vec<String>,
    /// A folder of this program alone.
    work: PathBuf,
}

impl Program {
    pub fn new(command: Vec<String>, work: PathBuf) -> Program { Program { command, work } }
}

impl Recogniser for Program {
    fn write_down(&mut self, sound: &Take) -> Result<Vec<Word>> {
        let [program, words @ ..] = &self.command[..] else { return Err(Error::Speech("there is no program".into())) };
        let told = |e: io::Error| Error::Speech(format!("{program}: {e}"));
        let file = self.work.join("speech.wav");
        std::fs::write(&file, wav::write_16(sound)).map_err(told)?;
        let out = Command::new(program).args(words).arg(&file).stdin(Stdio::null()).output();
        let _ = std::fs::remove_file(&file);
        let out = out.map_err(told)?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let last = said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default();
            return Err(Error::Speech(format!("{program} ended with {}: {last}", out.status)));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let words = read(&text);
        // Nothing is said in many a change. Something without a time that can be read is another thing: the answer is
        // not understood, and that must not look as if nothing was said.
        if !text.trim().is_empty() && !text.lines().any(|l| timed(l).is_some()) {
            return Err(Error::Speech(format!("{program} prints no lines such as [00:00:01.200 --> 00:00:01.600] word")));
        }
        Ok(words)
    }
}

/// The words in lines with times. A line with more than one word gives each an equal part of its time.
pub fn read(text: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    for line in text.lines() {
        let Some((from, to, said)) = timed(line) else { continue };
        // "[Music]" and "(applause)" are not said by anybody.
        if said.starts_with(['[', '(']) { continue; }
        let words = split(said);
        // Some programs give the mark a line of its own.
        if words.is_empty() && ends(said) { if let Some(last) = out.last_mut() { last.ends = true; } }
        let each = (to - from) / words.len().max(1) as f64;
        out.extend(words.into_iter().enumerate().map(|(i, (text, ends))| Word { at: from + (i as f64 + 0.5) * each, text, ends }));
    }
    out
}

/// The two times of a line, and what stands behind them.
fn timed(line: &str) -> Option<(f64, f64, &str)> {
    let (times, said) = line.trim_start().strip_prefix('[')?.split_once(']')?;
    let (from, to) = times.split_once("-->")?;
    let (from, to) = (seconds(from)?, seconds(to)?);
    (from <= to).then_some((from, to, said.trim()))
}

/// `01:02.500` or `00:01:02.500`.
fn seconds(time: &str) -> Option<f64> {
    time.trim().split(':').try_fold(0.0, |sum, part| {
        let digits = !part.is_empty() && part.chars().all(|c| c.is_ascii_digit() || c == '.');
        Some(sum * 60.0 + part.parse::<f64>().ok().filter(|_| digits)?)
    }).filter(|s| s.is_finite())
}

/// Words in small letters without marks, and whether a sentence ends with them. Chinese and Japanese have no spaces:
/// each sign is a word there, and the full stop may stand between two of them.
fn split(said: &str) -> Vec<(String, bool)> {
    let mut words: Vec<(String, bool)> = Vec::new();
    for part in said.split_whitespace() {
        let (before, mut word) = (words.len(), String::new());
        for c in part.chars() {
            if ('\u{2E80}'..'\u{AC00}').contains(&c) && c.is_alphanumeric() { words.push((c.to_string(), false)); }
            else if c.is_alphanumeric() { word.extend(c.to_lowercase()); }
            else if WIDE_MARKS.contains(&c) { if let Some(last) = words[before..].last_mut() { last.1 = true; } }
        }
        if !word.is_empty() { words.push((word, false)); }
        if ends(part) { if let Some(last) = words[before..].last_mut() { last.1 = true; } }
    }
    words
}

/// The marks at the end of a sentence in Chinese and Japanese.
const WIDE_MARKS: [char; 3] = ['\u{3002}', '\u{FF01}', '\u{FF1F}'];

/// Whether a sentence ends here. Quotes and brackets may stand behind the mark.
fn ends(part: &str) -> bool {
    part.trim_end_matches(['"', '\'', ')', ']', '\u{201D}', '\u{2019}', '\u{BB}', '\u{300D}'])
        .ends_with(|c| ['.', '!', '?', '\u{2026}'].contains(&c) || WIDE_MARKS.contains(&c))
}

/// A figure and the second where it is worst.
type Found = Option<(f64, Option<f64>)>;

/// What a recogniser is needed for: whether a voice over the other song is understood, and whether its sentences are
/// whole.
pub(crate) fn listen(case: &Case, recogniser: &mut dyn Recogniser) -> Result<[Line; 2]> {
    // The song may be so far under the other one that it no longer counts as heard: that is the fault looked for.
    let lies_over = |song: usize, s: &Shares| s.heard(1 - song) && s.middle(song).gain > LEAVES;
    // For most changes the recogniser has nothing to do.
    let over = [0, 1].map(|song| case.shares.iter().enumerate().any(|(k, s)| {
        let at = case.songs[song].track.at((k as f64 + 0.5) * STEP);
        lies_over(song, s) && case.voices[song].near(at, 0.0)
    }));
    let mut there = if over == [false; 2] { Vec::new() } else { recogniser.write_down(&for_speech(&case.heard.mono)?)? };
    let (mut lost, mut cut): (Found, Found) = (None, None);
    for song in 0..2 {
        let (track, voices) = (&case.songs[song].track, &case.voices[song]);
        let heard: Vec<bool> = case.shares.iter().map(|s| s.middle(song).gain > LEAVES).collect();
        let comes_or_goes = (1..heard.len()).any(|k| heard[k] != heard[k - 1] && voices.near(track.at(k as f64 * STEP), BREATH));
        if !over[song] && !comes_or_goes { continue; }
        let mut record = recogniser.write_down(&for_speech(&case.songs[song].heard.mono)?)?;
        record.sort_by(|a, b| a.at.total_cmp(&b.at));
        // Each word of the record, and the step of the change in which its second is or would be heard.
        let mut placed: Vec<Option<usize>> = vec![None; record.len()];
        let mut next = 0;
        for k in 0..case.shares.len() {
            let (from, to) = (track.at(k as f64 * STEP), track.at((k + 1) as f64 * STEP));
            while let Some(word) = record.get(next).filter(|w| w.at < to) {
                if word.at >= from { placed[next] = Some(k); }
                next += 1;
            }
        }
        // On a note that is held for long a recogniser repeats itself, and its times are wrong. The judge does not
        // take such a note for a voice, so those words are left out here.
        for (word, place) in record.iter().zip(&mut placed) {
            if !voices.near(word.at, 0.3) { *place = None; }
        }
        if over[song] {
            let wanted: Vec<Word> = record.iter().zip(&placed).filter_map(|(word, place)| {
                let k = (*place)?;
                lies_over(song, &case.shares[k]).then(|| Word { at: (k as f64 + 0.5) * STEP, ..word.clone() })
            }).collect();
            lost = worse(lost, part_lost(&wanted, &mut there));
        }
        cut = worse(cut, words_cut_off(&record, &placed, &heard));
    }
    let line = |check, found: Found| Line { check, figure: found.map(|f| f.0), at: found.and_then(|f| f.1) };
    Ok([line(Check::Understood, lost), line(Check::Sentence, cut)])
}

fn worse(a: Found, b: Found) -> Found { if b.is_some_and(|b| a.is_none_or(|a| b.0 > a.0)) { b } else { a } }

/// The most words that are missing of a sentence that is heard in part, and the second at which it is cut. `placed` is
/// the step of each word in the change, `heard` whether the song is heard in each step. None when the recogniser
/// writes no marks, as it is not known then where a sentence ends.
fn words_cut_off(record: &[Word], placed: &[Option<usize>], heard: &[bool]) -> Found {
    if !record.iter().any(|w| w.ends) { return None; }
    // Near the moment at which the song comes or goes nobody knows, as the second of a word is not exact.
    let is_heard = |k: usize| {
        let near = &heard[k.saturating_sub(SURE)..(k + SURE + 1).min(heard.len())];
        if near.iter().all(|h| *h) { Some(true) } else if near.iter().any(|h| *h) { None } else { Some(false) }
    };
    let words: Vec<(&Word, Option<usize>)> = record.iter().zip(placed.iter().copied()).collect();
    let mut worst: Found = None;
    for sentence in words.chunk_by(|a, b| !a.0.ends && b.0.at - a.0.at <= REST) {
        if sentence[sentence.len() - 1].0.at - sentence[0].0.at > SENTENCE_MOST { continue; }
        let known: Vec<(usize, bool)> = sentence.iter().filter_map(|w| Some((w.1?, is_heard(w.1?)?))).collect();
        if !known.iter().any(|w| w.1) { continue; }
        let missing = known.iter().filter(|w| !w.1).count() as f64;
        let at = known.windows(2).find(|w| w[0].1 != w[1].1).map(|w| (w[0].0 + w[1].0 + 1) as f64 / 2.0 * STEP);
        worst = worse(worst, Some((missing, at)));
    }
    worst
}

fn for_speech(mono: &[f32]) -> Result<Take> { Take::new(SPEECH_RATE, 1, resample(mono, RATE, f64::from(SPEECH_RATE))) }

/// Looks for each wanted word in what was heard, near its second. A word that was found is used up.
fn part_lost(wanted: &[Word], there: &mut Vec<Word>) -> Found {
    let lost: Vec<bool> = wanted.iter().map(|word| {
        let off = |w: &Word| (w.at - word.at).abs();
        let near = there.iter().enumerate().filter(|(_, w)| w.text == word.text && off(w) <= OFF_MOST);
        let Some(n) = near.min_by(|a, b| off(a.1).total_cmp(&off(b.1))).map(|(n, _)| n) else { return true };
        there.remove(n);
        false
    }).collect();
    // One word by itself says nothing: it may be the recogniser's own mistake.
    if wanted.len() < 2 { return None; }
    let run = RUN.min(wanted.len());
    let mut worst = (0.0, None);
    for (i, words) in lost.windows(run).enumerate() {
        let part = words.iter().filter(|l| **l).count() as f64 / run as f64;
        if part > worst.0 { worst = (part, words.iter().position(|l| *l).map(|first| wanted[i + first].at)); }
    }
    Some(worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, from: f64) -> Vec<Word> {
        text.split(' ').enumerate().map(|(i, w)| Word { at: from + i as f64 * 0.4, text: w.trim_end_matches('.').into(), ends: w.ends_with('.') }).collect()
    }

    #[test]
    fn lines_with_times_are_read_and_all_else_is_left_out() {
        let said = read("loading the model\n[00:00:01.000 --> 00:00:01.400]   Hey,\n[01:02.000 --> 01:03.000] you there!\n\
            [00:00:05.000 --> 00:00:06.000]  [Music]\n[00:00:05.000 --> 00:00:06.000] (applause)\n[nan --> inf] no\n[1 --> ] no\n[2 --> 1] no\n\
            [00:10.000 --> 00:11.000] \u{5149}\u{308B}\n[0:1 --> 0:2] ...\n");
        let plain: Vec<(f64, &str)> = said.iter().map(|w| ((w.at * 100.0).round() / 100.0, w.text.as_str())).collect();
        assert_eq!(plain, [(1.2, "hey"), (62.25, "you"), (62.75, "there"), (10.25, "\u{5149}"), (10.75, "\u{308B}")]);
    }

    #[test]
    fn the_end_of_a_sentence_is_read() {
        let ended = |said: &str| -> Vec<String> {
            read(&format!("[00:01.000 --> 00:02.000] {said}")).into_iter().filter(|w| w.ends).map(|w| w.text).collect()
        };
        assert_eq!(ended("Well, 3.5 of them. \u{201C}Really?\u{201D} (Yes!) and on"), ["them", "really", "yes"]);
        assert_eq!(ended("\u{5149}\u{308B}\u{3002}\u{5149}"), ["\u{308B}"]);
        assert_eq!(ended("one, two; three - four"), [""; 0]);
        // The mark in a line of its own, and one before anything was said.
        let apart = read("[00:00.000 --> 00:00.100] .\n[00:01.000 --> 00:02.000] one\n[00:02.000 --> 00:02.100] .\n[00:03.000 --> 00:04.000] two");
        assert_eq!(apart.iter().map(|w| w.ends).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn a_sentence_that_is_cut_is_found() {
        // A word every 0.4 s, and the song is heard from one step to another.
        let cut = |text: &str, from: usize, to: usize| {
            let said = words(text, 2.0);
            let placed: Vec<Option<usize>> = said.iter().map(|w| Some((w.at / STEP) as usize)).collect();
            let heard: Vec<bool> = (0..200).map(|k| (from..to).contains(&k)).collect();
            words_cut_off(&said, &placed, &heard)
        };
        let two = "one two three four. five six seven eight.";
        // The first sentence ends at 3.2 s and the second begins at 3.6 s.
        assert_eq!(cut(two, 0, 34), Some((0.0, None)));
        assert_eq!(cut(two, 34, 200), Some((0.0, None)));
        assert_eq!(cut(two, 0, 200), Some((0.0, None)));
        // It goes at 2.6 s, or comes in at 4.2 s. The words on either side of that are too near to be sure.
        let (figure, at) = cut(two, 0, 26).unwrap();
        assert!(figure == 1.0 && at.is_some_and(|at| (at - 2.65).abs() < 0.5), "{figure} at {at:?}");
        let (figure, at) = cut(two, 42, 200).unwrap();
        assert!(figure == 1.0 && at.is_some_and(|at| (at - 4.2).abs() < 0.5), "{figure} at {at:?}");
        // Nothing of it is heard, or nobody knows where a sentence ends.
        assert_eq!(cut(two, 100, 200), None);
        assert_eq!(cut("one two three four five six", 0, 26), None);
        // Forty words without a mark are no sentence.
        assert_eq!(cut(&format!("{}end.", "on ".repeat(40)), 0, 60), None);
        // A long rest ends one without a mark.
        let mut said = words("one two three four. five", 2.0);
        said[2].at += 3.0;
        said[3].at += 3.0;
        said[4].at += 3.0;
        let placed: Vec<Option<usize>> = said.iter().map(|w| Some((w.at / STEP) as usize)).collect();
        let heard: Vec<bool> = (0..200).map(|k| k < 35).collect();
        assert_eq!(words_cut_off(&said, &placed, &heard), Some((0.0, None)));
    }

    #[test]
    fn a_line_that_is_covered_is_found_and_a_missed_word_is_not_a_fault() {
        let wanted = words("one two three four five six seven eight nine ten", 10.0);
        let part = |there: &[Word]| part_lost(&wanted, &mut there.to_vec()).unwrap();
        // Nothing is lost, so there is no second to name.
        assert_eq!(part(&wanted), (0.0, None));
        let (figure, at) = part(&[&wanted[..3], &wanted[7..]].concat());
        assert!((figure - 4.0 / 6.0).abs() < 1e-9 && at.is_some_and(|at| (at - 11.2).abs() < 1e-9), "{figure} at {at:?}");
        assert!((part(&[&wanted[..3], &wanted[4..]].concat()).0 - 1.0 / 6.0).abs() < 1e-9);
        // A little late is the recogniser; three seconds late is another place.
        assert_eq!(part(&words("one two three four five six seven eight nine ten", 10.6)).0, 0.0);
        assert_eq!(part(&words("one two three four five six seven eight nine ten", 13.0)).0, 1.0);
        // A word that is said once in the change is not found twice.
        assert_eq!(part_lost(&words("hey hey", 1.0), &mut words("hey", 1.2)).map(|f| f.0), Some(0.5));
        assert_eq!(part_lost(&words("hey", 1.0), &mut Vec::new()), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_asked_and_its_troubles_are_told() {
        let work = std::env::temp_dir().join(format!("dj-judge-speech-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        let sound = for_speech(&vec![0.1; 40_000]).unwrap();
        assert_eq!((sound.rate(), sound.seconds()), (16_000, 2.0));
        // The file is the last word, which a shell calls $0.
        let ask = |script: &str| Program::new(["sh", "-c", script].map(String::from).to_vec(), work.clone()).write_down(&sound);
        assert_eq!(ask("test -s \"$0\" && echo '[00:01.000 --> 00:02.000] Hello'"), Ok(vec![Word { at: 1.5, text: "hello".into(), ends: false }]));
        assert_eq!(ask("true"), Ok(Vec::new()));
        assert_eq!(ask("echo '[00:00:01.000 --> 00:00:02.000] [Music]'"), Ok(Vec::new()));
        // Times of another style are not silence.
        for (script, why) in [
            ("echo no model >&2; exit 3", "no model"), ("echo hello", "prints no lines"),
            ("echo '00:00:01,200 --> 00:00:01,600'; echo hello", "prints no lines"),
            ("echo '[00:00:01,200 --> 00:00:01,600] hello'", "prints no lines"),
        ] {
            let told = ask(script).unwrap_err().to_string();
            assert!(told.contains(why), "{told}");
        }
        assert!(Program::new(vec!["/nowhere/at-all".into()], work.clone()).write_down(&sound).is_err());
        assert!(std::fs::read_dir(&work).unwrap().next().is_none());
        std::fs::remove_dir_all(&work).unwrap();
    }
}
