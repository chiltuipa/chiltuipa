//! `:set` on the two switches of Chilpa's online services, and on the settings of its Moods, says why they are held off
//! and writes nothing (#319).

mod common;

use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn files(root: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut all = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_type().unwrap().is_dir() { stack.push(entry.path()) } else { all.push((entry.path(), std::fs::read(entry.path()).unwrap_or_default())) }
        }
    }
    all.sort();
    all
}

fn type_line(app: &mut chiltuipa::app::App, line: &str) {
    for c in line.chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
}

/// The settings as text. Chilpa itself keeps the typed line in its history of commands, as it does for every line;
/// nothing else may change.
fn told(all: &[(std::path::PathBuf, Vec<u8>)]) -> Vec<(std::path::PathBuf, String)> {
    all.iter().map(|(path, bytes)| {
        let text = String::from_utf8_lossy(bytes);
        (path.clone(), text.lines().filter(|line| !line.starts_with("ui.commands.history = ")).collect::<Vec<_>>().join("\n"))
    }).collect()
}

#[test]
fn set_on_the_held_off_switches_says_why_and_writes_no_file() {
    let turn = turn();
    let mut app = app(false, false);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let before = files(&turn.join("config"));
    for line in [":set integrations.proxy.enabled true\n", ":set integrations.proxy.enabled=true\n", ":set integrations.lyrics.service on\n",
        // Chilpa reads a command in any case and with a leading slash.
        ":SET integrations.proxy.enabled true\n", ":Set integrations.lyrics.service true\n", ":/set integrations.proxy.enabled true\n", "::/:SET  integrations.proxy.enabled  true\n"] {
        type_line(&mut app, line);
        let screen = settle(&mut app, 160, 24);
        assert!(screen.contains("meant for Chilpa's own builds"), "{line}: the reason is shown:\n{screen}");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    }
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let after = files(&turn.join("config"));
    assert_eq!(told(&after), told(&before), "the settings were written");
}

// GitHub's Windows has no sqlite3 program.
#[cfg(unix)]
fn sqlite(library: &std::path::Path, sql: &str) -> String {
    let out = std::process::Command::new("sqlite3").arg("-batch").arg("-bail").arg("-cmd").arg(".timeout 10000").arg(library).arg(sql)
        .output().expect("the sqlite3 program is needed for this test");
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[cfg(unix)]
#[test]
fn set_on_moods_says_where_it_is_set_and_leaves_what_the_desktop_is_at() {
    let turn = turn();
    let mut app = app(false, false);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    // The desktop is at the whole library.
    let library = chilpa_dirs::data().join("library.db");
    sqlite(&library, "INSERT INTO sonic_passes (folder, only_played, paused, asked_at) VALUES ('', 0, 0, 1798651200);");
    let before = files(&turn.join("config"));
    for line in [":set moods.on true\n", ":set moods.on false\n", ":set moods.on=false\n", ":set moods.speed faster\n", ":set moods.tracks anything\n",
        ":SET moods.on true\n", ":SET moods.on false\n", ":/set moods.on true\n", ":/set moods.on false\n"] {
        type_line(&mut app, line);
        let screen = settle(&mut app, 160, 24);
        assert!(screen.contains("set in the desktop Chilpa"), "{line}: the reason is shown:\n{screen}");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    }
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    assert_eq!(told(&files(&turn.join("config"))), told(&before), "the settings were written");
    assert_eq!(sqlite(&library, "SELECT folder, only_played, paused, asked_at FROM sonic_passes;"), "|0|0|1798651200", "the pass of the desktop was touched");
}

#[test]
fn tab_does_not_offer_the_settings_of_moods() {
    let _turn = turn();
    let mut app = app(false, false);
    for (typed, others) in [(":set m", true), (":set moods.", false)] {
        type_line(&mut app, typed);
        let choices = &app.command.as_ref().expect("the line is open").choices;
        assert!(!choices.iter().any(|c| c.contains("moods.")), "{typed}: {choices:?}");
        assert_eq!(choices.iter().any(|c| c.starts_with("set metadata.")), others, "{typed}: {choices:?}");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    }
}
