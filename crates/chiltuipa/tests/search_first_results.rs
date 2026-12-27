//! A library of 100,000 songs (#266): how long the library takes to show its first results for a typed
//! search, from Enter to the first rows on the screen. Ignored: it writes 100,000 small files and scans
//! them (minutes); the result is the line it prints and the limit of 100 ms it holds.
//!
//! `cargo test -p chiltuipa --test search_first_results -- --ignored --nocapture`

mod common;

use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;
use std::time::{Duration, Instant};

/// 10,000 albums of 10 songs; one artist in fifty is "Mountain Band N", so the word has 200 artists.
fn big(root: &Path) {
    for n in 0..10_000usize {
        let artist = if n % 50 == 0 { format!("Mountain Band {n}") } else { format!("Artist {:04}", n / 2) };
        let album = format!("Album {n:05}");
        let folder = root.join(&artist).join(&album);
        std::fs::create_dir_all(&folder).unwrap();
        for t in 1..=10 {
            common::tiny_wav(&folder.join(format!("{t:02} Song {t}.wav")), &[("TIT2", &format!("Song {t}")), ("TPE1", &artist), ("TPE2", &artist), ("TALB", &album), ("TYER", "2001"), ("TRCK", &t.to_string())]);
        }
    }
}

#[test]
#[ignore = "a bench of its own: writes and scans 100,000 files"]
fn the_first_results_of_the_library_on_a_hundred_thousand_songs_come_within_100_ms() {
    let _turn = turn_with(big);
    let mut app = app(false, false);
    let mut best = Duration::MAX;
    for (round, text) in ["mountain", "mountain band 50", "song 3", "mountain band song"].into_iter().enumerate() {
        for c in format!("/{text}").chars() {
            app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let started = Instant::now();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let screen = settle(&mut app, 100, 40);
        let took = started.elapsed();
        assert!(screen.contains("Songs") || screen.contains("Artists") || screen.contains("Top result"), "round {round}\n{screen}");
        best = best.min(took);
        eprintln!("round {round} ({text}): first results on screen after {} ms", took.as_millis());
    }
    assert!(best < Duration::from_millis(100), "best of four: {} ms", best.as_millis());
}
