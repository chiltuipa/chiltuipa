//! The library's index cuts "One's" into "one" and "s" (#281): three lines of a listener found "Nothing here"
//! though the music was there. A small library of made-up songs, the lines typed as they were.
mod common;

use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;

fn small(root: &Path) {
    for (artist, album, title) in [
        ("Mixed Tapes", "Walk Of Nine", "Day Tripper"),
        ("Brass Band", "Blue Hall", "This One's For Blanton"),
        ("Hawk Singers", "Forum Night", "Life's Been Good"),
        ("Dale Walsh", "Plain Roads", "Other Song"),
        ("Dale Walsh", "Plain Roads", "Third Song"),
        ("Mic Crew", "Turntables", "Three MC's And One DJ (Remastered 2009)"),
        ("Djo", "Decider", "Three Hours"),
        ("DJ Jazzy Jeff", "Mixes", "One Night"),
        ("Three Mcs", "Rhymes", "Mic Check"),
    ] {
        let folder = root.join(artist).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        common::tiny_wav(&folder.join(format!("01 {title}.wav")), &[("TIT2", title), ("TPE1", artist), ("TPE2", artist), ("TALB", album), ("TYER", "2001"), ("TRCK", "1")]);
    }
}

fn typed(line: &str) -> String {
    let mut app = app(false, false);
    for c in format!("/{line}").chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let mut screen = String::new();
    for _ in 0..40 {
        screen = settle(&mut app, 110, 40);
        if !screen.contains("Searching") && (screen.contains("Songs") || screen.contains("Nothing") || screen.contains("Artists")) {
            std::thread::sleep(std::time::Duration::from_millis(300));
            screen = settle(&mut app, 110, 40);
            break;
        }
    }
    screen
}

#[test]
fn the_three_lines_find_their_songs_and_the_last_ends_with_the_artist_and_not_an_empty_page() {
    let _turn = turn_with(small);
    let a = typed("daytripper");
    assert!(a.contains("Day Tripper"), "{a}");
    let b = typed("this ones for blanton");
    assert!(b.contains("This One's For Blanton"), "{b}");
    let c = typed("dale walsh lifes been good");
    assert!(c.contains("Life's Been Good"), "{c}");
    assert!(c.contains("Dale Walsh"), "{c}");
    assert!(!c.contains("Nothing here"), "{c}");
    let d = typed("day tripper");
    assert!(d.contains("Day Tripper"), "{d}");
}

#[test]
fn a_pasted_text_of_512_characters_is_not_cut_and_joined_in_thousands_of_reads() {
    let _turn = turn_with(small);
    let words: String = (0..100).map(|n| format!("wor{}", n % 10)).collect::<Vec<_>>().join(" ");
    let one: String = "daytripperlifesbeengoodonesforblanton".repeat(13);
    for line in [words, one] {
        assert!(line.chars().count() >= 450 && line.chars().count() <= 512, "{}", line.chars().count());
        let started = std::time::Instant::now();
        let screen = typed(&line);
        assert!(started.elapsed() < std::time::Duration::from_secs(8), "took {:?}", started.elapsed());
        assert!(screen.contains("Nothing"), "{screen}");
    }
}

#[test]
fn a_line_that_names_a_title_with_an_apostrophe_has_that_song_on_top_and_no_artist_of_a_fragment_before_it() {
    let _turn = turn_with(small);
    let screen = typed("three mcs and one dj");
    let at = |w: &str| screen.find(w);
    assert!(screen.contains("Top result"), "{screen}");
    assert!(at("Three MC's And One DJ").unwrap() < at("Djo").unwrap_or(usize::MAX), "{screen}");
    assert!(at("Top result").unwrap() < at("Three MC's And One DJ").unwrap(), "{screen}");
}
