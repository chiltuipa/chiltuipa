//! Compilations are found in small slices between ticks: the list is there at once with the parts
//! apart, the compilations join in as they become known, and the cursor stays on the album it was on.

mod common;

use chilpa_api::Chilpa;
use chiltuipa::app::{App, Item};
use common::{settle, terminal, torn_discs, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// A program whose reading of compilations is slowed to `slice` song rows a tick, stopped at the
/// first tick that shows a list.
fn slow(slice: usize) -> App {
    let mut api = Chilpa::new();
    api.clear_queue();
    let mut app = App::new(api, terminal(true, false), true);
    app.hunt_slice = slice;
    while app.item(0).is_none() {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app
}

fn titles(app: &mut App) -> Vec<(String, String)> {
    (0..app.page().rows.len()).filter_map(|i| app.item(i)).filter_map(|i| if let Item::Album(a) = i { Some((a.title, a.artist)) } else { None }).collect()
}

fn under_cursor(app: &mut App) -> (String, String) {
    let at = app.page().cursor;
    match app.item(at) {
        Some(Item::Album(a)) => (a.title, a.artist),
        other => panic!("no album under the cursor: {other:?}"),
    }
}

/// Three records of one name and year by three artists, each in a folder of its own: a candidate group
/// whose songs must be read (a music server tears compilations like this) that is none, and that the
/// scanner of local files leaves as three albums. `compilations_join.rs` has one that is torn
fn mix_tape(root: &std::path::Path) {
    torn_discs(root);
    for n in 1..=3u32 {
        let (artist, title) = (format!("Solo {n}"), format!("Only {n}"));
        let place = root.join(&artist).join("Mix Tape");
        std::fs::create_dir_all(&place).unwrap();
        common::tiny_wav(&place.join("01 Only.wav"), &[("TIT2", &title), ("TPE1", &artist), ("TPE2", &artist), ("TALB", "Mix Tape"), ("TYER", "2001"), ("TRCK", "1")]);
    }
}

#[test]
fn the_list_is_shown_before_the_reading_is_done_and_stays_as_it_is_when_nothing_joins() {
    let _turn = turn_with(mix_tape);
    let mut app = slow(1);
    assert!(app.hunting(), "the reading of the songs is still on");
    let before = titles(&mut app);
    assert_eq!(before.iter().filter(|(t, _)| t == "Mix Tape").count(), 3, "{before:?}");
    // The cursor on the last album stays on it while the songs are read, slice by slice.
    key(&mut app, KeyCode::End);
    let last = under_cursor(&mut app);
    let mut ticks = 0;
    while app.hunting() {
        app.tick();
        ticks += 1;
        assert_eq!(under_cursor(&mut app), last);
    }
    assert!(ticks >= 2, "{ticks} slices");
    assert_eq!(titles(&mut app), before, "the three records are not a compilation");
}

#[test]
fn the_order_in_which_compilations_become_known_does_not_change_the_list() {
    let _turn = turn_with(mix_tape);
    let mut lists = Vec::new();
    for slice in [1, 2, 3, 1000] {
        let mut app = slow(slice);
        settle(&mut app, 110, 30);
        lists.push(titles(&mut app));
    }
    assert!(lists.windows(2).all(|w| w[0] == w[1]), "{lists:?}");
    assert_eq!(lists[0].iter().filter(|(_, a)| a == "Various Artists").count(), 2);
}
