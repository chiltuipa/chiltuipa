//! The settings page comes from Chilpa's schema, can be searched, changes a value through the
//! facade, and asks before anything that touches playback or runs a button.

mod common;

use chilpa_chiltuipa_settings::{page_of, Caution, Kind, Mode, Page};
use common::{app, settle, turn};
use chiltuipa::app::App;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn typed(app: &mut App, text: &str) {
    text.chars().for_each(|c| press(app, KeyCode::Char(c)));
}

fn open(app: &mut App) {
    app.run("nav.settings", &serde_json::Value::Null);
    assert!(app.settings.is_some(), "the settings page did not open");
}

fn search(app: &mut App, text: &str) {
    press(app, KeyCode::Char('/'));
    typed(app, text);
    press(app, KeyCode::Enter);
}

fn key(app: &App) -> String {
    app.settings.as_ref().and_then(|page| page.current()).map(|e| e.key.clone()).unwrap_or_default()
}

#[test]
fn the_page_lists_the_schema_and_the_cursor_is_on_the_selected_row() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    assert!(app.settings.as_ref().unwrap().count() >= 40);
    // The switch of Moods asks in a dialog of Chilpa's own window, and its button deletes what was learned.
    let entries = chilpa_chiltuipa_settings::read(&mut app.api);
    assert!(entries.len() >= 40 && entries.iter().all(|entry| !entry.key.starts_with("moods.")), "Moods is on the page");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Settings") && screen.contains("> "), "{screen}");
    for word in ["gapless", "language", "rescan"] {
        search(&mut app, word);
        assert!(app.settings.as_ref().unwrap().count() >= 1, "{word} not found");
        press(&mut app, KeyCode::Esc);
    }
}

#[test]
fn a_safe_toggle_changes_at_once_and_the_page_shows_it() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    let count = app.settings.as_ref().unwrap().count();
    let mut at = 0;
    while at < count {
        let e = app.settings.as_ref().unwrap().current().unwrap();
        if e.kind == Kind::Toggle && e.caution == Caution::None && !e.key.starts_with("integrations.") {
            break;
        }
        press(&mut app, KeyCode::Down);
        at += 1;
    }
    assert!(at < count, "no plain toggle in the schema");
    let before = app.settings.as_ref().unwrap().current().unwrap().value.clone();
    press(&mut app, KeyCode::Enter);
    let page = app.settings.as_ref().unwrap();
    assert_ne!(page.current().unwrap().value, before, "{}", page.notice);
}

#[test]
fn a_playback_setting_asks_and_only_y_changes_it() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "gapless");
    assert_eq!(key(&app), "playback.gapless");
    let before = app.settings.as_ref().unwrap().current().unwrap().value.clone();
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.settings.as_ref().unwrap().mode(), Mode::Ask);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Press y to change it"), "{screen}");
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.settings.as_ref().unwrap().current().unwrap().value, before);
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Char('y'));
    assert_ne!(app.settings.as_ref().unwrap().current().unwrap().value, before);
}

#[test]
fn a_button_asks_before_it_runs_and_escape_closes_the_page() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "rescan");
    let page = app.settings.as_ref().unwrap();
    assert_eq!(page.current().map(|e| (e.kind, e.key.as_str())), Some((Kind::Button, "library.rescan")));
    press(&mut app, KeyCode::Enter);
    assert!(app.settings.as_ref().unwrap().question().is_some_and(|q| q.contains("Press y to run it")));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert!(app.settings.is_none());
}

#[test]
fn an_unmapped_key_keeps_the_page_and_ctrl_c_twice_still_quits() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    for code in [KeyCode::Tab, KeyCode::F(5), KeyCode::Insert] {
        press(&mut app, code);
        assert!(app.settings.is_some(), "{code:?} dropped the page");
    }
    app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT));
    assert!(app.settings.is_some());
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.quit, "Ctrl+C twice did not quit with the page open");
}

#[test]
fn left_on_a_toggle_leaves_it_and_an_empty_search_says_so() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "gapless");
    assert_eq!(key(&app), "playback.gapless");
    press(&mut app, KeyCode::Left);
    let page = app.settings.as_ref().unwrap();
    assert_eq!(page.mode(), Mode::List);
    search(&mut app, "zzqqxx");
    assert_eq!(app.settings.as_ref().unwrap().count(), 0);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("No setting matches."), "{screen}");
}

