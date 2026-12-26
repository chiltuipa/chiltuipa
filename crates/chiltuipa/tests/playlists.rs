//! Playlists as the listener meets them: make one while adding a track, open
//! it, play it, add a record, delete it after one question. On ratatui's test
//! backend over a real facade and library, and once in the program itself.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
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

/// The terminal cursor after one frame, and the screen.
fn cursor(app: &mut App) -> ((u16, u16), String) {
    let mut screen = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    let at = screen.get_cursor_position().unwrap();
    ((at.x, at.y), common::text(screen.backend()))
}

#[test]
fn make_a_playlist_while_adding_a_track_open_it_play_it_and_delete_it() {
    let _turn = turn();
    let mut app = app(true, false);
    // Nothing yet: the list says how to make one.
    press(&mut app, ":playlists\n");
    shows(&settle(&mut app, 80, 24), &["Playlist manager", "No playlists yet", ":playlist new", "to make one."]);
    press(&mut app, "\u{1b}");

    // A track of the first record goes into a playlist that is made on the way.
    press(&mut app, "\n");
    shows(&settle(&mut app, 80, 24), &[" 1  Dew"]);
    press(&mut app, "jP");
    let picker = settle(&mut app, 80, 24);
    shows(&picker, &["Add 1 track to a playlist", "No playlist yet", "type to narrow"]);
    press(&mut app, "Evening");
    shows(&settle(&mut app, 80, 24), &["Make a playlist named Evening"]);
    press(&mut app, "\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Added 1 track to Evening");
    assert!(app.picker.is_none());

    // The same track again is not added twice.
    press(&mut app, "P\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "1 track is already in Evening");

    // The list shows it with its count, the page shows its tracks, Enter plays.
    press(&mut app, ":playlists\n");
    shows(&settle(&mut app, 80, 24), &["Evening", "1 track"]);
    press(&mut app, "\n");
    let page = settle(&mut app, 80, 24);
    shows(&page, &["Evening · 1 track", "Gate"]);
    press(&mut app, "\n");
    wait(&mut app, "the playlist plays", |app| app.now.playing && app.now.title == "Gate");
    shows(&settle(&mut app, 80, 24), &["▶ Gate"]);

    // Delete: a question first, only y answers yes.
    press(&mut app, "D");
    let ask = settle(&mut app, 80, 24);
    shows(&ask, &["Delete the playlist Evening?", "y deletes, n keeps it"]);
    press(&mut app, "\n x");
    shows(&settle(&mut app, 80, 24), &["Delete the playlist Evening?"]);
    press(&mut app, "n");
    shows(&settle(&mut app, 80, 24), &["Kept Evening", "Evening · 1 track"]);
    press(&mut app, "D");
    settle(&mut app, 80, 24);
    press(&mut app, "y");
    let gone = settle(&mut app, 80, 24);
    shows(&gone, &["Deleted the playlist Evening"]);
    press(&mut app, ":playlists\n");
    shows(&settle(&mut app, 80, 24), &["No playlists yet"]);
}

#[test]
fn a_record_is_added_whole_and_the_commands_make_and_play() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, ":playlist new  Road trip \n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Made the playlist Road trip");
    // A name that cannot be kept is refused where it was typed.
    press(&mut app, ":playlist new \n");
    shows(&settle(&mut app, 80, 24), &["A playlist needs a name"]);
    press(&mut app, "\u{1b}");
    // The cursor is on the first record: all of it goes in.
    press(&mut app, "P");
    shows(&settle(&mut app, 80, 24), &["Road trip", "Add 3 tracks to a playlist"]);
    press(&mut app, "road\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Added 3 tracks to Road trip");
    press(&mut app, ":playlist play\n");
    shows(&settle(&mut app, 80, 24), &["Open a playlist"]);
    press(&mut app, "\u{1b}");
    press(&mut app, ":playlists\n:playlist play\n");
    wait(&mut app, "the playlist plays", |app| app.now.playing);
    // The menu of a track offers the picker too.
    press(&mut app, "\u{1b}\nj");
    press(&mut app, "o");
    shows(&settle(&mut app, 80, 24), &["Add to playlist"]);
}

#[test]
fn the_terminal_cursor_is_on_the_selected_row_and_nothing_redraws_when_idle() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, ":playlist new Alpha\n:playlist new Beta\n:playlists\n");
    settle(&mut app, 80, 24);
    // The list: the cursor is on the row that is chosen.
    press(&mut app, "j");
    let ((_, y), screen) = cursor(&mut app);
    let row = screen.lines().nth(y as usize).unwrap();
    assert!(row.contains("Beta"), "the cursor is on {row:?}\n{screen}");
    // The picker: the same, on its chosen row, exactly.
    press(&mut app, "\u{1b}P");
    let ((_, y), screen) = cursor(&mut app);
    let row = screen.lines().nth(y as usize).unwrap();
    assert!(row.contains("Alpha") && !row.contains("Beta"), "the picker cursor is on {row:?}\n{screen}");
    app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    let ((_, y), screen) = cursor(&mut app);
    let row = screen.lines().nth(y as usize).unwrap();
    assert!(row.contains("Beta") && !row.contains("Alpha"), "after Down the cursor is on {row:?}\n{screen}");
    // Escape closes the picker and adds nothing.
    press(&mut app, "\u{1b}");
    assert!(app.picker.is_none());
    absent(&settle(&mut app, 80, 24), &["Add 3 tracks"]);
    // Idle: a tick with nothing new says nothing changed.
    settle(&mut app, 80, 24);
    assert!(!app.tick(), "an idle tick asked for a redraw");
}

