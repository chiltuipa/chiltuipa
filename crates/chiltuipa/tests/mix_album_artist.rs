//! Song Swarm over albums whose songs name the musicians and whose album names the artist (#464): the album artist of
//! the files reaches the limits. Its own program, because the first test of a program decides what the library holds.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;

/// Five records of Jeff Bright with two songs each, credited to musicians in changing order, and fourteen
/// others with one song.
fn musicians(root: &Path) {
    let song = |artist: &str, by: &str, album: &str, track: &str, title: &str| {
        let folder = root.join(by).join(album);
        std::fs::create_dir_all(&folder).unwrap();
        let tags = [("TIT2", title), ("TPE1", artist), ("TPE2", by), ("TALB", album), ("TCON", "Blues Rock"), ("TYER", "1989"), ("TRCK", track)];
        common::long_wav(&folder.join(format!("{track} song.wav")), &tags);
    };
    let orders = ["Dan Garnet, Steve Barrow", "Steve Barrow, Dan Garnet", "Jay Burnside, Dan Garnet", "Barry Desmond, Jay Burnside", "Steve Barrow, Jay Burnside"];
    for n in 0..10 {
        song(orders[n % 5], "Jeff Bright", &format!("Bright {}", n / 2), &(n % 2 + 1).to_string(), &format!("Bright song {n}"));
    }
    for n in 0..14 {
        let name = format!("Harbor Band {n}");
        song(&name, &name, &format!("Harbor {n}"), "1", &format!("Harbor song {n}"));
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

#[test]
fn a_swarm_has_two_songs_of_an_album_artist_and_one_of_an_album() {
    let _turn = turn_with(musicians);
    let mut app = app(true, false);
    for _ in 0..5 {
        press(&mut app, ":search Harbor song 13\n");
        settle(&mut app, 100, 24);
        press(&mut app, ":swarm 12\n");
        let page = settle(&mut app, 100, 24);
        let albums: Vec<String> = match &app.page().rows {
            Rows::Mixed(items) => items.iter().filter_map(|i| if let Item::Pick { row, .. } = i { Some(row.album.clone()) } else { None }).collect(),
            _ => Vec::new(),
        };
        assert_eq!(albums.len(), 12, "{albums:?}\n{page}");
        let bright: Vec<&String> = albums.iter().filter(|a| a.starts_with("Bright")).collect();
        assert!(bright.len() <= 2 && (bright.len() < 2 || bright[0] != bright[1]), "{bright:?}\n{page}");
        press(&mut app, "\u{1b}");
    }
}