#[test]
fn space_and_backspace_change_nothing() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    let before = key(&app);
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Backspace);
    let page = app.settings.as_ref().unwrap();
    assert_eq!((page.mode(), page.notice.as_str()), (Mode::List, ""));
    assert_eq!(key(&app), before);
}

#[test]
fn turning_ratings_off_on_the_page_hides_the_stars_at_once() {
    let _turn = turn();
    let mut app = app(true, false);
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 80, 24);
    typed(&mut app, "*3");
    assert!(settle(&mut app, 80, 24).contains('\u{2605}'));
    open(&mut app);
    search(&mut app, "ratings");
    assert_eq!(key(&app), "library.ratings");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.settings.as_ref().unwrap().mode(), Mode::Ask, "a switch this wide asks first");
    settle(&mut app, 80, 24);
    press(&mut app, KeyCode::Char('y'));
    assert!(app.settings.as_ref().unwrap().notice.starts_with("Changed"), "{}", app.settings.as_ref().unwrap().notice);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert!(app.settings.is_none());
    assert!(!settle(&mut app, 80, 24).contains('\u{2605}'), "stars stayed on screen with ratings off");
}

#[test]
fn a_long_value_leaves_the_title_room_at_40_columns_and_the_instruction_stays() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "gapless");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 40, 20);
    assert!(screen.contains("Press y to") && screen.contains("any other key to leave it"), "{screen}");
    assert!(screen.lines().any(|l| l.starts_with("> ") && l.chars().filter(|c| c.is_alphabetic()).count() >= 6), "{screen}");
}

/// The row with this key, found on the page without a search.
fn go_to(app: &mut App, wanted: &str) {
    press(app, KeyCode::Home);
    for _ in 0..app.settings.as_ref().unwrap().count() {
        if key(app) == wanted {
            return;
        }
        press(app, KeyCode::Down);
    }
    panic!("no row {wanted}");
}

/// Two servers and two plugins, made as Chilpa keeps them. No server answers: nothing listens on port 9.
fn servers_and_plugins(root: &std::path::Path) {
    fn library(at: &std::path::Path) -> Option<std::path::PathBuf> {
        std::fs::read_dir(at).ok()?.flatten().map(|e| e.path()).find_map(|path| {
            if path.is_dir() { library(&path) } else { path.file_name().is_some_and(|n| n == "library.db").then_some(path) }
        })
    }
    let mut sql = String::new();
    for (instance, label) in [("3f9c2a7be41d8056", "Attic"), ("9d01c44be7a25f13", "Cellar")] {
        sql += &format!("INSERT INTO sources (provider, instance, label, kind) VALUES ('subsonic', '{instance}', '{label}', 'server'); INSERT INTO servers (source_id, address, added_at) VALUES (last_insert_rowid(), 'http://127.0.0.1:9', 0);");
    }
    let out = std::process::Command::new("sqlite3").args(["-cmd", ".timeout 10000"]).arg(library(&root.join("data")).expect("library.db")).arg(sql).output().expect("the sqlite3 program is needed for this test");
    assert!(out.status.success(), "sqlite3: {}", String::from_utf8_lossy(&out.stderr));
    common::no_catalog_is_fetched();
    for id in ["app.example.first", "app.example.second"] {
        let folder = chilpa_api::Chilpa::plugins_dir().join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("manifest.json"), format!(r#"{{"id":"{id}","name":"{id}","version":"1.0.0","api_version":1,"kind":"source","capabilities":[{{"type":"register_source"}}]}}"#)).unwrap();
        std::fs::write(folder.join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    }
}

#[test]
#[cfg_attr(windows, ignore = "needs the sqlite3 program")]
fn a_server_found_by_its_name_opens_on_the_servers_page_and_escape_comes_back_to_it() {
    let turn = turn();
    servers_and_plugins(&turn);
    let mut app = app(true, false);
    open(&mut app);
    search(&mut app, "cellar");
    let row = key(&app);
    assert!(row.starts_with("sources.server/"), "{row}");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("opens page") && screen.contains("Enter opens the page.") && app.hints().contains("Enter open the page"), "{screen}");
    press(&mut app, KeyCode::Enter);
    assert!(app.settings.is_none());
    assert_eq!(app.servers_page.as_ref().and_then(|p| p.current()).map(|r| (r.name.as_str(), r.enabled)), Some(("Cellar", true)));
    // Switched there, and the row says so on the way back, with the search as it was.
    press(&mut app, KeyCode::Char('d'));
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Esc);
    assert!(app.servers_page.is_none());
    let page = app.settings.as_ref().expect("the settings again");
    assert_eq!((page.query(), page.count(), page.current().unwrap().key.as_str()), ("cellar", 1, row.as_str()));
    // Chilpa switches it on a thread of its own; the row is read again every second until it says so.
    common::wait(&mut app, "the row says that the server is off", |a| a.settings.as_ref().and_then(|p| p.current()).is_some_and(|e| e.shown() == "Disabled"));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert!(app.settings.is_none() && app.active_full_page().is_none());
}

