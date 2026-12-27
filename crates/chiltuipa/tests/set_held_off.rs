//! `:set` on the two switches of Chilpa's online services says why they are held off and writes nothing (#319).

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

#[test]
fn set_on_the_held_off_switches_says_why_and_writes_no_file() {
    let turn = turn();
    let mut app = app(false, false);
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let before = files(&turn.join("config"));
    for line in [":set integrations.proxy.enabled true\n", ":set integrations.proxy.enabled=true\n", ":set integrations.lyrics.service on\n",
        // Chilpa reads a command in any case and with a leading slash.
        ":SET integrations.proxy.enabled true\n", ":Set integrations.lyrics.service true\n", ":/set integrations.proxy.enabled true\n", "::/:SET  integrations.proxy.enabled  true\n"] {
        for c in line.chars() {
            app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
        }
        let screen = settle(&mut app, 160, 24);
        assert!(screen.contains("meant for Chilpa's own builds"), "{line}: the reason is shown:\n{screen}");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    }
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    // Chilpa itself keeps the typed line in its history of commands, as it does for every line; nothing else may change.
    let after = files(&turn.join("config"));
    let told = |all: &[(std::path::PathBuf, Vec<u8>)]| -> Vec<(std::path::PathBuf, String)> {
        all.iter().map(|(path, bytes)| {
            let text = String::from_utf8_lossy(bytes);
            (path.clone(), text.lines().filter(|line| !line.starts_with("ui.commands.history = ")).collect::<Vec<_>>().join("\n"))
        }).collect()
    };
    assert_eq!(told(&after), told(&before), "the settings were written");
}
