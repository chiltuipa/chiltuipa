//! `chiltuipa-dj-judge`: the judge and the blind test as a console program.
#![forbid(unsafe_code)]

use chilpa_chiltuipa_dj_judge::blind::{self, Listener, Player, Test};
use chilpa_chiltuipa_dj_judge::limits::{self, Judged};
use chilpa_chiltuipa_dj_judge::speech::{self, Recogniser};
use chilpa_chiltuipa_dj_judge::{judge_with, wav, Hint, Take};
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const HELP: &str = "\
chiltuipa-dj-judge CHANGE.wav --old OLD.wav --new NEW.wav [--sheet SHEET.json [--change N]] [--words COMMAND...]
    Listens to a change from one song to the next and prints a line for each check.
    The change begins with the old song alone and ends with the new one alone, 4 s or more each.
    --sheet   a mix sheet that says where in the songs to look; --change N takes its change N, from 0
    --words   a speech recogniser says whether a voice over the other song can be understood, and whether a
              sentence is cut. Everything behind it is its command, so it comes last. It gets a WAV file as its last
              word and prints lines such as [00:00:01.200 --> 00:00:01.600] word
    Exit: 0 every check passed, 1 one failed, 2 there is no verdict.

chiltuipa-dj-judge blind FOLDER [--result FILE] [--player COMMAND]
    Plays the pairs NAME.ours.wav and NAME.plain.wav of a folder without telling which is which, and asks.
    --result  where the answers are kept (default: blind.txt in the folder); one file for each listener
    --player  a program that plays the file it is given (default: the first of pw-play, paplay, aplay, afplay, ffplay)

chiltuipa-dj-judge report FILE...
    Counts the answers of one or more listeners.

chiltuipa-dj-judge limits FOLDER FILE... [--words COMMAND...]
    Judges the clips of the folder by machine, and lays their figures beside the answers in the files: which limit
    parts what people liked from what they did not. Each pair needs its records NAME.old.wav and NAME.new.wav too.

WAV files are 16, 24 or 32 bit, or 32 bit float. This program sends nothing
anywhere; what the COMMAND of --words or --player does with the sound is its own affair.";

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let end = match words.first().map(String::as_str) {
        None | Some("-h" | "--help") => {
            println!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        Some("blind") => blind_test(&words[1..]),
        Some("report") => report(&words[1..]),
        Some("limits") => limits_from_answers(&words[1..]),
        Some(_) => listen(&words),
    };
    end.unwrap_or_else(|e| {
        // A name of a file is in some of these; it cannot move the cursor.
        eprintln!("chiltuipa-dj-judge: {}", e.to_string().replace(|c: char| c.is_control(), "?"));
        ExitCode::from(2)
    })
}

/// The words without a name, and the values of the options that were asked for.
fn options<const N: usize>(words: &[String], names: [&str; N]) -> Result<(Vec<String>, [Option<String>; N]), String> {
    let (mut free, mut values) = (Vec::new(), [const { None }; N]);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match names.iter().position(|n| n == word) {
            Some(i) => values[i] = Some(words.next().ok_or(format!("{word} needs a value"))?.clone()),
            None if word.starts_with("--") => return Err(format!("there is no option {word}; --help tells which there are")),
            None => free.push(word.clone()),
        }
    }
    Ok((free, values))
}

fn load(file: &str) -> Result<Take, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    wav::read(&bytes).map_err(|e| format!("{file}: {e}"))
}

/// A speech recogniser, and the folder for its sound.
struct Ear {
    program: speech::Program,
    _work: Work,
}

/// The words before `--words`, and the recogniser that is named behind it.
fn recogniser(words: &[String]) -> Result<(&[String], Option<Ear>), String> {
    let Some(at) = words.iter().position(|w| w == "--words") else { return Ok((words, None)) };
    let command = words[at + 1..].to_vec();
    if command.is_empty() { return Err("--words needs a command".into()); }
    let work = Work::new(seed()).map_err(|e| e.to_string())?;
    Ok((&words[..at], Some(Ear { program: speech::Program::new(command, work.0.clone()), _work: work })))
}

fn listen(words: &[String]) -> Result<ExitCode, Box<dyn Error>> {
    let (words, mut recogniser) = recogniser(words)?;
    let (free, [old, new, sheet, change]) = options(words, ["--old", "--new", "--sheet", "--change"])?;
    let ([file], Some(old), Some(new)) = (&free[..], old, new) else { return Err("one change, --old and --new are needed; see --help".into()) };
    let number = change.map(|n| n.parse::<usize>()).transpose().map_err(|_| "--change needs a number")?;
    if number.is_some() && sheet.is_none() { return Err("--change needs --sheet".into()); }
    let hint = match sheet {
        Some(sheet) => Some(Hint::from_sheet(&std::fs::read_to_string(&sheet).map_err(|e| format!("{sheet}: {e}"))?, number)?),
        None => None,
    };
    let ear = recogniser.as_mut().map(|ear| &mut ear.program as &mut dyn Recogniser);
    let verdict = judge_with(&load(file)?, &load(&old)?, &load(&new)?, hint, ear)?;
    println!("{verdict}");
    Ok(if verdict.passed() { ExitCode::SUCCESS } else { ExitCode::from(1) })
}

fn report(files: &[String]) -> Result<ExitCode, Box<dyn Error>> {
    if files.is_empty() { return Err("report needs the result files".into()); }
    print!("{}", blind::report(&listeners(files)?));
    Ok(ExitCode::SUCCESS)
}

