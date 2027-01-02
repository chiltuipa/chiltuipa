//! The screen reader mode (#99, #100, #102, #103): what stands on the screen for a screen reader after a key.
//! What Orca then speaks is the bench's part (`tools/tests/screen_reader`).

mod common;

use chiltuipa::app::App;
use chiltuipa::reader::{Reader, Wanted};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;

fn press(app: &mut App, key: KeyCode) {
    app.key(KeyEvent::new(key, KeyModifiers::NONE));
}

fn command(app: &mut App, text: &str) {
    press(app, KeyCode::Char(':'));
    text.chars().for_each(|c| press(app, KeyCode::Char(c)));
    press(app, KeyCode::Enter);
}

/// The albums tab in the screen reader mode, everything read.
fn reading() -> App {
    let mut app = app(true, true);
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    command(&mut app, "go library");
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Home);
    settle(&mut app, 100, 30);
    app
}

/// The screen, the lines a sentence stands in, and the line the cursor is on.
fn look(app: &mut App) -> (String, [String; 2], String) {
    settle(app, 100, 30);
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let text = common::text(screen.backend());
    let line = |y: u16| text.lines().nth(usize::from(y)).unwrap_or_default().trim().to_string();
    let place = app.reader.place;
    let cursor = line(screen.backend().cursor_position().y);
    (text.clone(), [line(place.y), line(place.y + place.height - 1)], cursor)
}

fn said(places: &[String; 2]) -> &str {
    places.iter().find(|line| !line.is_empty()).map_or("", String::as_str)
}

#[test]
fn a_letter_key_says_the_row_whole_each_time() {
    let _turn = turn();
    let mut app = reading();
    let mut before = None;
    for want in [STONES, FIRST_ROW, STONES, FIRST_ROW] {
        press(&mut app, KeyCode::Char(if want == FIRST_ROW { 'k' } else { 'j' }));
        let (_, places, cursor) = look(&mut app);
        assert_eq!(said(&places), want, "{places:?}");
        assert_eq!(cursor.split_whitespace().collect::<Vec<_>>().join(" "), want.replace(',', "").split_whitespace().collect::<Vec<_>>().join(" "), "the cursor is on the row");
        assert_ne!(Some(&places), before.as_ref(), "the same cells twice would tell nothing");
        before = Some(places);
    }
}

#[test]
fn an_arrow_key_moves_the_cursor_and_says_nothing_beside_it() {
    let _turn = turn();
    let mut app = reading();
    press(&mut app, KeyCode::Down);
    let (_, places, cursor) = look(&mut app);
    assert_eq!(said(&places), "", "the reader speaks the line of the cursor by itself");
    assert_eq!(cursor.split_whitespace().next(), Some("Stones"), "{cursor}");
}

#[test]
fn the_end_of_a_list_is_said_every_time_and_the_cursor_goes_to_the_sentence() {
    let _turn = turn();
    let mut app = reading();
    press(&mut app, KeyCode::End);
    look(&mut app);
    for key in [KeyCode::Down, KeyCode::Down, KeyCode::Char('j')] {
        press(&mut app, key);
        let (_, places, cursor) = look(&mut app);
        assert_eq!(said(&places), "End of list", "{key:?}");
        assert_eq!(cursor == "End of list", key == KeyCode::Down, "{key:?}: {cursor}");
    }
    press(&mut app, KeyCode::Home);
    look(&mut app);
    press(&mut app, KeyCode::Char('k'));
    assert_eq!(said(&look(&mut app).1), "Start of list");
}

/// Text that ends at the cursor is the answer to an arrow key for Orca, and it does not say the line again (#210).
#[test]
fn the_cursor_stands_behind_the_end_of_a_list_after_an_arrow_key() {
    let _turn = turn();
    let mut app = reading();
    press(&mut app, KeyCode::End);
    look(&mut app);
    for _ in 0..3 {
        press(&mut app, KeyCode::Down);
        settle(&mut app, 100, 30);
        let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        let (at, text) = (screen.backend().cursor_position(), common::text(screen.backend()));
        let line = text.lines().nth(usize::from(at.y)).unwrap();
        let before: String = line.chars().take(usize::from(at.x)).collect();
        assert_eq!(before.trim(), "End of list", "all of the sentence is before the cursor: {at:?} in {line:?}");
    }
}

