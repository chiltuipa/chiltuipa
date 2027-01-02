//! The clips of a blind test: what is in each file, and what is refused.
mod common;

use chilpa_chiltuipa_dj_stream::{look_file, pairs, Error, LookOptions};
use common::{goertzel_pair, synth_song, temp_dir, write_wav_i16};
use std::path::Path;
use std::process::Command;

const RATE: u32 = 22_050;

/// The left channel of a 16 bit stereo file as `WavSink` writes it.
fn left(path: &Path) -> Vec<f64> {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!((&bytes[..4], &bytes[36..40]), (&b"RIFF"[..], &b"data"[..]));
    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), RATE);
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize, bytes.len() - 44);
    bytes[44..].as_chunks::<4>().0.iter().map(|f| f64::from(i16::from_le_bytes([f[0], f[1]])) / 32_768.0).collect()
}

fn frame(seconds: f64) -> usize { (seconds * f64::from(RATE)).round() as usize }

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

/// `part` is a piece of `song` from `at` on, as loud as it is or by one factor louder or quieter.
fn is_piece(part: &[f64], song: &[f64], at: usize) {
    let song = &song[at..at + part.len()];
    let gain = part.iter().zip(song).map(|(a, b)| a * b).sum::<f64>() / song.iter().map(|s| s * s).sum::<f64>();
    assert!(gain > 0.2, "{gain}");
    let off = part.iter().zip(song).map(|(a, b)| (a - gain * b).abs()).fold(0.0, f64::max);
    assert!(off < 2e-4, "off by {off} at a gain of {gain}");
}

#[test]
fn each_two_neighbours_give_two_clips_and_their_records() {
    let dir = temp_dir("pairs");
    let tones = [(120.0, 440.0), (100.0, 660.0), (90.0, 880.0)];
    let mut files = Vec::new();
    for (n, (tempo, tone)) in tones.into_iter().enumerate() {
        let path = dir.join(format!("song {n}.wav"));
        write_wav_i16(&path, RATE, 2, &synth_song(RATE, 50.0, tempo, tone, 0.6));
        files.push(path.to_str().unwrap().to_string());
    }
    let folder = dir.join("blind");
    let out = Command::new(env!("CARGO_BIN_EXE_chiltuipa-dj")).arg("pairs").args(&files).arg("-o").arg(&folder).output().unwrap();
    let told = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success() && told.starts_with("2 pair(s) in "), "{told}");
    let all = ["01.new.wav", "01.old.wav", "01.ours.wav", "01.plain.wav", "02.new.wav", "02.old.wav", "02.ours.wav", "02.plain.wav", "pairs.txt"];
    assert_eq!(names(&folder), all);
    let list = std::fs::read_to_string(folder.join("pairs.txt")).unwrap();
    assert!(list.lines().count() == 2 && list.starts_with(&format!("01\t{}\t{}\t", files[0], files[1])), "{list}");

    for n in 0..2 {
        let (old, new) = (left(Path::new(&files[n])), left(Path::new(&files[n + 1])));
        let [ours, plain, old_part, new_part] = ["ours", "plain", "old", "new"].map(|w| left(&folder.join(format!("0{}.{w}.wav", n + 1))));
        let notes = [n, n + 1].map(|i| look_file(Path::new(&files[i]), &LookOptions::default()).unwrap().marks);
        let (end, from) = (notes[0].last_sound.unwrap().time, notes[1].first_sound.unwrap().time);

        // 10 s of the old song, 10 s of both, 10 s of the new one, each where it belongs.
        assert!(plain.len().abs_diff(frame(30.0)) <= 1, "{}", plain.len());
        is_piece(&plain[..frame(9.99)], &old, frame(end - 20.0));
        is_piece(&plain[frame(20.01)..frame(29.9)], &new, frame(from + 20.01) - frame(10.0));
        let (a, b) = goertzel_pair(&plain[frame(14.5)..frame(15.5)], 1, f64::from(RATE), tones[n].1, tones[n + 1].1);
        assert!((0.3..3.0).contains(&(a / b)), "in the middle both are as loud: {a} {b}");

        // Ours begins with the old song and ends with the new one, whatever the change is.
        let second = |clip: &[f64]| goertzel_pair(clip, 1, f64::from(RATE), tones[n].1, tones[n + 1].1);
        let (begins, ends) = (second(&ours[..frame(4.0)]), second(&ours[ours.len() - frame(4.0)..]));
        assert!(begins.0 > 100.0 * begins.1 && ends.1 > 100.0 * ends.0, "{begins:?} {ends:?}");

        // The records are as they are, and what the plain clip is made of is in them.
        assert!(old_part.len() > frame(20.0) && new_part.len() > frame(20.0));
        is_piece(&old_part, &old, old.len() - old_part.len());
        is_piece(&new_part, &new, 0);
    }

    // What is in the folder stays as it is.
    let Err(Error::Args(why)) = pairs::make(&files, &folder, &LookOptions::default()) else { panic!("it is not empty") };
    assert!(why.contains("is not empty"), "{why}");
    assert_eq!(std::fs::read_to_string(folder.join("pairs.txt")).unwrap(), list);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_song_that_is_too_short_leaves_its_pairs_out() {
    let dir = temp_dir("pairs-short");
    let mut files = Vec::new();
    for (n, seconds) in [40.0, 40.0, 8.0].into_iter().enumerate() {
        let path = dir.join(format!("{n}.wav"));
        write_wav_i16(&path, RATE, 2, &synth_song(RATE, seconds, 110.0, 300.0 + 100.0 * n as f64, 0.6));
        files.push(path.to_str().unwrap().to_string());
    }
    let folder = dir.join("blind");
    let pairs = pairs::make(&files, &folder, &LookOptions::default()).unwrap();
    assert_eq!(pairs.made, ["01"]);
    assert!(matches!(&pairs.left_out[..], [(name, Error::Args(why))] if name == "02" && why.contains("too short")), "{:?}", pairs.left_out);
    assert_eq!(names(&folder), ["01.new.wav", "01.old.wav", "01.ours.wav", "01.plain.wav", "pairs.txt"]);

    let none = dir.join("none");
    assert!(matches!(pairs::make(&files[..1], &none, &LookOptions::default()), Err(Error::Args(_))));
    assert!(!none.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
