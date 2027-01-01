//! Whether a voice that is laid over the other song can still be understood: a speech recogniser listens too.
//!
//! The judge brings no recogniser and no model. It asks a program of the user what is said on the records and what is
//! said in the change, and compares. Where the recogniser writes a word down from the record alone, and no longer
//! from the change, the other song covers it. The words themselves are never printed.
use crate::share::{Shares, STEP};
use crate::take::{resample, RATE};
use crate::{wav, Case, Error, Result, Take};
use std::collections::VecDeque;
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

/// Something that was said, and when, in seconds of the sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub at: f64,
    pub text: String,
}

/// Writes down what is said. A test puts something in its place that needs no model.
pub trait Recogniser {
    /// It is asked for the change first, and then for the songs whose voice lies over the other one.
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
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((from, to, said)) = timed(line) else { continue };
        // "[Music]" and "(applause)" are not said by anybody.
        if said.starts_with(['[', '(']) { continue; }
        let words = split(said);
        let each = (to - from) / words.len().max(1) as f64;
        out.extend(words.into_iter().enumerate().map(|(i, text)| Word { at: from + (i as f64 + 0.5) * each, text }));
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

/// Words in small letters without marks. Chinese and Japanese have no spaces: each sign is a word there.
fn split(said: &str) -> Vec<String> {
    let mut words = Vec::new();
    for part in said.split_whitespace() {
        let mut word = String::new();
        for c in part.chars().filter(|c| c.is_alphanumeric()) {
            if ('\u{2E80}'..'\u{AC00}').contains(&c) { words.push(c.to_string()); } else { word.extend(c.to_lowercase()); }
        }
        if !word.is_empty() { words.push(word); }
    }
    words
}

/// The largest part of some words one after the other that was lost in the change, and the second of the first lost one.
pub(crate) fn lost(case: &Case, recogniser: &mut dyn Recogniser) -> Result<Option<(f64, Option<f64>)>> {
    // The song may be so far under the other one that it no longer counts as heard: that is the fault looked for.
    let lies_over = |song: usize, s: &Shares| s.heard(1 - song) && s.middle(song).gain > LEAVES;
    // How long each song speaks over the other one: for most changes the recogniser has nothing to do.
    let over = [0, 1].map(|song| case.shares.iter().enumerate().filter(|(k, s)| {
        let at = case.songs[song].track.at((*k as f64 + 0.5) * STEP);
        lies_over(song, s) && case.voices[song].near(at, 0.0)
    }).count());
    if over == [0, 0] { return Ok(None); }
    let mut there = recogniser.write_down(&for_speech(&case.heard.mono)?)?;
    let mut worst: Option<(f64, Option<f64>)> = None;
    for song in (0..2).filter(|s| over[*s] > 0) {
        let (track, voices) = (&case.songs[song].track, &case.voices[song]);
        // On a note that is held for long a recogniser repeats itself, and its times are wrong. The judge does not
        // take such a note for a voice, so those words are left out here.
        let mut record: VecDeque<Word> = recogniser.write_down(&for_speech(&case.songs[song].heard.mono)?)?.into_iter()
            .filter(|w| voices.near(w.at, 0.3)).collect();
        record.make_contiguous().sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut wanted = Vec::new();
        for (k, shares) in case.shares.iter().enumerate() {
            let (from, to) = (track.at(k as f64 * STEP), track.at((k + 1) as f64 * STEP));
            while record.front().is_some_and(|w| w.at < to) {
                let Some(word) = record.pop_front() else { break };
                if word.at < from || !lies_over(song, shares) { continue; }
                wanted.push(Word { at: (k as f64 + 0.5) * STEP, text: word.text });
            }
        }
        let found = part_lost(&wanted, &mut there);
        if found.is_some_and(|f| worst.is_none_or(|w| f.0 > w.0)) { worst = found; }
    }
    Ok(worst)
}

fn for_speech(mono: &[f32]) -> Result<Take> { Take::new(SPEECH_RATE, 1, resample(mono, RATE, f64::from(SPEECH_RATE))) }

/// Looks for each wanted word in what was heard, near its second. A word that was found is used up.
fn part_lost(wanted: &[Word], there: &mut Vec<Word>) -> Option<(f64, Option<f64>)> {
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
        text.split(' ').enumerate().map(|(i, w)| Word { at: from + i as f64 * 0.4, text: w.into() }).collect()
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
        assert_eq!(ask("test -s \"$0\" && echo '[00:01.000 --> 00:02.000] Hello'"), Ok(vec![Word { at: 1.5, text: "hello".into() }]));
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