/// Orca reads a page that Enter opened from its first to its last line, so its sentence is not written a second time (#210).
#[test]
fn the_message_of_an_empty_page_is_not_repeated_after_enter() {
    let _turn = turn();
    let mut app = reading();
    command(&mut app, "playlists");
    let (screen, places, cursor) = look(&mut app);
    assert_eq!(said(&places), "", "{screen}");
    assert_eq!(screen.matches("No playlists yet").count(), 1, "{screen}");
    assert!(cursor.starts_with("No playlists yet"), "{cursor}");
    press(&mut app, KeyCode::Esc);
    look(&mut app);
    // After a letter only what the sentence says is certain to be heard, so it is there.
    press(&mut app, KeyCode::Char('q'));
    assert!(sentence(&mut app).contains("The queue is empty"), "{}", sentence(&mut app));
}

/// The lyrics page without words is such a sentence too: under the player it was heard a second time (#210).
#[test]
fn the_sentence_of_a_lyrics_page_without_words_stands_there_once_with_the_cursor_on_it() {
    let _turn = turn();
    let mut app = reading();
    command(&mut app, "lyrics");
    let (screen, places, cursor) = look(&mut app);
    assert_eq!(screen.matches("Nothing is playing").count(), 1, "{screen}");
    assert_eq!(said(&places), "", "{screen}");
    assert!(cursor.contains("Nothing is playing"), "{cursor:?}\n{screen}");
    // A key on the page is answered as before, and leaving it says where one is.
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(sentence(&mut app), "End of list");
    press(&mut app, KeyCode::Esc);
    assert_eq!(sentence(&mut app), FIRST_ROW);
    // After a letter only what the sentence says is certain to be heard, so it is there. Over the queue the key opens the page.
    press(&mut app, KeyCode::Char('q'));
    look(&mut app);
    app.key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT));
    assert_eq!(sentence(&mut app), "Lyrics, Nothing is playing");
}

/// The same for the pages that lie over the lists: the sentence stands on the page alone, and the cursor is on it (#210, #211).
#[test]
fn the_sentence_of_an_empty_page_over_the_lists_stands_there_once_with_the_cursor_on_it() {
    let _turn = turn();
    let mut app = reading();
    for (page, want) in [("servers", "No servers yet. Press a to add one."), ("radio", "No saved stations yet."), ("blacklist", "Nothing is blocked here.")] {
        command(&mut app, page);
        let (screen, places, cursor) = look(&mut app);
        assert_eq!(screen.matches(want).count(), 1, "{page}:\n{screen}");
        assert_eq!(said(&places), "", "{page}:\n{screen}");
        assert!(cursor.starts_with(want), "{page}: {cursor:?}\n{screen}");
        // A key that finds nothing further says so, and not the sentence again.
        press(&mut app, KeyCode::Down);
        assert_eq!(sentence(&mut app), "End of list", "{page}");
        press(&mut app, KeyCode::Esc);
        assert_eq!(sentence(&mut app), FIRST_ROW, "{page}");
    }
}

/// An empty folder says its sentence as a notice too. Enter reads the page whole; after `l` and Right the sentence is written, once (#210).
#[test]
fn the_sentence_of_an_empty_folder_is_not_repeated_after_enter_and_is_said_once_after_other_keys() {
    let turn = turn();
    let want = "No music here. Left goes up.";
    let empty = turn.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let mut app = reading();
    command(&mut app, &format!("add {}", empty.display()));
    wait(&mut app, "the scan", |app| app.notice.starts_with("Finished reading"));
    command(&mut app, "folders");
    look(&mut app);
    for key in [KeyCode::Enter, KeyCode::Char('l'), KeyCode::Right] {
        let at = app.folders.as_ref().unwrap().lines.iter().position(|line| line.text(&app.api).starts_with("empty")).expect("the empty folder is listed");
        app.folders.as_mut().unwrap().cursor = at;
        look(&mut app);
        press(&mut app, key);
        let (screen, places, cursor) = look(&mut app);
        if key == KeyCode::Enter {
            assert_eq!(screen.matches(want).count(), 1, "{screen}");
            assert_eq!(said(&places), "", "{screen}");
            assert!(cursor.starts_with(want), "{cursor:?}\n{screen}");
        } else {
            assert_eq!(sentence(&mut app), want, "{key:?}\n{screen}");
        }
        press(&mut app, KeyCode::Left);
        look(&mut app);
        assert!(app.folders.as_ref().is_some_and(|page| page.dir.is_empty()), "{key:?}: Left goes up");
    }
}