#[test]
#[cfg_attr(windows, ignore = "needs the sqlite3 program")]
fn every_row_with_a_page_opens_it_on_the_same_thing_and_escape_comes_back() {
    let turn = turn();
    servers_and_plugins(&turn);
    let mut app = app(true, false);
    // As the program does before its window opens: without it Chilpa lists no plugin.
    app.api.start_plugins();
    common::wait(&mut app, "both plugins are listed", |a| a.api.plugins().len() == 2);
    open(&mut app);
    let rows: Vec<String> = chilpa_chiltuipa_settings::read(&mut app.api).into_iter().filter(|e| e.kind == Kind::Link).map(|e| e.key).collect();
    if cfg!(target_os = "linux") {
        assert!(["audio.hifiWizard", "audio.wizard"].iter().all(|w| rows.iter().any(|r| r == w)), "{rows:?}");
    }
    assert_eq!(rows.iter().filter(|r| r.starts_with("library.folder/")).count(), 1);
    for wanted in ["audio.device", "library.folders", "blacklist.manage", "sources.addServer", "sources.plugin/app.example.second"] {
        assert!(rows.iter().any(|r| r == wanted), "{wanted} opens no page: {rows:?}");
    }
    assert_eq!(rows.iter().filter(|r| r.starts_with("sources.server/")).count(), 2);
    for row in rows {
        go_to(&mut app, &row);
        press(&mut app, KeyCode::Enter);
        settle(&mut app, 100, 30);
        assert!(app.settings.is_none(), "{row}");
        let right = match page_of(&row).unwrap() {
            Page::Server(id) => app.servers_page.as_ref().and_then(|p| p.current()).is_some_and(|r| r.id == id),
            Page::NewServer => app.servers_page.as_ref().is_some_and(|p| *p.mode() == chilpa_chiltuipa_serverlist::Mode::Kind),
            Page::Plugin(Some(id)) => {
                common::wait(&mut app, "the plugin under the cursor", |a| a.plugins.as_ref().and_then(|p| p.current()).is_some_and(|p| p.id == id));
                true
            }
            Page::Plugin(None) => app.plugins.is_some(),
            Page::Outputs => app.outputs.as_ref().and_then(|p| p.current()).is_some_and(|o| o.id == "file:capture"),
            Page::Folders(None) => app.folders.as_ref().is_some_and(|p| !p.lines.is_empty()),
            Page::Folders(Some(path)) => folder_under_the_cursor(&app) == Some(path),
            Page::Blacklist => app.blocklist.is_some(),
        };
        assert!(right, "{row}: the wrong page, or the cursor is on something else");
        // Adding a server is a step of its own page: Escape leaves that first.
        for _ in 0..2 {
            if app.settings.is_none() {
                press(&mut app, KeyCode::Esc);
            }
        }
        assert!(app.settings.is_some(), "{row}: Escape did not come back");
        assert_eq!(key(&app), row);
    }
}

/// The path of the folder under the cursor of the folders page.
fn folder_under_the_cursor(app: &App) -> Option<String> {
    let page = app.folders.as_ref()?;
    match page.lines.get(page.cursor)? {
        chiltuipa::app::FolderLine::Root { path, .. } => Some(path.clone()),
        _ => None,
    }
}

