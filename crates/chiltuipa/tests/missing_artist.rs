//! On an album page, a song with a placeholder artist tag takes the album's
//! artist when the album names one person or band, never "Various Artists",
//! and a song with its own artist keeps it (#285).

mod common;

use chilpa_api::navigation::Screen;
use chiltuipa::app::{App, Item};
use common::{app, playable_wav, settle, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;

fn music(root: &Path) {
    let put = |folder: &str, n: u32, title: &str, artist: &str, by: &str, album: &str| {
        let place = root.join(folder);
        std::fs::create_dir_all(&place).unwrap();
        playable_wav(&place.join(format!("{n} {title}.wav")), &[("TIT2", title), ("TPE1", artist), ("TPE2", by), ("TALB", album), ("TRCK", &n.to_string())]);
    };
    // Single-artist album with a placeholder track and a guest track: the guest
    // keeps their name and several_artists stays true so the drawn page shows
    // Miles Davis (not Unknown Artist) on the placeholder row.
    put("solo_mixed", 1, "So What", "Unknown Artist", "Miles Davis", "Solo Mixed");
    put("solo_mixed", 2, "Freddie", "Miles Davis", "Miles Davis", "Solo Mixed");
    put("solo_mixed", 3, "Guest", "John Coltrane", "Miles Davis", "Solo Mixed");
    // Single-artist album where filling the placeholder leaves one artist for
    // the whole album, so the drawn rows stop repeating the name.
    put("solo_same", 1, "Waltz", "Unknown Artist", "Bill Evans", "Solo Same");
    put("solo_same", 2, "Peace", "Bill Evans", "Bill Evans", "Solo Same");
    // Compilation: Various Artists must not replace a placeholder track artist.
    put("mix_set", 1, "Mystery", "Unknown Artist", "Various Artists", "Mix Set");
    put("mix_set", 2, "Known", "Nina Simone", "Various Artists", "Mix Set");
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn open_album(app: &mut App, title: &str) -> (Vec<(String, String)>, String) {
    for c in format!("/album {title}\n").chars() {
        key(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) });
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(25);
    loop {
        settle(app, 129, 29);
        let rows = app.page().rows.len();
        if let Some(at) = (0..rows).find(|&i| app.item(i).is_some_and(|it| matches!(&it, Item::Album(a) if a.title == title))) {
            app.page().cursor = at;
            key(app, KeyCode::Enter);
            wait(app, "album page", |a| a.tabs.current().screen == Screen::Album);
            let screen = settle(app, 129, 29);
            let rows = app.page().rows.len();
            let tracks = (0..rows)
                .filter_map(|i| app.item(i))
                .filter_map(|it| match it {
                    Item::Track { row, .. } => Some((row.title, row.artist)),
                    _ => None,
                })
                .collect();
            return (tracks, screen);
        }
        assert!(std::time::Instant::now() < end, "no {title} in the search");
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[test]
fn album_page_uses_single_album_artist_for_placeholder_tracks_and_keeps_guests() {
    let _turn = common::turn_with(music);
    let mut app = app(true, false);
    let (tracks, screen) = open_album(&mut app, "Solo Mixed");
    assert_eq!(
        tracks,
        [
            ("So What".to_string(), "Miles Davis".to_string()),
            ("Freddie".to_string(), "Miles Davis".to_string()),
            ("Guest".to_string(), "John Coltrane".to_string()),
        ]
    );
    let line = |title: &str| screen.lines().find(|l| l.contains(title)).unwrap_or_else(|| panic!("no {title}\n{screen}"));
    assert!(line("So What").contains("Miles Davis") && !line("So What").contains("Unknown Artist"), "{screen}");
    assert!(line("Guest").contains("John Coltrane"), "{screen}");
}

#[test]
fn album_page_hides_repeated_artist_once_placeholder_takes_single_album_artist() {
    let _turn = common::turn_with(music);
    let mut app = app(true, false);
    let (tracks, screen) = open_album(&mut app, "Solo Same");
    assert_eq!(
        tracks,
        [
            ("Waltz".to_string(), "Bill Evans".to_string()),
            ("Peace".to_string(), "Bill Evans".to_string()),
        ]
    );
    let line = |title: &str| screen.lines().find(|l| l.contains(title)).unwrap_or_else(|| panic!("no {title}\n{screen}"));
    assert!(!line("Waltz").contains("Unknown Artist") && !line("Waltz").contains("Bill Evans"), "{screen}");
}

#[test]
fn compilation_album_page_does_not_replace_placeholder_with_various_artists() {
    let _turn = common::turn_with(music);
    let mut app = app(true, false);
    let (tracks, screen) = open_album(&mut app, "Mix Set");
    assert_eq!(
        tracks,
        [
            ("Mystery".to_string(), "Unknown Artist".to_string()),
            ("Known".to_string(), "Nina Simone".to_string()),
        ]
    );
    let line = |title: &str| screen.lines().find(|l| l.contains(title)).unwrap_or_else(|| panic!("no {title}\n{screen}"));
    assert!(line("Mystery").contains("Unknown Artist") && !line("Mystery").contains("Various Artists"), "{screen}");
    assert!(line("Known").contains("Nina Simone"), "{screen}");
}