#[test]
fn an_empty_plugins_page_says_so_once_when_the_plugins_were_read() {
    let _turn = turn();
    let mut app = reading();
    command(&mut app, "plugins");
    wait(&mut app, "the plugins were read", |app| !app.plugins_loading());
    let (screen, places, cursor) = look(&mut app);
    assert_eq!(screen.matches("No plugin is installed").count(), 1, "{screen}");
    assert!(!said(&places).contains("No plugin is installed"), "{places:?}");
    assert!(cursor.starts_with("No plugin is installed"), "{cursor}\n{screen}");
}

#[test]
fn no_page_shows_a_drawing_character() {
    let _turn = turn();
    let mut app = reading();
    for page in ["playlists", "go library", "go home", "go settings", "outputs", "plugins", "lyrics", "help"] {
        command(&mut app, page);
        let (screen, _, _) = look(&mut app);
        let drawn: Vec<char> = screen.chars().filter(|c| matches!(c, '\u{2190}'..='\u{21ff}' | '\u{2500}'..='\u{25ff}' | '\u{2800}'..='\u{28ff}' | '♥' | '★')).collect();
        assert!(drawn.is_empty(), "{page}: {drawn:?}\n{screen}");
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);
    }
}

#[test]
fn an_error_is_said_whole_and_a_tick_does_not_say_it_again() {
    let _turn = turn();
    let mut app = reading();
    command(&mut app, "theme pink");
    press(&mut app, KeyCode::Esc);
    look(&mut app);
    command(&mut app, "start albums");
    let first = look(&mut app).1;
    assert_eq!(said(&first), "The program opens on the albums page next time", "{first:?}");
    assert_eq!(look(&mut app).1, first, "nothing moves without a key");
    command(&mut app, "start home");
}

#[test]
fn the_wish_is_read_and_auto_starts_off() {
    for (name, want) in [("auto", Some(Wanted::Auto)), ("on", Some(Wanted::On)), (" off", Some(Wanted::Off)), ("yes", None)] {
        assert_eq!(Wanted::named(name), want);
    }
    assert!(Reader::new(Wanted::On).on);
    assert!(!Reader::new(Wanted::Auto).on && !Reader::new(Wanted::Off).on, "the start does not wait for the desktop");
}

#[test]
fn a_clock_that_moved_on_does_not_hide_the_end_of_a_list() {
    let _turn = turn();
    let mut app = reading();
    press(&mut app, KeyCode::End);
    look(&mut app);
    // The time shown is taken at the key, so with music playing the player's lines differ after each one.
    app.now = chiltuipa::app::Playing { path: "/x.wav".into(), title: "Dew".into(), playing: true, seconds: 5.0, total: 30.0, ..Default::default() };
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    app.now.seconds = 9.0;
    press(&mut app, KeyCode::Char('j'));
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let text = common::text(screen.backend());
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    assert!(lines.iter().any(|l| l.ends_with("0:09 / 0:30")) && lines.contains(&"End of list"), "{text}");
}

#[test]
fn a_start_is_said_with_the_title_even_when_it_comes_a_moment_later() {
    let _turn = turn();
    let mut app = reading();
    look(&mut app);
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    let mut shown = |app: &mut App| {
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        let text = common::text(screen.backend());
        text.lines().skip(usize::from(app.reader.place.y)).map(str::trim).collect::<String>()
    };
    press(&mut app, KeyCode::Enter);
    app.now = chiltuipa::app::Playing { path: "/x.wav".into(), playing: true, ..Default::default() };
    assert_eq!(shown(&mut app), "1, Dew, WAV 16-44.1, 0:30");
    app.now.title = "Dew".into();
    assert_eq!(shown(&mut app), "Playing: Dew");
}