#[test]
fn a_pasted_escape_sequence_is_dropped_from_the_name() {
    let _turn = turn();
    let mut app = app(true, false);
    app.run("commands.open", &serde_json::Value::Null);
    app.paste("playlist new Evening\u{1b}[2J");
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    // A paste drops the control character, so the name is plain.
    shows(&settle(&mut app, 80, 24), &["Made the playlist Evening[2J"]);
    absent(&settle(&mut app, 80, 24), &["\u{1b}"]);
}

/// The program in a pseudo-terminal: keys go in as bytes, the screen comes out as text.
#[cfg(unix)]
#[test]
fn in_the_program_a_playlist_is_made_played_and_deleted() {
    use std::process::Command;
    use std::time::{Duration, Instant};
    let root = std::env::temp_dir().join(format!("chiltuipa-playlists-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    common::library(&root.join("music"));
    common::discover_off(&root);
    let socket = root.join("tmux");
    let tmux = |args: &[&str]| Command::new("tmux").arg("-S").arg(&socket).args(args).output().expect("tmux is needed for this test");
    let keys = |keys: &[&str]| {
        let mut args = vec!["send-keys", "-t", "chilpa"];
        args.extend(keys);
        assert!(tmux(&args).status.success());
    };
    let wait = |word: &str| {
        let until = Instant::now() + Duration::from_secs(40);
        loop {
            let screen = String::from_utf8_lossy(&tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned();
            if screen.contains(word) {
                return screen;
            }
            assert!(Instant::now() < until, "{word:?} never came:\n{screen}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let command = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {1} --add {0}/music --output file:capture --log {0}/log; sleep 60",
        root.display(), env!("CARGO_BIN_EXE_chiltuipa")
    );
    let started = tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
    assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));

    wait("Anna Bell");
    // The scan is still committing tracks when the first record is drawn, and P reads the library at
    // the keypress. Open the record until all three tracks are listed (Esc between tries), go back,
    // then press P once.
    let mut all_in = false;
    for _ in 0..40 {
        keys(&["Enter"]);
        std::thread::sleep(Duration::from_millis(750));
        let screen = String::from_utf8_lossy(&tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned();
        keys(&["Escape"]);
        std::thread::sleep(Duration::from_millis(300));
        if screen.contains(" 3  ") {
            all_in = true;
            break;
        }
    }
    assert!(all_in, "the three tracks of the first record never all came");
    wait("Anna Bell");
    // Let the window settle: the program asks the terminal about its size for up to a second after a
    // resize and drops the keys that come in meanwhile (#197); one P after that, never a second try.
    std::thread::sleep(Duration::from_millis(2500));
    keys(&["P"]);
    wait("Add 3 tracks to a playlist");
    keys(&["Evening", "Enter"]);
    wait("Added 3 tracks to Evening");
    keys(&[":", "playlists", "Enter"]);
    wait("3 tracks");
    keys(&["Enter"]);
    wait("Evening · 3 tracks");
    keys(&["Enter"]);
    wait("▶ Dew");
    keys(&["D"]);
    wait("y deletes, n keeps it");
    keys(&["y"]);
    wait("Deleted the playlist Evening");
    let _ = tmux(&["kill-server"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_delete_question_keeps_y_and_n_in_view_at_40_columns() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, ":playlist new A rather long name for a playlist\n:playlists\nD");
    assert!(app.confirm.is_some());
    for width in [40u16, 30, 24] {
        let screen = settle(&mut app, width, 24);
        let last = screen.lines().rev().find(|l| l.contains("y/n")).unwrap_or_else(|| panic!("no question at {width}\n{screen}"));
        assert!(last.contains("y/n"), "{last:?}");
        assert!(last.chars().count() <= usize::from(width), "{last:?}");
    }
    // Any other key leaves it open; Escape keeps the playlist.
    press(&mut app, "\n");
    assert!(app.confirm.is_some());
    press(&mut app, "\u{1b}");
    assert!(app.confirm.is_none());
    shows(&settle(&mut app, 80, 24), &["A rather long name for a playlist"]);
}

#[test]
fn a_local_playlist_that_is_deleted_is_gone_and_said_deleted_success_path_only() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, ":playlist new Gone\n:playlists\nD");
    settle(&mut app, 80, 24);
    press(&mut app, "y");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Deleted the playlist Gone");
    assert!(app.api.cached_playlists().iter().all(|p| p.name != "Gone"));
}

#[test]
fn the_picker_with_nothing_to_choose_says_so_and_a_track_added_twice_is_said_to_be_there() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, "\njP");
    settle(&mut app, 80, 24);
    // No playlist, no name typed: Enter has no row to take.
    press(&mut app, "\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "No playlist matches; type a name to make one");
    press(&mut app, "Twice\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "Added 1 track to Twice");
    press(&mut app, "P");
    settle(&mut app, 80, 24);
    press(&mut app, "twice\n");
    settle(&mut app, 80, 24);
    assert_eq!(app.notice, "1 track is already in Twice");
}
