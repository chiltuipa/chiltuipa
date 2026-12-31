//! Album cover discovery (#300): a record without a cover in Chilpa's library finds a front
//! picture one folder below its songs (`Artwork`, `Scans`, `Covers`, ...) off the drawing thread,
//! remembers it in chiltuipa's own cache without writing into Chilpa's library, forgets it when
//! the library gets a cover of its own, and shows the same picture everywhere.

mod common;

use common::{app, level, settle, turn_with, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;

fn save_png(path: &Path, rgb: [u8; 3]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    image::RgbImage::from_pixel(64, 64, image::Rgb(rgb)).save(path).unwrap();
}

fn fixture(root: &Path) {
    // Album 1: starts with no cover at scan time; Extras/ is added before the UI checks.
    let with_sub = root.join("Sub Artist").join("Subfolder Album");
    std::fs::create_dir_all(&with_sub).unwrap();
    level(
        &with_sub.join("1 Opening.wav"),
        10,
        1000,
        &[("TIT2", "Opening"), ("TPE1", "Sub Artist"), ("TPE2", "Sub Artist"), ("TALB", "Subfolder Album"), ("TYER", "2020"), ("TRCK", "1")],
    );

    // Album 2: no cover anywhere (neither beside songs nor in a subfolder).
    let empty = root.join("Empty Artist").join("Bare Album");
    std::fs::create_dir_all(&empty).unwrap();
    level(
        &empty.join("1 Alone.wav"),
        10,
        1000,
        &[("TIT2", "Alone"), ("TPE1", "Empty Artist"), ("TPE2", "Empty Artist"), ("TALB", "Bare Album"), ("TYER", "2021"), ("TRCK", "1")],
    );
}

#[test]
fn subfolder_cover_is_found_off_thread_never_written_to_library_and_forgotten_when_library_gets_one() {
    let _turn = turn_with(fixture);
    let mut app = app(true, true);
    app.standin_kept = std::time::Duration::ZERO;

    let sub_id = (1..40)
        .find(|&id| app.api.album(id).is_some_and(|a| a.title == "Subfolder Album"))
        .expect("Subfolder Album");
    let bare_id = (1..40)
        .find(|&id| app.api.album(id).is_some_and(|a| a.title == "Bare Album"))
        .expect("Bare Album");

    // Place pictures in a subfolder after the library scan so Chilpa's library has no cover for either record.
    let sub_dir = app
        .api
        .album_track_rows(sub_id)
        .into_iter()
        .next()
        .and_then(|row| Path::new(&row.path).parent().map(Path::to_path_buf))
        .expect("sub album dir");
    save_png(&sub_dir.join("Extras").join("back.png"), [10, 10, 10]);
    save_png(&sub_dir.join("Extras").join("cd1.png"), [20, 20, 20]);
    save_png(&sub_dir.join("Extras").join("front.png"), [200, 80, 40]);

    // Neither record has a library cover.
    let sub_lib = app.api.album(sub_id).unwrap().artwork_path;
    assert!(sub_lib.is_empty(), "expected empty library cover for subfolder album, got: {sub_lib}");
    let bare_lib = app.api.album(bare_id).unwrap().artwork_path;
    assert!(bare_lib.is_empty(), "expected empty library cover for bare album, got: {bare_lib}");

    // First call queues lookup off-thread without blocking.
    let _ = app.standin(sub_id, String::new());
    let _ = app.standin(bare_id, String::new());

    // Settle ticks and collects the background worker result.
    let _ = settle(&mut app, 100, 30);
    let found = app.standin(sub_id, String::new());
    assert!(found.ends_with("Extras/front.png") || found.ends_with("Extras\\front.png"), "unexpected cover: {found}");
    assert!(app.standin(bare_id, String::new()).is_empty(), "bare album has no cover anywhere");

    // Nothing was written into Chilpa's library.
    assert!(app.api.album(sub_id).unwrap().artwork_path.is_empty());

    // The picture moves to another folder: the remembered place is looked at again and the new one is shown.
    std::fs::rename(sub_dir.join("Extras"), sub_dir.join("Scans")).unwrap();
    app.album_covers.library_changed();
    let _ = app.standin(sub_id, String::new());
    let _ = settle(&mut app, 100, 30);
    let found = app.standin(sub_id, String::new());
    assert!(Path::new(&found).ends_with("Scans/front.png"), "unexpected cover after the move: {found}");

    // When the library gets a cover of its own, the cached subfolder cover is forgotten and the library's wins.
    let own_png = std::env::temp_dir().join(format!("chiltuipa-own-cover-{}.png", std::process::id()));
    save_png(&own_png, [40, 120, 220]);
    assert!(app.api.choose_album_art(sub_id, Some(&own_png)));
    let _ = std::fs::remove_file(&own_png);
    app.api.library_changed();
    let lib_art = app.api.album(sub_id).unwrap().artwork_path;
    assert!(!lib_art.is_empty());
    assert_eq!(app.standin(sub_id, String::new()), lib_art);
    assert_eq!(app.album_covers.get(sub_id), None, "cached subfolder cover forgotten when library got its own");

    // On Albums page, moving to Bare Album shows "no cover".
    app.key(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
    let _ = settle(&mut app, 100, 30);
    let mut saw_bare_empty = false;
    for _ in 0..4 {
        let (path, title, _) = app.beside();
        if title == "Bare Album" {
            assert!(path.is_empty());
            saw_bare_empty = true;
            break;
        }
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        let _ = settle(&mut app, 100, 30);
    }
    assert!(saw_bare_empty, "did not visit Bare Album on Albums page");
}

#[test]
fn a_folder_that_does_not_answer_holds_covers_up_and_no_page() {
    let _turn = turn_with(fixture);
    let mut app = app(true, true);
    app.standin_kept = std::time::Duration::ZERO;
    let bare_id = (1..40).find(|&id| app.api.album(id).is_some_and(|a| a.title == "Bare Album")).expect("Bare Album");
    let song = app.api.album_track_rows(bare_id).remove(0).path;
    // Taken away again at the end: the music is shared with the other test.
    let extras = common::TempDir::new(Path::new(&song).parent().unwrap().join("Extras"));
    save_png(&extras.join("front.png"), [200, 80, 40]);

    // The disk does not answer until it is told to.
    let (answer, held) = std::sync::mpsc::channel::<()>();
    assert!(app.disk.submit(move || {
        let _ = held.recv();
    }));
    app.album_covers.library_changed();
    assert!(app.standin(bare_id, String::new()).is_empty());
    app.tick();

    // Another page opens and shows its rows all the same.
    app.run("nav.search", &serde_json::json!({"argument": "Lantern", "target": "local"}));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        app.tick();
        let rows = app.page().rows.len();
        if (0..rows).any(|at| matches!(app.item(at), Some(chiltuipa::app::Item::Track { row, .. }) if row.title == "Lantern")) {
            break;
        }
        assert!(std::time::Instant::now() < until, "the page waits for the folder");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(app.album_covers.get(bare_id), None, "the look at the folder was held");

    answer.send(()).unwrap();
    wait(&mut app, "the cover of the folder", |app| app.album_covers.get(bare_id).is_some());
}