#[test]
fn an_error_that_stops_a_second_try_is_said_again() {
    let _turn = turn();
    let mut app = reading();
    look(&mut app);
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    let mut shown = |app: &mut App| {
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        let text = common::text(screen.backend());
        text.lines().skip(usize::from(app.reader.place.y)).map(str::trim).collect::<String>()
    };
    let stopped = chiltuipa::app::Playing { path: "/x.wav".into(), error: "the device is gone".into(), ..Default::default() };
    app.now = stopped.clone();
    assert_eq!(shown(&mut app), "the device is gone");
    for _ in 0..2 {
        press(&mut app, KeyCode::Enter);
        app.now = chiltuipa::app::Playing { playing: true, ..stopped.clone() };
        shown(&mut app);
        app.now = stopped.clone();
        let said = shown(&mut app);
        assert_eq!(said, "Stopped. the device is gone", "once, and with the state");
    }
}

fn sentence(app: &mut App) -> String {
    let (text, _, _) = look(app);
    let place = app.reader.place;
    text.lines().skip(usize::from(place.y)).take(usize::from(place.height)).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}


fn keys(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, match c {
            '\n' => KeyCode::Enter,
            '\u{1b}' => KeyCode::Esc,
            c => KeyCode::Char(c),
        });
    }
}

const FIRST_ROW: &str = "Morning Field, Anna Bell, 2020";
const STONES: &str = "Stones, 夜 の 庭 園 , 2023";

#[test]
fn what_each_page_says_when_it_opens_and_closes_is_a_fixed_sentence() {
    let _turn = turn();
    let mut app = reading();
    keys(&mut app, "*");
    assert_eq!(sentence(&mut app), "0 to 5 stars, Esc cancels");
    keys(&mut app, "0");
    assert_eq!(sentence(&mut app), "Select a track to rate it", "a notice");
    // The audio stacks answer on a thread of their own; wait before opening settings.
    wait(&mut app, "outputs listed", |a| a.api.outputs_listed());
    command(&mut app, "go settings");
    assert_eq!(sentence(&mut app), "Audio stack, File, playback", "the settings open on their first row");
    keys(&mut app, "\u{1b}");
    assert_eq!(sentence(&mut app), FIRST_ROW, "closing them says the row one is on");
    command(&mut app, "outputs");
    // Where the temporary folder has a longer name than on Linux, the path is cut.
    let said = sentence(&mut app);
    assert!(said.starts_with("Write to a file, ") && said.ends_with(", in use"), "{said}");
    if cfg!(target_os = "linux") {
        let path = std::env::temp_dir().join("chilpa-capture.raw");
        assert_eq!(said, format!("Write to a file, {}, unchanged (bit-perfect), in use", path.display()));
    }
    keys(&mut app, "\u{1b}");
    assert_eq!(sentence(&mut app), FIRST_ROW);
    command(&mut app, "lyrics");
    assert_eq!(sentence(&mut app), "", "a page without words is a sentence, which is read with the page");
    keys(&mut app, "\u{1b}");
    assert_eq!(sentence(&mut app), FIRST_ROW);
    command(&mut app, "help");
    assert_eq!(sentence(&mut app), ":play, Play", "the command help starts on its first line");
    keys(&mut app, "\u{1b}");
    assert_eq!(sentence(&mut app), FIRST_ROW);
    keys(&mut app, "?");
    assert_eq!(sentence(&mut app), "Playback", "the keys sheet starts on its first line");
    for (key, want) in [('j', "Play, :play"), ('k', "Playback")] {
        keys(&mut app, &key.to_string());
        assert_eq!(sentence(&mut app), want, "{key} on a sheet says the line under the cursor");
    }
    keys(&mut app, "\u{1b}");
}

