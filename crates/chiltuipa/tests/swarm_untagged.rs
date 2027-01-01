//! A rap record without genres (#466): a Song Swarm from one of its songs goes on with those who sing on it and with the
//! genre these play, brings nothing in that does not fit, and an endless one repeats no song while others are left.
//! Its own program, because the first test of a program decides what the library holds.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, long_wav, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

const RAPPERS: usize = 22;

/// "Doc Tonic" with sixteen songs that have no genre, three rappers and a folk singer as guests on four of them; 22
/// rappers with two songs each and five folk singers, all with a genre.
fn music(root: &Path) {
    let song = |artist: &str, by: &str, album: &str, title: &str, genre: &str| {
        let folder = root.join(by).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        let mut tags = vec![("TIT2", title), ("TPE1", artist), ("TPE2", by), ("TALB", album), ("TYER", "1992")];
        if !genre.is_empty() {
            tags.push(("TCON", genre));
        }
        long_wav(&folder.join(format!("{title}.wav")), &tags);
    };
    for n in 1..=16 {
        let guest = match n {
            2..=4 => format!("Doc Tonic feat. Rhymer {n:02}"),
            5 => "Doc Tonic feat. Folk Singer 05".to_string(),
            _ => "Doc Tonic".to_string(),
        };
        song(&guest, "Doc Tonic", "The Tonic", &format!("Tonic {n:02}"), "");
    }
    for n in 1..=RAPPERS {
        for part in ["One", "Two"] {
            song(&format!("Rhymer {n:02}"), &format!("Rhymer {n:02}"), &format!("Rhymes {part}"), &format!("Verse {n:02} {part}"), "Rap");
        }
    }
    for n in 1..=5 {
        song(&format!("Folk Singer {n:02}"), &format!("Folk Singer {n:02}"), "Fields", &format!("Field {n:02}"), "Folk");
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

fn titles(app: &mut App) -> Vec<String> {
    match &app.page().rows {
        Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some(row.title.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn a_record_without_a_genre_goes_on_with_what_its_guests_play() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":search Tonic 01\n");
    settle(&mut app, 100, 24);
    for _ in 0..3 {
        press(&mut app, ":swarm 25\n");
        let page = settle(&mut app, 100, 24);
        let list = titles(&mut app);
        assert_eq!((list.len(), list[0].as_str()), (25, "Tonic 01"), "{page}");
        assert!(list.iter().all(|t| t.starts_with("Tonic") || t.starts_with("Verse")), "{list:?}");
        assert!(!page.contains("Reading the library"), "{page}");
        press(&mut app, ":search Tonic 01\n");
        settle(&mut app, 100, 24);
    }
}

#[test]
fn an_endless_swarm_repeats_no_song_while_others_that_fit_are_left() {
    let _turn = turn_with(music);
    let mut app = app(true, false);
    press(&mut app, ":swarm tonic 01\n");
    let end = Instant::now() + Duration::from_secs(30);
    while !app.now.playing || !app.play_running() {
        app.tick();
        assert!(Instant::now() < end, "it never played: {}", app.notice);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Two more ticks, so that the window knows its own first song before it goes.
    app.tick();
    app.tick();
    // A window that leaves queues a day of songs: first all that fit, then the same again.
    app.play_leave();
    let queue: Vec<String> = app.api.queue_rows().into_iter().map(|row| row.title).collect();
    assert!(queue.iter().all(|t| t.starts_with("Tonic") || t.starts_with("Verse")), "{queue:?}");
    let different: HashSet<&String> = queue.iter().collect();
    assert!(different.len() > 40, "only {} songs: {queue:?}", different.len());
    let first: HashSet<&String> = queue[..different.len()].iter().collect();
    assert_eq!(first.len(), different.len(), "a song came again while others were left: {queue:?}");
}