#[test]
fn a_folder_found_by_its_name_opens_on_the_folders_page_and_escape_comes_back_to_it() {
    let turn = turn();
    // Sorts after "music", so that the cursor has to move to it.
    let vinyl = turn.join("vinyl");
    common::many(&vinyl, 1);
    let mut app = app(true, false);
    assert!(app.api.start_scan(&vinyl), "{}", app.api.now_playing().error);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while app.api.scan_status().running {
        assert!(std::time::Instant::now() < until, "the second folder was never read");
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    open(&mut app);
    search(&mut app, "vinyl");
    let page = app.settings.as_ref().unwrap();
    assert_eq!((page.count(), page.current().unwrap().title.as_str()), (1, "vinyl"));
    let row = key(&app);
    press(&mut app, KeyCode::Enter);
    assert_eq!(folder_under_the_cursor(&app).as_deref(), row.strip_prefix("library.folder/"));
    assert!(row.ends_with("vinyl"), "{row}");
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Esc);
    let page = app.settings.as_ref().expect("the settings again");
    assert_eq!((page.query(), page.current().unwrap().key.as_str()), ("vinyl", row.as_str()));
    // Taken out of the library there, its row is gone here.
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('d'));
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Char('y'));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.settings.as_ref().expect("the settings again").count(), 0);
}

#[test]
fn an_album_taken_out_of_the_library_is_brought_back_on_the_page() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    go_to(&mut app, "library.removedAlbums");
    let screen = settle(&mut app, 120, 30);
    assert!(screen.contains("No album has been removed"), "{screen}");
    let album = |app: &mut App| app.api.albums_sorted(chilpa_api::AlbumSort::Title, 100, 0).into_iter().find(|a| a.title == "Morning Field").map(|a| a.id);
    let id = album(&mut app).expect("the album");
    assert!(app.api.remove_album_from_library(id));
    assert_eq!(album(&mut app), None);
    open(&mut app);
    search(&mut app, "morning");
    assert_eq!(key(&app), format!("library.removedAlbum/{id}"));
    let about = app.settings.as_ref().unwrap().current().unwrap().description.clone();
    assert!(about.contains("Anna Bell") && about.contains("3 tracks"), "{about}");
    press(&mut app, KeyCode::Enter);
    assert!(app.settings.as_ref().unwrap().question().is_some_and(|q| q.starts_with("Bring back \"Morning Field\"")));
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(app.settings.as_ref().unwrap().notice, "The album is back in the library.");
    assert_eq!(app.api.removed_albums_json(), "[]");
    assert_eq!(album(&mut app), Some(id));
}

/// The cache folder and the changelog leave the program; where nothing can open them, the whole address is there to copy.
#[test]
fn the_cache_folder_and_the_changelog_are_opened_or_shown_whole() {
    let _turn = turn();
    let mut app = app(true, false);
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    for (row, begins, opened) in [("storage.open", "file:///", "Opened in the file manager."), ("updates.changelog", chiltuipa::intro::CHANGES_URL, "Opened in the browser.")] {
        for works in [true, false] {
            let hook = asked.clone();
            app.open_url = Some(Box::new(move |url| {
                hook.lock().unwrap().push(url.to_string());
                if works { Ok(()) } else { Err("Copy it.".to_string()) }
            }));
            open(&mut app);
            go_to(&mut app, row);
            press(&mut app, KeyCode::Enter);
            let address = asked.lock().unwrap().pop().unwrap_or_else(|| panic!("{row}: nothing was opened"));
            assert!(address.starts_with(begins), "{address}");
            let page = app.settings.as_ref().unwrap();
            assert_eq!(page.notice, if works { opened } else { "Copy it." });
            assert_eq!(page.address(), if works { None } else { Some(address.as_str()) });
        }
    }
}

#[test]
fn the_analysis_inventory_says_how_many_tracks_are_done_and_stands_on_the_row_that_does_the_rest() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    go_to(&mut app, "library.analysis.inventory");
    press(&mut app, KeyCode::Enter);
    assert_eq!(key(&app), "library.analysis");
    let notice = &app.settings.as_ref().unwrap().notice;
    assert!(notice.starts_with("Local tracks: 6 "), "{notice}");
}

#[test]
fn another_way_out_of_the_opened_page_does_not_bring_the_settings_back() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    go_to(&mut app, "library.folders");
    press(&mut app, KeyCode::Enter);
    app.open_blacklist();
    press(&mut app, KeyCode::Esc);
    assert!(app.settings.is_none() && app.active_full_page().is_none(), "the page was opened by name, not from the settings");
}

/// Rows that neither change here nor open a page, each with its reason. A new row of Chilpa's that is a dead end
/// here fails the test below; whoever adds it to this list has looked.
const SAID: &[(&str, Kind)] = &[
    // No album was removed in this library, and the row says so. With one, its row brings it back.
    ("library.removedAlbums", Kind::Info),
    // Held off by this program, and the row says why.
    ("integrations.proxy.enabled", Kind::Fixed),
    ("integrations.lyrics.service", Kind::Fixed),
];