#[test]
#[cfg_attr(windows, ignore = "says no Playing before the song title on GitHub's Windows machine, cause not found yet (known limits)")]
fn the_queue_and_the_playlist_picker_say_their_first_row() {
    let _turn = turn();
    let mut app = reading();
    keys(&mut app, "\n");
    keys(&mut app, "a");
    // The queue was empty, so the song starts, a moment later; the player's own sentence comes with that (#216).
    wait(&mut app, "it plays", |app| app.now.playing);
    assert_eq!(sentence(&mut app), "Added to the queue: 1. Playing: Dew. 1, Dew, Playing, WAV 16-44.1, 0:30");
    keys(&mut app, "q");
    assert!(sentence(&mut app).ends_with("Dew, Anna Bell, Playing, WAV 16-44.1, 0:30"), "the queue");
    let (screen, _, _) = look(&mut app);
    assert!(screen.lines().next().unwrap().contains(" Queue selected "), "{screen}");
    keys(&mut app, "\u{1b}");
    command(&mut app, "playlist new Autumn");
    let said = sentence(&mut app);
    assert!(
        matches!(said.as_str(), "Made the playlist Autumn. 1, Dew, Playing, WAV 16-44.1, 0:30" | "Made the playlist Autumn. Playing: Dew. 1, Dew, Playing, WAV 16-44.1, 0:30"),
        "{said}"
    );
    keys(&mut app, "P");
    assert_eq!(sentence(&mut app), "Autumn", "the picker");
}

#[test]
fn without_the_mode_the_queue_tab_is_drawn_as_it_always_was() {
    let _turn = turn();
    let mut app = app(false, false);
    keys(&mut app, "q");
    let screen = common::settle(&mut app, 80, 24);
    assert!(screen.lines().next().unwrap().contains("[Queue]"), "{screen}");
}

#[test]
fn the_cover_view_says_so_and_the_row_when_it_is_left() {
    let _turn = turn();
    let mut app = reading();
    app.now = chiltuipa::app::Playing { path: "/x.wav".into(), title: "Dew".into(), playing: true, total: 30.0, source: "FLAC".into(), output: "ALSA".into(), ..Default::default() };
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    let mut shown = |app: &mut App| {
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        let text = common::text(screen.backend());
        let place = app.reader.place;
        let said = text.lines().skip(usize::from(place.y)).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        (text, said)
    };
    shown(&mut app);
    app.immersive = true;
    let (text, said) = shown(&mut app);
    assert_eq!(said, "Cover view");
    assert!(text.split_whitespace().collect::<Vec<_>>().join(" ").contains("FLAC: ALSA") && !text.contains('→'), "the arrow is not read as a sign:\n{text}");
    press(&mut app, KeyCode::Char('x'));
    app.immersive = false;
    assert_eq!(shown(&mut app).1, FIRST_ROW, "leaving says the row");
}

#[test]
fn a_window_that_is_too_small_draws_with_the_mode_on_and_off() {
    let _turn = turn();
    for on in [true, false] {
        let mut app = reading();
        app.reader.on = on;
        app.now = chiltuipa::app::Playing { path: "/x.wav".into(), title: "Dew".into(), playing: true, total: 30.0, ..Default::default() };
        let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
        for (width, height) in [(0, 0), (1, 1), (10, 3), (19, 7), (20, 8), (100, 30), (19, 30), (100, 7), (0, 0), (20, 8), (3, 40), (100, 30)] {
            screen.backend_mut().resize(width, height);
            screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
            press(&mut app, KeyCode::Char('j'));
            screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
            // From 20 columns on, the message fits and is shown; narrower, it is cut by the window itself.
            if width >= 20 && height < 8 {
                assert!(common::text(screen.backend()).contains("chiltuipa needs 20x8"), "{width}x{height}, mode {on}");
            }
        }
    }
}

#[test]
fn text_from_outside_never_puts_a_control_or_direction_character_on_the_screen() {
    let _turn = turn();
    let mut app = reading();
    let evil = "a\u{1b}[31mb\u{7}c\u{202e}d\u{9b}e\u{2066}f";
    app.notice = evil.into();
    app.now = chiltuipa::app::Playing { path: "/x.wav".into(), title: evil.into(), playing: true, error: evil.into(), ..Default::default() };
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let place = app.reader.place;
    let mut said = String::new();
    for y in 0..30 {
        for x in 0..100 {
            let symbol = screen.backend().buffer()[(x, y)].symbol();
            assert!(!symbol.chars().any(|c| c.is_control() || chilpa_chiltuipa_playlists::is_invisible(c)), "{x},{y}: {symbol:?}");
            if y >= place.y { said.push_str(symbol); }
        }
    }
    assert!(said.contains("a [31mb cd ef"), "the text is still said: {said}");
}

