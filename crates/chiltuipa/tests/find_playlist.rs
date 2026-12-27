//! Finding a playlist by name: the group "Playlists" of the search page, and the list of playlists narrowed
//! by words (`:playlists WORDS`, and `F` while the words are typed). On ratatui's test backend over a real
//! facade and library; the playlists are the listener's own and one of Chilpa's smart ones.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, '\u{8}' => KeyCode::Backspace, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn shows(screen: &str, words: &[&str]) {
    for word in words {
        assert!(screen.contains(word), "{word:?} is not on\n{screen}");
    }
}

fn absent(screen: &str, words: &[&str]) {
    for word in words {
        assert!(!screen.contains(word), "{word:?} is on\n{screen}");
    }
}

/// Own playlists, many, and one smart playlist.
fn playlists(app: &mut App) {
    for name in ["Lo-Fi Hip-Hop Beats", "Evening Jazz", "Road Trip", "Hip Hop Classics"] {
        press(app, &format!(":playlist new {name}\n"));
        settle(app, 100, 30);
    }
    let rules = r#"{"version":1,"root":{"match_mode":"all","rules":[{"kind":"condition","field":"artist","op":"is","value":{"type":"text","value":"Anna Bell"}}]},"sort":{"field":"title"}}"#;
    let said = app.api.save_smart_list(0, "Lo Fi Anna", "", rules);
    assert!(said.contains(r#""error":"""#) || said.contains(r#""error": """#), "{said}");
}

#[test]
fn the_search_page_has_a_group_playlists_with_the_playlists_whose_names_hold_the_words() {
    let _turn = turn();
    let mut app = app(true, false);
    playlists(&mut app);
    press(&mut app, "/lo fi hip hop\n");
    let screen = settle(&mut app, 100, 30);
    shows(&screen, &["Playlists", "Lo-Fi Hip-Hop Beats", "0 tracks"]);
    absent(&screen, &["Evening Jazz", "Road Trip"]);
    // A beginning of a word counts; the smart one is there too, marked as such.
    press(&mut app, "\u{1b}/lo\n");
    let screen = settle(&mut app, 100, 30);
    shows(&screen, &["Lo-Fi Hip-Hop Beats", "Lo Fi Anna", "smart playlist"]);
    absent(&screen, &["Hip Hop Classics"]);
    // The word `playlist` before the words asks for playlists alone.
    press(&mut app, "\u{1b}/playlist road\n");
    let screen = settle(&mut app, 100, 30);
    shows(&screen, &["Playlists", "Road Trip"]);
    absent(&screen, &["Songs", "Albums"]);
    // The exact name is the best result, and Enter opens it.
    press(&mut app, "\u{1b}/evening jazz\n");
    let screen = settle(&mut app, 100, 30);
    shows(&screen, &["Top result", "Evening Jazz"]);
    press(&mut app, "j\n");
    let page = settle(&mut app, 100, 30);
    shows(&page, &["Evening Jazz · 0 tracks"]);
}

#[test]
fn a_few_words_narrow_the_list_of_playlists_the_heading_counts_and_escape_shows_all() {
    let _turn = turn();
    let mut app = app(true, false);
    playlists(&mut app);
    press(&mut app, ":playlists hip hop\n");
    let screen = settle(&mut app, 100, 30);
    shows(&screen, &["2 of 5 playlists for \"hip hop\"; Esc shows all", "Lo-Fi Hip-Hop Beats", "Hip Hop Classics", "Playlists by name; O changes the order"]);
    absent(&screen, &["Evening Jazz", "Road Trip", "Lo Fi Anna"]);
    // The order stays and still goes round with O.
    press(&mut app, "O");
    shows(&settle(&mut app, 100, 30), &["Lo-Fi Hip-Hop Beats", "2 of 5 playlists"]);
    press(&mut app, "\u{1b}");
    let screen = settle(&mut app, 100, 30);
    shows(&screen, &["Evening Jazz", "Road Trip", "Lo Fi Anna"]);
    absent(&screen, &["of 5 playlists for"]);
    // Typing narrows at once; Enter keeps the words and puts the cursor on the first playlist.
    press(&mut app, "F");
    shows(&settle(&mut app, 100, 30), &["Type words to narrow the list"]);
    press(&mut app, "ro");
    let screen = settle(&mut app, 100, 30);
    assert_eq!(app.notice, "1 of 5 playlists");
    shows(&screen, &["1 of 5 playlists for \"ro_\"", "Road Trip"]);
    absent(&screen, &["Evening Jazz"]);
    press(&mut app, "\u{8}\u{8}ev");
    shows(&settle(&mut app, 100, 30), &["Evening Jazz"]);
    press(&mut app, "\n");
    let screen = settle(&mut app, 100, 30);
    shows(&screen, &["1 of 5 playlists for \"ev\"; Esc shows all", "Evening Jazz"]);
    // Nothing matches: it says so in numbers; Esc brings everything back.
    press(&mut app, ":playlists zzz\n");
    shows(&settle(&mut app, 100, 30), &["0 of 5 playlists for \"zzz\""]);
    press(&mut app, "F\u{1b}");
    shows(&settle(&mut app, 100, 30), &["Evening Jazz", "Road Trip"]);
}
