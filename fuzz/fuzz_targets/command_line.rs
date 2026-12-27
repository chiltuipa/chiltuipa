//! The command line of the window: text typed or pasted after ':' and run,
//! on a real facade with an empty profile of its own, then drawn.
#![no_main]

use chilpa_api::Chilpa;
use chiltuipa::app::App;
use chiltuipa::art::Kind;
use chiltuipa::cells::{Depth, Shapes};
use chiltuipa::term::Terminal;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use libfuzzer_sys::fuzz_target;
use ratatui::backend::TestBackend;
use std::sync::{Mutex, OnceLock};

fn window() -> &'static Mutex<App> {
    static APP: OnceLock<Mutex<App>> = OnceLock::new();
    APP.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("chiltuipa-fuzz-command-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::env::set_var("HOME", &root);
        for (name, sub) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state")] {
            std::env::set_var(name, root.join(sub));
        }
        std::env::set_var("CHILPA_DEV", "1");
        std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
        let mut api = Chilpa::new();
        api.use_output("file:capture", false);
        let terminal = Terminal { name: "fuzz".into(), tmux: false, colors: Some(Depth::True), text: None, dark: true, art: Kind::Cells { shapes: Shapes::Octants, depth: Depth::True, cell: (10, 20) } };
        Mutex::new(App::new(api, terminal, true))
    })
}

fuzz_target!(|data: &[u8]| {
    let Some((&how, rest)) = data.split_first() else { return };
    let text = String::from_utf8_lossy(rest);
    let mut app = window().lock().unwrap_or_else(|e| e.into_inner());
    app.quit = false;
    app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
    if how & 1 == 0 {
        app.paste(&text);
    } else {
        for c in text.chars() {
            app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
    }
    for step in [KeyCode::Left, KeyCode::Up, KeyCode::Tab, KeyCode::Backspace, KeyCode::Home, KeyCode::Delete, KeyCode::End, KeyCode::Down]
        .into_iter().take(usize::from(how >> 1 & 7))
    {
        app.key(KeyEvent::new(step, KeyModifiers::NONE));
    }
    // Check the edited line right before Enter: `:add` scans folders of the machine, `:open` opens paths,
    // `:mouse on` writes terminal codes to stdout, and `:detach`/`:headless`/`:restart` leave the process.
    let final_line = app.command.as_ref().map(|c| c.text.trim().trim_start_matches(':').trim_start().to_string()).unwrap_or_default();
    if ["add", "open", "mouse", "detach", "headless", "restart"].iter().any(|word| final_line.starts_with(word)) {
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        return;
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    app.tick();
    let mut screen = ratatui::Terminal::new(TestBackend::new(20 + u16::from(how >> 4) * 8, 8 + u16::from(how >> 4) * 3)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    for cell in screen.backend().buffer().content() {
        assert!(!cell.symbol().chars().any(char::is_control), "{:?}", cell.symbol());
    }
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
});
