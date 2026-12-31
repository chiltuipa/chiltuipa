//! Where the judge hears a voice in a song with drums, bass and chords, against where one is.
mod common;

use chilpa_chiltuipa_dj_judge::words;
use common::{Song, Voice};

/// Of the seconds with a voice how many were found, of the found ones how many are right, and of the found
/// stretches how many are called spoken.
fn compare(song: &Song) -> (f64, f64, f64) {
    let (truth, found) = (song.words(), words(&song.record()));
    let steps = (song.seconds / 0.01) as usize;
    let within = |t: f64, stretches: &[(f64, f64)]| stretches.iter().any(|s| (s.0..s.1).contains(&t));
    let stretches: Vec<(f64, f64)> = found.iter().map(|s| (s.from, s.to)).collect();
    let (mut there, mut heard, mut both) = (0.0f64, 0.0f64, 0.0);
    for i in 0..steps {
        let t = i as f64 * 0.01;
        let (a, b) = (within(t, &truth), within(t, &stretches));
        there += f64::from(u8::from(a));
        heard += f64::from(u8::from(b));
        both += f64::from(u8::from(a && b));
    }
    let spoken = found.iter().filter(|s| s.spoken).count() as f64 / found.len().max(1) as f64;
    let figures = (both / there.max(1.0), both / heard.max(1.0), spoken);
    println!("{:?} found {:.2}, right {:.2}, spoken {:.2}, {} of {} stretches", song.voice, figures.0, figures.1, figures.2, found.len(), truth.len());
    figures
}

#[test]
fn somebody_who_raps_is_heard_over_the_music() {
    let all = [0.2, 0.12, 0.08].map(|level| compare(&Song { voice: Some((Voice::Rap, 2.0, 28.0, level)), seconds: 30.0, ..Song::new(104.0, 5) }));
    for (found, right, spoken) in all { assert!(found > 0.6 && right > 0.9 && spoken > 0.8); }
}

#[test]
fn a_singer_is_heard_and_does_not_speak() {
    let all = [0.2, 0.12, 0.08].map(|level| compare(&Song { voice: Some((Voice::Sung, 2.0, 28.0, level)), seconds: 30.0, ..Song::new(104.0, 6) }));
    for (found, right, spoken) in all { assert!(found > 0.8 && right > 0.9 && spoken < 0.2); }
}

#[test]
fn drums_bass_and_chords_are_no_voice() {
    let free = Song { tempo: None, drums: false, ..Song::new(0.0, 10) };
    let all = [Song::new(92.0, 7), Song::new(128.0, 8), Song::new(150.0, 9), free].map(|song| {
        let found: f64 = words(&Song { seconds: 30.0, ..song.clone() }.record()).iter().map(|w| w.to - w.from).sum();
        println!("{:?}: {found:.2} s taken for a voice", song.tempo);
        found
    });
    for found in all { assert!(found < 0.6); }
}