#[test]
fn every_row_is_changed_here_opens_a_page_or_says_why_not() {
    let _turn = turn();
    common::no_catalog_is_fetched();
    let mut app = app(true, false);
    // As the program does before its window opens: the two switches for sending listens belong to what this starts.
    // There is no account here, so nothing is sent.
    app.api.start_scrobbling();
    // Switches that bring out rows which are hidden while they are off.
    for (key, value) in [("integrations.discord.enabled", "true"), ("integrations.discord.upload", "true"), ("library.protect", "true"), ("appearance.background", "wallpaper")] {
        app.run("settings.set", &serde_json::json!({"key": key, "argument": value}));
    }
    app.notice.clear();
    app.open_url = Some(Box::new(|_| Ok(())));
    open(&mut app);
    let all: Vec<String> = chiltuipa::services::told(chilpa_chiltuipa_settings::read(&mut app.api)).into_iter().map(|e| e.key).collect();
    assert!(!all.iter().any(|key| key == "navigation.sidebar"), "a terminal has no sidebar to arrange");
    assert!(all.len() >= 80, "{}", all.len());
    let mut dead = Vec::new();
    for row in all {
        // These two change every other row (what may be reached, the words this test reads) and have tests of their own.
        if matches!(row.as_str(), "integrations.offline" | "appearance.language") {
            continue;
        }
        open(&mut app);
        let page = app.settings.as_mut().unwrap();
        page.select_key(&row);
        if key(&app) != row {
            continue; // Gone after a change of another row.
        }
        let before = app.settings.as_ref().unwrap().current().unwrap().clone();
        if let Some((_, kind)) = SAID.iter().find(|(said, _)| *said == row) {
            press(&mut app, KeyCode::Enter);
            let page = app.settings.as_ref().unwrap();
            if before.kind != *kind || page.notice.is_empty() {
                dead.push(format!("{row}: {:?}, {:?}", before.kind, page.notice));
            }
            continue;
        }
        match before.kind {
            Kind::Toggle | Kind::Choice | Kind::Slider => {
                if before.kind == Kind::Choice && before.values.len() < 2 {
                    continue; // One choice on this computer (its only sound system).
                }
                press(&mut app, if before.kind == Kind::Slider { KeyCode::Left } else { KeyCode::Enter });
                let asked = app.settings.as_ref().unwrap().mode() == Mode::Ask;
                // Another sound system is asked about and not taken: the test makes no sound on a real one.
                let sound = row == "audio.backend";
                if asked {
                    settle(&mut app, 100, 30);
                    press(&mut app, KeyCode::Char(if sound { 'n' } else { 'y' }));
                }
                let page = app.settings.as_ref().unwrap();
                if !page.notice.starts_with("Changed") && !(sound && asked) {
                    dead.push(format!("{row}: {}", page.notice));
                }
            }
            Kind::Text => {
                press(&mut app, KeyCode::Enter);
                before.value.chars().for_each(|_| press(&mut app, KeyCode::Backspace));
                let text = if row.ends_with(".url") { "http://127.0.0.1:9" } else { "/x" };
                typed(&mut app, text);
                press(&mut app, KeyCode::Enter);
                let page = app.settings.as_ref().unwrap();
                if !page.notice.starts_with("Changed") {
                    dead.push(format!("{row}: {}", page.notice));
                }
            }
            Kind::Secret => {
                press(&mut app, KeyCode::Enter);
                if app.settings.as_ref().unwrap().mode() != Mode::Type {
                    dead.push(row.clone());
                }
                press(&mut app, KeyCode::Esc);
            }
            Kind::Button => {
                press(&mut app, KeyCode::Enter);
                if app.settings.as_ref().unwrap().mode() != Mode::Ask {
                    dead.push(row.clone());
                }
                press(&mut app, KeyCode::Esc);
            }
            Kind::Link => {
                press(&mut app, KeyCode::Enter);
                if app.settings.is_some() || app.active_full_page().is_none() {
                    dead.push(row.clone());
                }
            }
            Kind::Web | Kind::Place => {
                press(&mut app, KeyCode::Enter);
                let page = app.settings.as_ref().unwrap();
                if !page.notice.starts_with("Opened") {
                    dead.push(format!("{row}: {}", page.notice));
                }
            }
            // It waits for another setting, or only tells what another one acts on: the cursor goes there.
            Kind::Fixed | Kind::Info => {
                press(&mut app, KeyCode::Enter);
                if key(&app) == row {
                    dead.push(format!("{row}: {}", app.settings.as_ref().unwrap().notice));
                }
            }
        }
    }
    assert!(dead.is_empty(), "dead ends:\n{}", dead.join("\n"));
}

