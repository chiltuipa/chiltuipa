//! A record in several editions whose shown edition has no cover takes the cover of another edition:
//! the nearest year first, then the best quality; an edition's own cover, a chosen one included, always wins;
//! with no cover in any edition the place still says "no cover".

mod common;

use common::{app, editions, settle, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut chiltuipa::app::App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

struct TempFile(std::path::PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn png(name: &str, shade: u8) -> TempFile {
    let file = TempFile(std::env::temp_dir().join(format!("chiltuipa-edition-cover-{}-{name}.png", std::process::id())));
    image::RgbImage::from_pixel(64, 64, image::Rgb([shade, 40, 90])).save(&file.0).unwrap();
    file
}

/// The editions of Elephant, best first, as Chilpa groups them, and the window on the albums list with the cursor on it.
fn on_elephant() -> (chiltuipa::app::App, Vec<i64>) {
    let mut app = app(true, true);
    app.standin_kept = std::time::Duration::ZERO;
    settle(&mut app, 100, 30);
    key(&mut app, KeyCode::Down);
    settle(&mut app, 100, 30);
    let first = (1..40).find(|id| app.api.album(*id).is_some_and(|a| a.title == "Elephant")).expect("Elephant");
    let mut ids: Vec<i64> = app.api.album_versions(first).iter().map(|v| v.id).collect();
    assert_eq!(ids.len(), 3, "three editions");
    // The card under the cursor is the one that is shown; it comes first.
    let cursor = app.page().cursor;
    let shown = match app.item(cursor) { Some(chiltuipa::app::Item::Album(a) | chiltuipa::app::Item::Found { album: a, .. }) => a.id, other => panic!("not a record: {other:?}") };
    ids.retain(|id| *id != shown);
    ids.insert(0, shown);
    (app, ids)
}

fn beside_path(app: &mut chiltuipa::app::App) -> String {
    settle(app, 100, 30);
    app.beside().0
}

#[test]
fn the_best_edition_without_a_cover_shows_the_cover_of_another_edition() {
    let _turn = turn_with(editions);
    let (mut app, ids) = on_elephant();
    let (best, cd) = (ids[0], ids[1]);
    // Only the second edition has a cover.
    assert!(app.api.album(best).unwrap().artwork_path.is_empty());
    let cd_png = png("cd", 200);
    assert!(app.api.choose_album_art(cd, Some(&cd_png.0)));
    app.api.library_changed();
    let own = app.api.album(cd).unwrap().artwork_path;
    assert!(!own.is_empty());
    // The list (the cursor on the record) and its page both draw the stand-in.
    let shown = beside_path(&mut app);
    assert_eq!(shown, own, "the list shows no cover of the other edition");
    assert!(app.drawn.iter().any(|(path, _)| *path == own), "the cover is not drawn: {:?}", app.drawn);
    // Nothing was written to the best edition.
    assert!(app.api.album(best).unwrap().artwork_path.is_empty());
}

#[test]
fn an_edition_s_own_cover_wins_and_a_record_with_no_cover_says_so() {
    let _turn = turn_with(editions);
    let (mut app, ids) = on_elephant();
    let none = beside_path(&mut app);
    assert!(none.is_empty(), "a cover from nowhere: {none}");
    assert!(settle(&mut app, 100, 30).contains("no cover"));
    // The shown edition has a cover chosen by hand, and another edition one too: the first stays.
    let best_png = png("best", 100);
    let other_png = png("other", 220);
    assert!(app.api.choose_album_art(ids[0], Some(&best_png.0)));
    assert!(app.api.choose_album_art(ids[1], Some(&other_png.0)));
    app.api.library_changed();
    let own = app.api.album(ids[0]).unwrap().artwork_path;
    assert!(!own.is_empty());
    assert_eq!(beside_path(&mut app), own);
}
