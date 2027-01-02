//! A set made song by song: the files meet on the exact sample, whichever of them follows.
mod common;

use chilpa_chiltuipa_dj_stream::set::{Entry, Made, Models, SetMaker, Sound};
use chilpa_chiltuipa_dj_stream::{AudioSource, FileSource, ReadState, SampleOut};
use common::{max_step, temp_dir, write_wav_i16};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const RATE: u32 = 44_100;

/// A song without an end that is worth hearing: a tone that is never the same twice, loud to the last sample.
fn song(dir: &Path, name: &str, seconds: f64, hz: f64, amp: f64) -> PathBuf {
    let frames = (f64::from(RATE) * seconds) as usize;
    let samples: Vec<f64> = (0..frames)
        .flat_map(|i| {
            let t = i as f64 / f64::from(RATE);
            let s = (t * (hz + t * 3.0) * std::f64::consts::TAU).sin() * amp;
            [s, s * 0.7]
        })
        .collect();
    let path = dir.join(name);
    write_wav_i16(&path, RATE, 2, &samples);
    path
}

fn read(path: &Path) -> Vec<f64> {
    let mut source = FileSource::open(path).unwrap();
    let (mut all, mut buffer) = (Vec::new(), vec![0.0; 8192]);
    while let ReadState::Frames(n) = source.read_frames(&mut buffer) {
        if n == 0 { break; }
        all.extend_from_slice(&buffer[..n * 2]);
    }
    all
}

fn entry(id: u64, file: &Path) -> Entry { Entry { id, file: file.to_path_buf(), title: format!("Song {id}"), ..Entry::default() } }

fn maker(dir: &Path, stop: &Arc<AtomicBool>) -> SetMaker {
    SetMaker::new(dir.to_path_buf(), Sound { rate: RATE, sample: SampleOut::I16 }, Models::default(), stop.clone())
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn whole(made: &Made) -> Vec<f64> {
    let mut all = read(&made.song.file);
    all.extend(made.tail.iter().flat_map(|tail| read(&tail.file)));
    all
}

#[test]
fn a_song_and_its_tail_are_the_song() {
    let dir = temp_dir("set-tail");
    // The second is softer, so it is not turned down and its samples are its own.
    let (a, b) = (song(&dir, "a.wav", 20.0, 220.0, 0.5), song(&dir, "b.wav", 20.0, 330.0, 0.4));
    let mut set = maker(&dir, &Arc::default());
    set.as_loud_as(&a);
    set.begin(entry(1, &a)).unwrap();
    let first = set.make(Some(entry(2, &b))).unwrap();
    let last = set.make(None).unwrap();
    assert!((first.id, first.kind) == (1, None) && first.tail.is_some() && (last.id, &last.tail) == (2, &None) && last.kind.is_some());
    assert!(whole(&first) == read(&a), "the first song is not what it was");

    // The next song's file goes on where the first one's ended: the old song first, then nothing but the new one.
    let (mixed, old, new) = (read(&last.song.file), read(&a), read(&b));
    let cut = read(&first.song.file).len();
    assert_eq!(mixed[..8], old[cut..cut + 8]);
    // The change begins right there, so the old song is not the same any more, but there is no click: no step is
    // larger than the largest one of the song itself.
    let joined = [&old[cut - 2000..cut], &mixed[..2000]].concat();
    let (step, own) = (max_step(&joined, 2, 0, 2000), max_step(&old[cut - 2000..cut + 2000], 2, 0, 2000));
    assert!(step < own * 1.1, "a step of {step}, in the song {own}");
    assert_eq!(mixed[mixed.len() - 2000..], new[new.len() - 2000..]);
    // And each second of the files is told as the right place.
    let tail = first.tail.as_ref().unwrap();
    assert_eq!(first.song.place(3.0), 3.0);
    assert!((tail.place(1.0) - (cut / 2) as f64 / f64::from(RATE) - 1.0).abs() < 1e-6);
    assert!((last.song.place(last.song.seconds) - 20.0).abs() < 0.001, "{last:?}");
    assert_eq!(last.song.second(5.0).map(|s| last.song.place(s)), Some(5.0));
    assert_eq!(first.song.second(19.99), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_album_is_joined_as_it_is_on_the_record() {
    let dir = temp_dir("set-album");
    let (a, b) = (song(&dir, "a.wav", 12.0, 220.0, 0.4), song(&dir, "b.wav", 12.0, 330.0, 0.8));
    let on = |number, file| Entry { album: Some((7, number)), ..entry(number.into(), file) };
    let mut set = maker(&dir, &Arc::default());
    set.as_loud_as(&a);
    set.begin(on(1, &a)).unwrap();
    let first = set.make(Some(on(2, &b))).unwrap();
    let second = set.make(None).unwrap();
    assert_eq!(first.tail, None);
    assert!(read(&first.song.file) == read(&a) && read(&second.song.file) == read(&b), "the louder song keeps its loudness");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_louder_song_is_made_as_loud_as_the_one_before() {
    let dir = temp_dir("set-loud");
    let (soft, loud) = (song(&dir, "a.wav", 12.0, 220.0, 0.2), song(&dir, "b.wav", 12.0, 220.0, 0.8));
    let mut set = maker(&dir, &Arc::default());
    set.as_loud_as(&soft);
    set.begin(entry(1, &loud)).unwrap();
    let made = set.make(None).unwrap();
    let most = read(&made.song.file).into_iter().fold(0.0, f64::max);
    assert!((0.19..0.21).contains(&most), "{most}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_cannot_be_read_or_is_stopped_is_told() {
    let dir = temp_dir("set-broken");
    let a = song(&dir, "a.wav", 12.0, 220.0, 0.4);
    let broken = dir.join("broken.flac");
    std::fs::write(&broken, b"no music").unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let mut set = maker(&dir, &stop);
    assert!(set.begin(entry(1, &broken)).is_err());
    set.begin(entry(1, &a)).unwrap();
    // The set is still at its song, and can end there.
    assert!(set.make(Some(entry(2, &broken))).is_err());
    assert_eq!(set.current().map(|e| e.id), Some(1));
    stop.store(true, Ordering::Relaxed);
    assert!(set.make(None).is_err());
    assert_eq!(names(&dir), ["a.wav", "broken.flac"], "what was begun is not left behind");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_that_is_there_is_not_written_over() {
    let dir = temp_dir("set-there");
    let (a, b) = (song(&dir, "a.wav", 12.0, 220.0, 0.4), song(&dir, "b.wav", 12.0, 330.0, 0.4));
    let first = |set: &mut SetMaker, song: &Path| {
        set.begin(entry(1, song)).unwrap();
        set.make(Some(entry(2, &b)))
    };
    let made = first(&mut maker(&dir, &Arc::default()), &a).unwrap();
    let (song_file, tail_file) = (made.song.file, made.tail.unwrap().file);
    let (song, tail) = (std::fs::read(&song_file).unwrap(), std::fs::read(&tail_file).unwrap());
    // Another maker in the same folder counts from one again.
    assert!(first(&mut maker(&dir, &Arc::default()), &b).is_err());
    assert!(std::fs::read(&song_file).unwrap() == song && std::fs::read(&tail_file).unwrap() == tail);
    // And when only the second file cannot be written, the first one goes again.
    std::fs::remove_file(&song_file).unwrap();
    assert!(first(&mut maker(&dir, &Arc::default()), &b).is_err());
    assert!(!song_file.exists() && std::fs::read(&tail_file).unwrap() == tail);
    let _ = std::fs::remove_dir_all(dir);
}