fn listeners(files: &[String]) -> Result<Vec<(String, Listener)>, String> {
    let read = |file: &String| -> Result<(String, Listener), String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        Ok((file.clone(), Listener::read(&text).ok_or(format!("{file} is not a result of the blind test"))?))
    };
    files.iter().map(read).collect()
}

fn limits_from_answers(words: &[String]) -> Result<ExitCode, Box<dyn Error>> {
    let (words, mut recogniser) = recogniser(words)?;
    let (free, []) = options(words, [])?;
    let [folder, files @ ..] = &free[..] else { return Err("limits needs the folder and the result files; see --help".into()) };
    if files.is_empty() { return Err("limits needs the result files".into()); }
    let listeners: Vec<Listener> = listeners(files)?.into_iter().map(|(_, l)| l).collect();
    let (pairs, _) = blind::pairs(Path::new(folder)).map_err(|e| format!("{folder}: {e}"))?;
    let mut judged = Vec::new();
    // What nobody has answered sets no limit, and judging it takes time.
    for pair in pairs.into_iter().filter(|p| listeners.iter().any(|l| l.answers.contains_key(&p.name))) {
        let mut both = || -> Result<Judged, Box<dyn Error>> {
            let record = |which: &str| load(&format!("{folder}/{}.{which}.wav", pair.name));
            let (old, new) = (record("old")?, record("new")?);
            let mut one = |clip: &Path| -> Result<_, Box<dyn Error>> {
                let ear = recogniser.as_mut().map(|ear| &mut ear.program as &mut dyn Recogniser);
                Ok(judge_with(&load(&clip.to_string_lossy())?, &old, &new, None, ear)?)
            };
            Ok(Judged { ours: one(&pair.ours)?, plain: one(&pair.plain)?, name: pair.name.clone() })
        };
        match both() {
            Ok(both) => judged.push(both),
            Err(e) => eprintln!("{} is left out: {}", pair.name, e.to_string().replace(|c: char| c.is_control(), "?")),
        }
    }
    if judged.is_empty() { return Err("no pair has both an answer and a verdict".into()); }
    print!("{}", limits::report(&judged, &listeners));
    Ok(ExitCode::SUCCESS)
}

fn blind_test(words: &[String]) -> Result<ExitCode, Box<dyn Error>> {
    let (free, [result, player]) = options(words, ["--result", "--player"])?;
    let [folder] = &free[..] else { return Err("blind needs one folder; see --help".into()) };
    let folder = Path::new(folder);
    let (pairs, alone) = blind::pairs(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for name in alone { println!("{name} has only one of its two clips and is left out."); }
    if pairs.is_empty() { return Err("the folder has no pair NAME.ours.wav and NAME.plain.wav".into()); }
    let command = match player {
        Some(player) => vec![player],
        None => find_player().ok_or("no program that plays sound was found; name one with --player")?,
    };
    let seed = seed();
    let work = Work::new(seed)?;
    let result = result.map_or_else(|| folder.join("blind.txt"), PathBuf::from);
    let test = Test { pairs: &pairs, result: &result, work: &work.0, seed };
    blind::run(&test, io::stdin().lock(), io::stdout(), &mut Program { command, playing: None })?;
    Ok(ExitCode::SUCCESS)
}

fn seed() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) }

/// A new folder that is gone at the end.
struct Work(PathBuf);

impl Work {
    fn new(seed: u64) -> io::Result<Work> {
        let folder = std::env::temp_dir().join(format!("chiltuipa-dj-judge-{}-{seed:x}", std::process::id()));
        // Not `create_dir_all`: a folder that is there already is somebody else's.
        private_folder(&folder)?;
        Ok(Work(folder))
    }
}

/// Other accounts of the computer have no business with the sound.
#[cfg(unix)]
fn private_folder(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(folder)
}

/// The folder for temporary files belongs to one account already.
#[cfg(not(unix))]
fn private_folder(folder: &Path) -> io::Result<()> { std::fs::create_dir(folder) }

impl Drop for Work {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// The first program for sound on this computer.
fn find_player() -> Option<Vec<String>> {
    let known: [&[&str]; 5] = [&["pw-play"], &["paplay"], &["aplay", "-q"], &["afplay"], &["ffplay", "-nodisp", "-autoexit", "-loglevel", "error"]];
    let folders: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH")?).collect();
    let there = |name: &str| folders.iter().any(|f| f.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)).is_file());
    known.into_iter().find(|c| there(c[0])).map(|c| c.iter().map(|w| w.to_string()).collect())
}

/// Another program that plays, one file at a time.
struct Program {
    command: Vec<String>,
    playing: Option<Child>,
}

impl Player for Program {
    fn play(&mut self, file: &Path) -> io::Result<()> {
        self.stop();
        let [program, words @ ..] = &self.command[..] else { return Ok(()) };
        let child = Command::new(program).args(words).arg(file).stdin(Stdio::null()).stdout(Stdio::null()).spawn();
        self.playing = Some(child.map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.playing.take() {
            // It may have ended by itself.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) { self.stop(); }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_folder_for_sound_is_for_this_account_alone() {
        let work = Work::new(seed()).unwrap();
        let folder = work.0.clone();
        assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o077, 0);
        drop(work);
        assert!(!folder.exists());
    }
}