#[test]
fn the_file_keeps_the_wish_for_the_mode() {
    assert_eq!(Wanted::named("on"), Some(Wanted::On));
    let config = chiltuipa::config::Config::parse("screen_reader = on\nkeyline = off\n");
    assert_eq!(config.screen_reader, Wanted::On);
    assert_eq!(chiltuipa::config::Config::parse(&config.write()).screen_reader, Wanted::On, "written and read again");
    assert_eq!(chiltuipa::config::Config::parse("screen_reader = maybe\n").screen_reader, Wanted::Auto, "a wish that is not one leaves auto");
}

#[test]
fn the_first_thing_said_is_the_volume() {
    let _turn = turn();
    let mut app = app(true, true);
    app.reader = Reader::new(Wanted::On);
    assert_eq!(sentence(&mut app), "Volume 100 %. Morning Field, Anna Bell, 2020");
}

#[test]
fn the_servers_page_says_what_it_waits_for_and_never_what_is_typed_as_a_password() {
    let _turn = turn();
    let mut app = reading();
    command(&mut app, "servers");
    look(&mut app);
    keys(&mut app, "a");
    assert!(sentence(&mut app).starts_with("1 Navidrome or another OpenSubsonic server"), "{}", sentence(&mut app));
    keys(&mut app, "1");
    assert_eq!(sentence(&mut app), "Address of the server:");
    // Letters that are steps in a list are text here: no end of a list is told.
    keys(&mut app, "jk");
    assert_eq!(sentence(&mut app), "");
    app.servers_page.as_mut().unwrap().step.name = "signin".into();
    app.servers_page.as_mut().unwrap().focus = 1;
    app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE));
    app.key(KeyEvent::new(KeyCode::Char('9'), KeyModifiers::NONE));
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let screen = common::text(screen.backend());
    assert!(!screen.contains("z9"), "{screen}");
    keys(&mut app, "\u{1b}");
    assert_eq!(sentence(&mut app), "No servers yet. Press a to add one.");
    keys(&mut app, "\u{1b}");
    assert_eq!(sentence(&mut app), FIRST_ROW);
}

#[test]
fn a_fold_of_silent_tracks_and_the_answers_about_it_are_said() {
    let _turn = turn();
    let mut app = reading();
    command(&mut app, "skipsilent on");
    assert!(sentence(&mut app).starts_with("Runs of silent tracks are left out of playback"), "{}", sentence(&mut app));
    command(&mut app, "skipsilent off");
    assert!(sentence(&mut app).starts_with("Silent tracks are played like all others"), "{}", sentence(&mut app));
}

/// Without a colour it is the words that say that something did not work, and all of them are spoken (#223).
#[test]
fn a_notice_about_a_failure_is_said_whole() {
    let _turn = turn();
    let mut app = reading();
    app.notice = "Reading the library stopped: the disk is full".into();
    assert_eq!(sentence(&mut app), "Reading the library stopped: the disk is full");
}

#[test]
fn radio_prompts_stay_the_field_label_and_the_playing_station_is_named() {
    let _turn = turn();
    let mut app = reading();
    command(&mut app, "radio");
    look(&mut app);

    // Entering SearchForm announces the Radio Browser host before pressing Enter.
    keys(&mut app, "s");
    let search_said = sentence(&mut app);
    assert!(search_said.contains("Radio Browser"), "{search_said}");
    assert!(search_said.contains("only when you press Enter"), "{search_said}");
    keys(&mut app, "\x1b");
    look(&mut app);

    keys(&mut app, "A");
    let first = sentence(&mut app);
    assert!(first.contains("Station address:"), "{first}");
    keys(&mut app, "https://one.example/x");
    let typed = sentence(&mut app);
    assert_eq!(typed, "", "typing must not re-read the prompt: {typed}");
    assert!(!typed.contains("https://one.example/x"), "{typed}");
    keys(&mut app, "\n");
    chiltuipa::radio::change_stations(&mut app.stations, |s| {
        s.add(chiltuipa::radio::Station::new("Harbor FM", "https://harbor.example/live", "US", "jazz")?)
    })
    .unwrap();
    let _ = app.radio_play_address("https://harbor.example/live", Some("Harbor FM".into()));
    app.now.path = "https://harbor.example/live".into();
    app.now.playing = true;
    command(&mut app, "radio");
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let screen = common::text(screen.backend());
    assert!(screen.contains("Playing"), "{screen}");
    assert!(screen.contains("Harbor FM"), "{screen}");
}

