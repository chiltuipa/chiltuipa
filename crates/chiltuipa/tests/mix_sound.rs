//! Song Swarm by sound: what Chilpa's Moods heard says which songs are alike. Its own program, because the first test of
//! a program decides what the library holds.

mod common;

use chiltuipa::app::{App, Item, Rows};
use common::{app, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Forty songs without a genre, each by another artist on a record of its own: nothing but the sound ties two of them.
fn strangers(root: &Path) {
    for n in 0..40 {
        let (artist, album) = (format!("Stranger {n:02}"), format!("Distance {n:02}"));
        let folder = root.join(&artist);
        std::fs::create_dir_all(&folder).unwrap();
        let title = format!("Far song {n:02}");
        common::long_wav(&folder.join("1 song.wav"), &[("TIT2", title.as_str()), ("TPE1", artist.as_str()), ("TPE2", artist.as_str()), ("TALB", album.as_str()), ("TRCK", "1")]);
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn sqlite(library: &Path, sql: &str) -> String {
    let mut child = Command::new("sqlite3").arg("-batch").arg("-bail").arg("-cmd").arg(".timeout 10000").arg(library)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().expect("the sqlite3 program is needed for this test");
    child.stdin.take().unwrap().write_all(sql.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A vector as Moods keeps it (1280 numbers of two bytes): the further `away`, the less it sounds like the one at 0.
fn heard(away: f32) -> String {
    let long = (1.0 + away * away).sqrt();
    let mut vector = vec![0i16; 1280];
    (vector[0], vector[1]) = ((30_000.0 / long) as i16, (30_000.0 * away / long) as i16);
    vector.iter().flat_map(|x| x.to_le_bytes()).map(|byte| format!("{byte:02x}")).collect()
}

/// The songs of the open list with why each is there, without the one it started from.
fn swarm(app: &mut App) -> Vec<(String, String)> {
    press(app, ":search Far song 00\n");
    settle(app, 120, 24);
    press(app, ":swarm 12\n");
    let page = settle(app, 120, 24);
    let Rows::Mixed(items) = &app.page().rows else { panic!("no list\n{page}") };
    let picks: Vec<(String, String)> = items.iter().filter_map(|i| if let Item::Pick { row, why, .. } = i { Some((row.title.clone(), why.clone())) } else { None }).collect();
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    picks.into_iter().filter(|(title, _)| title != "Far song 00").collect()
}

#[test]
#[cfg_attr(windows, ignore = "needs the sqlite3 program")]
fn what_moods_heard_brings_in_the_songs_that_sound_alike_and_no_others() {
    let _turn = turn_with(strangers);
    let mut app = app(true, false);
    let before = swarm(&mut app);
    assert!(before.iter().all(|(_, why)| !why.contains("Sounds like it")), "nothing was heard yet: {before:?}");

    // Every song of the library is heard; 07 and 31 are the nearest to 00, and two in forty are near.
    let library = chilpa_dirs::data().join("library.db");
    let songs = sqlite(&library, "SELECT id || '|' || title FROM tracks WHERE title LIKE 'Far song %';");
    assert_eq!(songs.lines().count(), 40, "{songs}");
    let mut sql = String::from("BEGIN;");
    for line in songs.lines() {
        let (id, title) = line.split_once('|').unwrap();
        let n: f32 = title.trim_start_matches("Far song ").parse().unwrap();
        let away = match n as u32 { 0 => 0.0, 7 => 0.01, 31 => 0.02, _ => 1.0 + n };
        sql += &format!(
            "INSERT INTO sonic_results SELECT id, 'test', 1, duration_ms, 0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 1, x'{}' FROM tracks WHERE id = {id};",
            heard(away)
        );
    }
    sqlite(&library, &(sql + "COMMIT;"));

    let after = swarm(&mut app);
    let alike: Vec<&str> = after.iter().filter(|(_, why)| why.contains("Sounds like it")).map(|(title, _)| title.as_str()).collect();
    assert!(alike.contains(&"Far song 07") && alike.contains(&"Far song 31"), "{after:?}");
    assert_eq!(alike.len(), 2, "{after:?}");
}
