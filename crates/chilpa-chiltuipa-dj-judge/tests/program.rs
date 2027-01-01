//! The program as it is typed: what it prints and with which code it ends.
mod common;

use chilpa_chiltuipa_dj_judge::wav;
use common::{take, Class, Map, Mix, Song, RATE};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn run(words: &[&str], typed: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_chiltuipa-dj-judge")).args(words)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // A program that has ended already reads nothing.
    let _ = child.stdin.take().unwrap().write_all(typed.as_bytes());
    child.wait_with_output().unwrap()
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("dj-judge-program-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn a_change_is_judged_from_files() {
    let folder = folder("judge");
    // A cut from one song to the next, on the beat. The second one has a hole of half a second.
    let gain = |new: bool| Box::new(move |t: f64, _: Class| if (t >= 10.0) == new { 1.0 } else { 0.0 });
    let mix = Mix {
        seconds: 20.0, old: Song::new(120.0, 1), new: Song::new(120.0, 2),
        old_map: Map::new(8.0, 20.0, |_| 1.0), new_map: Map::new(-2.0, 20.0, |_| 1.0),
        old_gain: gain(false), new_gain: gain(true),
    };
    let good = mix.render();
    let mut bad = good.clone();
    bad[RATE as usize * 14..RATE as usize * 29 / 2].fill(0.0);
    let file = |name: &str, take: &chilpa_chiltuipa_dj_judge::Take| {
        let path = folder.join(name);
        std::fs::write(&path, wav::write_16(take)).unwrap();
        path.to_str().unwrap().to_string()
    };
    let (good, bad) = (file("good.wav", &take(good)), file("bad.wav", &take(bad)));
    let (old, new) = (file("old.wav", &mix.old.record()), file("new.wav", &mix.new.record()));
    let sheet = folder.join("sheet.json").to_str().unwrap().to_string();
    std::fs::write(&sheet, r#"{ "version": 1, "changes": [{ "leave": { "begin": 18.0, "end": 18.0 }, "enter": { "after": 0.0, "from": 8.0 } }] }"#).unwrap();

    let out = run(&[&good, "--old", &old, "--new", &new, "--sheet", &sheet], "");
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert_eq!(text.lines().filter(|l| l.starts_with("ok  ")).count(), 13, "{text}");

    let out = run(&[&bad, "--old", &old, "--new", &new], "");
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.lines().any(|l| l.starts_with("FAIL  hole")), "{text}");

    let out = run(&[&good, "--old", &old], "");
    assert_eq!(out.status.code(), Some(2));
    let out = run(&[&good, "--old", &old, "--new", &new, "--change", "0"], "");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("--change needs --sheet"));
    let out = run(&[&sheet, "--old", &old, "--new", &new], "");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("not a WAV file"));
    let _ = std::fs::remove_dir_all(&folder);
}

/// `true` takes the file and makes no sound.
#[cfg(unix)]
#[test]
fn the_blind_test_runs_and_is_counted() {
    let folder = folder("blind");
    let clip = take((0..RATE).map(|i| 0.1 * (f64::from(i) * 0.05).sin()).collect());
    for name in ["a.ours.wav", "a.plain.wav"] { std::fs::write(folder.join(name), wav::write(&clip)).unwrap(); }
    let out = run(&["blind", folder.to_str().unwrap(), "--player", "true"], "n\ng\nn\ng\nn\ne\n");
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let result = folder.join("blind.txt");
    let out = run(&["report", result.to_str().unwrap()], "");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("1 pairs; ours good 1, hurt 0") && text.contains("a judgement needs 20 pairs"), "{text}");
    let _ = std::fs::remove_dir_all(&folder);
}