/// The buttons that Chilpa's own window runs itself, and the facade does not know.
#[test]
fn rescan_reads_the_folders_again_and_a_token_is_never_on_the_screen() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    go_to(&mut app, "library.rescan");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(app.settings.as_ref().unwrap().notice, "Reading the folders of the library again");
    common::wait(&mut app, "the folders were read", |a| a.notice.starts_with("The library was read again"));
    go_to(&mut app, "integrations.gnufm.key");
    press(&mut app, KeyCode::Enter);
    app.paste("k3y-of-mine\nand more");
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains(&"\u{2022}".repeat(11)) && !screen.contains("k3y-of-mine"), "{screen}");
    // Letters that are keys elsewhere are text here.
    typed(&mut app, "q:?");
    assert!(app.command.is_none() && app.sheet.is_none() && app.settings.is_some());
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 100, 30);
    assert!(!screen.contains("k3y-of-mine"), "{screen}");
    assert_eq!(app.settings.as_ref().unwrap().current().unwrap().shown(), "set");
    assert_eq!(app.api.preference("integrations.gnufm.key").as_deref(), Some("k3y-of-mineq:?"));
}

/// Over SSH no browser opens, and the address is all the listener has: none of it may be cut off.
#[test]
fn an_address_that_no_browser_took_is_on_the_screen_whole() {
    const WHY: &str = "No local browser available. Copy the address shown on the page.";
    let _turn = turn();
    let mut app = app(true, false);
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let hook = asked.clone();
    app.open_url = Some(Box::new(move |url| {
        hook.lock().unwrap().push(url.to_string());
        Err(WHY.to_string())
    }));
    let start = "https://libre.example.org/api/auth/?api_key=0123456789abcdefghijklmnopqrstuv&token=";
    let address = format!("{start}{}", "ABCDEFGHIJKLMNOPQRSTUVWXYZ".chars().cycle().take(100 - start.len()).collect::<String>());
    assert_eq!(address.len(), 100);
    let row = |value: &str| chilpa_chiltuipa_settings::Entry {
        section: "integrations".into(),
        place: "Integrations".into(),
        group: "Last.fm".into(),
        key: "integrations.lastfm.account".into(),
        title: "Account".into(),
        description: "Allow Chilpa on Last.fm; this updates by itself.".into(),
        kind: Kind::Web,
        caution: Caution::None,
        action: "Open Last.fm".into(),
        value: value.into(),
        options: Vec::new(),
        values: Vec::new(),
        held: None,
    };
    // Drawn without a tick: a tick reads the section again, and this row is not one of Chilpa's.
    let look = |app: &mut App, width: u16| {
        let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 24)).unwrap();
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        common::text(screen.backend())
    };
    for reader in [false, true] {
        if reader {
            app.reader = chiltuipa::reader::Reader::new(chiltuipa::reader::Wanted::On);
        }
        for width in [80, 40] {
            app.settings = Some(chilpa_chiltuipa_settings::Model::new(vec![row(&address)]));
            let before = look(&mut app, width);
            assert!(!before.contains("https://"), "{before}");
            press(&mut app, KeyCode::Enter);
            assert_eq!(asked.lock().unwrap().pop().as_deref(), Some(address.as_str()));
            let screen = look(&mut app, width);
            let joined: String = screen.lines().map(str::trim_end).collect();
            assert!(joined.contains(&address), "{width} columns, reader {reader}:\n{screen}");
            let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(reader || words.contains(WHY), "{width} columns:\n{screen}");
            // The next key puts the explanation back.
            press(&mut app, KeyCode::Down);
            let after = look(&mut app, width);
            assert!(!after.contains("https://"), "{after}");
        }
    }
    // What is no web address is refused, and not offered for copying.
    app.settings = Some(chilpa_chiltuipa_settings::Model::new(vec![row("file:///x")]));
    press(&mut app, KeyCode::Enter);
    let page = app.settings.as_ref().unwrap();
    assert!(page.address().is_none() && page.notice.starts_with("Refused"), "{}", page.notice);
    assert!(asked.lock().unwrap().is_empty());
}