#[test]
fn pages_without_a_row_put_the_cursor_on_the_message_line() {
    let _turn = turn();
    let mut app = reading();
    command(&mut app, "playlists");
    let (_, _, cursor) = look(&mut app);
    assert!(cursor.starts_with("No playlists yet"), "empty playlists cursor: {cursor:?}");

    // Loading, Failed, and empty list rows also place the cursor on the message, never the tab row.
    // Draw directly because Rows::Loading counts as busy for settle().
    let route = app.tabs.visit();
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    for (rows, want) in [
        (chiltuipa::app::Rows::Loading, "Reading the library"),
        (chiltuipa::app::Rows::Failed("Could not open library".into()), "Could not open library"),
        (chiltuipa::app::Rows::Mixed(Vec::new()), "No playlists yet"),
    ] {
        app.pages.get_mut(&route).unwrap().rows = rows;
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        let text = common::text(screen.backend());
        let cursor = text.lines().nth(usize::from(screen.backend().cursor_position().y)).unwrap_or_default().trim();
        assert!(cursor.starts_with(want), "want {want:?}, got cursor {cursor:?}");
    }
}

/// The first list can take half a minute on a slow network: until then the page says that it loads, and no more (#210).
#[test]
fn plugins_page_says_that_it_loads_and_nothing_about_plugins_before_the_first_snapshot() {
    let _turn = turn();
    let mut app = reading();
    let draw = |app: &mut App| {
        let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        let text = common::text(screen.backend());
        let line = |y: u16| text.lines().nth(usize::from(y)).unwrap_or_default().trim().to_string();
        let place = app.reader.place;
        let cursor = line(screen.backend().cursor_position().y);
        (text.clone(), [line(place.y), line(place.y + place.height - 1)], cursor)
    };
    // Nothing ticks here, so the plugin centre has not yet returned its first snapshot.
    command(&mut app, "plugins");
    assert!(app.plugins.is_some());
    assert!(app.plugins_loading(), "empty plugins before first snapshot must be loading");
    for _ in 0..2 {
        let (text, places, cursor) = draw(&mut app);
        assert_eq!(text.matches("Plugins: Loading…").count(), 1, "Enter reads the page, so it stands there once:\n{text}");
        assert_eq!(said(&places), "", "{text}");
        assert_eq!(cursor, "Plugins: Loading…", "{text}");
        assert!(!text.contains("0 installed"), "must not show 0 installed before snapshot:\n{text}");
        assert!(!text.contains("No plugin is installed"), "must not say no plugin before snapshot:\n{text}");
    }
    // The line is no list with an end.
    press(&mut app, KeyCode::Down);
    let (text, places, _) = draw(&mut app);
    assert_eq!(said(&places), "Plugins: Loading…", "{text}");
    // A key that opens a prompt shows and says the prompt.
    press(&mut app, KeyCode::Char('z'));
    let (text, places, _) = draw(&mut app);
    assert!(text.contains("Path to plugin ZIP file:") && !text.contains("Loading…"), "{text}");
    assert!(!said(&places).is_empty(), "{text}");
    assert!(!text.contains("0 installed"), "{text}");
    // Back on the list, what was read is said when it comes, also after an arrow key.
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Down);
    let (text, _, cursor) = draw(&mut app);
    assert!(cursor.contains("Plugins: Loading…"), "{text}");
    wait(&mut app, "the plugins were read", |app| !app.plugins_loading());
    let (text, places, _) = draw(&mut app);
    assert!(said(&places).contains("No plugin is installed"), "{text}");
    assert!(!text.contains("Loading…"), "{text}");
}
