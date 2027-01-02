//! Language overrides (`--language CODE`) and `:language` / `:go language` / Settings choice.

mod common;

use chiltuipa::app::App;
use common::{app, settle, turn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn run_with_timeout(cmd: &mut Command, limit: Duration) -> std::process::Output {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn chiltuipa subprocess");
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait().expect("poll chiltuipa subprocess") {
            Some(_) => return child.wait_with_output().expect("collect chiltuipa output"),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let out = child.wait_with_output().expect("reap timed-out subprocess");
                panic!(
                    "subprocess timed out after {:?}; stderr={}",
                    limit,
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c { '\n' => KeyCode::Enter, '\u{1b}' => KeyCode::Esc, c => KeyCode::Char(c) };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

#[test]
fn unknown_language_flag_lists_codes_with_exit_2() {
    let out = run_with_timeout(
        Command::new(env!("CARGO_BIN_EXE_chiltuipa"))
            .args(["--language", "xx"])
            .stdin(Stdio::null()),
        Duration::from_secs(15),
    );
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    for code in chilpa_i18n::languages() {
        assert!(err.contains(code), "missing {code} in {err:?}");
    }
    assert!(err.contains("ko"), "missing ko in {err:?}");
    assert_eq!(err.trim().lines().count(), 1, "one plain sentence: {err:?}");
}

#[test]
fn language_flag_overrides_saved_and_env_without_saving() {
    let room = common::room("lang-flag", "override");
    let conf_dir = room.dir.join("config").join("chilpa");
    std::fs::create_dir_all(&conf_dir).unwrap();
    let conf = conf_dir.join("settings.conf");
    std::fs::write(&conf, "language = fr\n").unwrap();

    // First verify in the spawned binary (first message on, and settings.conf untouched).
    let out = run_with_timeout(
        Command::new(env!("CARGO_BIN_EXE_chiltuipa"))
            .args(["--language", "de", "--probe"])
            .env("HOME", &room.dir)
            .env("XDG_CONFIG_HOME", room.dir.join("config"))
            .env("XDG_DATA_HOME", room.dir.join("data"))
            .env("XDG_CACHE_HOME", room.dir.join("cache"))
            .env("LANG", "es_ES.UTF-8")
            .stdin(Stdio::null()),
        Duration::from_secs(15),
    );
    let _ = out.status;
    let after_bin = std::fs::read_to_string(&conf).unwrap_or_default();
    assert!(after_bin.contains("language = fr"), "settings.conf must stay untouched by --language: {after_bin}");

    // Now verify in-process after Chilpa::new() resets the saved/env language.
    chiltuipa::services::set_language_override(chiltuipa::services::parse_language_code("de").unwrap());
    let api = chiltuipa::services::new_facade();
    assert_eq!(api.language(), "de", "--language must win over saved language = fr and hold after facade init");
    chilpa_i18n::set_language("en");
    let after = std::fs::read_to_string(&conf).unwrap_or_default();
    assert!(after.contains("language = fr"), "settings.conf must not be overwritten: {after}");
}

#[test]
fn settings_and_language_menu_show_self_names_and_save() {
    let _dir = turn();
    let mut app = app(true, false);

    // Ensure `appearance.language` exists on the settings page and contains self-names.
    app.open_settings();
    let _screen = settle(&mut app, 100, 30);
    assert!(app.settings.is_some());
    let entries = chilpa_chiltuipa_settings::read(&mut app.api);
    let lang = entries.iter().find(|e| e.key == "appearance.language").expect("appearance.language on settings page");
    assert!(lang.options.iter().any(|o| o == "Deutsch"), "Deutsch in {:?}", lang.options);
    assert!(lang.options.iter().any(|o| o == "日本語"), "日本語 in {:?}", lang.options);

    // Changing appearance.language directly on `:go settings` saves and rebuilds labels.
    app.settings.as_mut().unwrap().select_key("appearance.language");
    assert_eq!(app.settings.as_ref().unwrap().current().map(|e| e.key.as_str()), Some("appearance.language"));
    for _ in 0..lang.values.len() {
        if app.settings.as_ref().unwrap().current().is_some_and(|e| e.value == "de") {
            break;
        }
        app.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    }
    assert_eq!(app.api.language(), "de", "changing appearance.language on settings page should apply immediately");
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    // Re-read through a fresh facade (checking `choose_language` actually persisted).
    let fresh_after_settings = chiltuipa::services::new_facade();
    assert_eq!(fresh_after_settings.language(), "de", "settings page language change must persist to next start");
    drop(fresh_after_settings);
    chilpa_i18n::set_language("en");
    press(&mut app, "\u{1b}");
    press(&mut app, ":language en\n");
    assert_eq!(app.api.language(), "en");

    // `:go language` opens the language menu with self-names and saves the selected language.
    press(&mut app, ":go language\n");
    let menu = app.menu.as_ref().expect(":go language opens the menu");
    let labels: Vec<&str> = menu.entries.iter().map(|(_, text)| text.as_str()).collect();
    assert!(labels.contains(&"Deutsch"), "missing Deutsch in {labels:?}");
    assert!(labels.contains(&"日本語"), "missing 日本語 in {labels:?}");

    let de_idx = menu.entries.iter().position(|(act, _)| act == "language:de").unwrap();
    app.menu.as_mut().unwrap().cursor = de_idx;
    press(&mut app, "\n");
    assert!(app.menu.is_none());
    assert_eq!(app.api.language(), "de");
    chilpa_api::settle_preferences(std::time::Duration::from_secs(5));
    let fresh_after_menu = chiltuipa::services::new_facade();
    assert_eq!(fresh_after_menu.language(), "de", ":go language selection must persist to next start");
    drop(fresh_after_menu);

    // `:language en` sets English back cleanly.
    press(&mut app, ":language en\n");
    assert_eq!(app.api.language(), "en");
    chiltuipa::services::clear_language_override();
}

#[test]
fn korean_flag_and_menu_and_settings_persist_without_breaking_saved_lang() {
    let room = common::room("lang-flag", "korean");
    let conf_dir = room.dir.join("config").join("chilpa");
    std::fs::create_dir_all(&conf_dir).unwrap();
    let conf = conf_dir.join("settings.conf");
    std::fs::write(&conf, "language = fr\n").unwrap();

    // `--language ko` must exit cleanly without overwriting settings.conf.
    let out = run_with_timeout(
        Command::new(env!("CARGO_BIN_EXE_chiltuipa"))
            .args(["--language", "ko", "--probe"])
            .env("HOME", &room.dir)
            .env("XDG_CONFIG_HOME", room.dir.join("config"))
            .env("XDG_DATA_HOME", room.dir.join("data"))
            .env("XDG_CACHE_HOME", room.dir.join("cache"))
            .env("LANG", "en_US.UTF-8")
            .stdin(Stdio::null()),
        Duration::from_secs(15),
    );
    assert!(out.status.success(), "expected --language ko --probe to succeed: {:?}", String::from_utf8_lossy(&out.stderr));
    let after_bin = std::fs::read_to_string(&conf).unwrap_or_default();
    assert!(after_bin.contains("language = fr"), "settings.conf must stay untouched by --language ko: {after_bin}");
    drop(room);

    let _dir = turn();
    chiltuipa::services::clear_language_override();
    let mut app = app(true, false);

    // Settings and `:go language` both offer 한국어.
    let entries = chiltuipa::services::told(chilpa_chiltuipa_settings::read(&mut app.api));
    let lang = entries.iter().find(|e| e.key == "appearance.language").expect("appearance.language");
    assert!(lang.values.iter().any(|v| v == "ko"), "ko missing in {:?}", lang.values);
    assert!(lang.options.iter().any(|o| o == "한국어"), "한국어 missing in {:?}", lang.options);

    press(&mut app, ":go language\n");
    let menu = app.menu.as_ref().expect(":go language opens the menu");
    let ko_idx = menu.entries.iter().position(|(act, label)| act == "language:ko" && label == "한국어").expect("language:ko / 한국어 in menu");
    app.menu.as_mut().unwrap().cursor = ko_idx;
    press(&mut app, "\n");
    assert!(chiltuipa::lang::is_korean(), "selecting 한국어 activates Korean");
    assert_eq!(chiltuipa::services::current_language(&app.api), "ko");
    assert_eq!(app.api.language(), "en", "chilpa_i18n stays on en while ko is active");
    chilpa_api::settle_preferences(Duration::from_secs(5));

    // A fresh facade with empty override reads saved `ui.language = ko`.
    let fresh = chiltuipa::services::new_facade();
    assert_eq!(chiltuipa::services::current_language(&fresh), "ko");
    drop(fresh);

    // Switching back to English clears Korean mode and `ui.language`.
    press(&mut app, ":language en\n");
    assert!(!chiltuipa::lang::is_korean());
    assert_eq!(chiltuipa::services::current_language(&app.api), "en");
    chilpa_api::settle_preferences(Duration::from_secs(5));
    assert!(
        app.api.preference(chiltuipa::lang::PREF_KEY).as_deref().unwrap_or("").is_empty(),
        "switching to en clears ui.language"
    );
    chiltuipa::services::clear_language_override();
}

#[test]
fn korean_system_locale_selects_korean_when_no_language_saved() {
    let room = common::room("lang-locale", "korean");
    chiltuipa::services::clear_language_override();
    let saved_all = std::env::var_os("LC_ALL");
    let saved_msg = std::env::var_os("LC_MESSAGES");
    let saved_lang = std::env::var_os("LANG");
    let _ = &room;

    std::env::set_var("LC_ALL", "ko_KR.UTF-8");
    let api = chiltuipa::services::new_facade();
    assert!(chiltuipa::lang::is_korean(), "LC_ALL=ko_KR.UTF-8 must activate Korean");
    assert_eq!(chiltuipa::services::current_language(&api), "ko");
    drop(api);

    std::env::remove_var("LC_ALL");
    std::env::set_var("LC_MESSAGES", "ko-KR");
    let api = chiltuipa::services::new_facade();
    assert!(chiltuipa::lang::is_korean(), "LC_MESSAGES=ko-KR must activate Korean");
    drop(api);

    std::env::remove_var("LC_MESSAGES");
    std::env::set_var("LANG", "ko_KR.UTF-8");
    let api = chiltuipa::services::new_facade();
    assert!(chiltuipa::lang::is_korean(), "LANG=ko_KR.UTF-8 must activate Korean");
    drop(api);

    std::env::set_var("LANG", "en_US.UTF-8");
    let api = chiltuipa::services::new_facade();
    assert!(!chiltuipa::lang::is_korean(), "LANG=en_US.UTF-8 must not activate Korean");
    drop(api);

    match saved_all { Some(v) => std::env::set_var("LC_ALL", v), None => std::env::remove_var("LC_ALL") }
    match saved_msg { Some(v) => std::env::set_var("LC_MESSAGES", v), None => std::env::remove_var("LC_MESSAGES") }
    match saved_lang { Some(v) => std::env::set_var("LANG", v), None => std::env::remove_var("LANG") }
    chiltuipa::services::clear_language_override();
}

#[test]
fn invalid_utf8_settings_conf_stays_unchanged_and_korean_choice_errors() {
    let room = common::room("lang-invalid-utf8", "korean");
    chiltuipa::services::clear_language_override();
    let conf_dir = room.dir.join("config").join("chilpa");
    std::fs::create_dir_all(&conf_dir).unwrap();
    let conf = conf_dir.join("settings.conf");
    let original_bytes = b"language = fr\nbad = \xff\xfe\xfd\n".to_vec();
    std::fs::write(&conf, &original_bytes).unwrap();

    let mut api = chiltuipa::services::new_facade();
    let err = chiltuipa::services::choose_language(&mut api, "ko")
        .expect_err("invalid UTF-8 settings.conf must fail to persist Korean");
    assert!(!err.is_empty(), "error message must be non-empty");
    chilpa_api::settle_preferences(Duration::from_secs(5));
    let after_bytes = std::fs::read(&conf).unwrap();
    assert_eq!(after_bytes, original_bytes, "damaged settings.conf must stay byte-for-byte unchanged");
    chiltuipa::services::clear_language_override();
}

#[test]
fn choosing_fr_then_ko_at_once_keeps_both_and_offline_guard() {
    let room = common::room("lang-racy", "korean");
    chiltuipa::services::clear_language_override();
    let conf_dir = room.dir.join("config").join("chilpa");
    std::fs::create_dir_all(&conf_dir).unwrap();
    let conf = conf_dir.join("settings.conf");

    let mut api = chiltuipa::services::new_facade();
    api.remember_preference("integrations.offline", "true");
    chiltuipa::services::choose_language(&mut api, "fr").expect("choose fr");
    chiltuipa::services::choose_language(&mut api, "ko").expect("choose ko immediately after fr");
    chilpa_api::settle_preferences(Duration::from_secs(5));

    let text = std::fs::read_to_string(&conf).expect("read settled settings.conf");
    assert!(text.contains("integrations.offline"), "integrations.offline missing from:\n{text}");
    assert!(text.contains("language = fr"), "language = fr missing from:\n{text}");
    assert!(text.contains("ui.language = ko"), "ui.language = ko missing from:\n{text}");

    let fresh = chiltuipa::services::new_facade();
    assert_eq!(chiltuipa::services::current_language(&fresh), "ko");
    assert_eq!(fresh.settings().language, "fr");
    assert_eq!(fresh.preference("integrations.offline").as_deref(), Some("true"));
    chiltuipa::services::clear_language_override();
}

/// What is written on the plain terminal, before and after the window, is in Korean too.
#[cfg(unix)]
#[test]
fn korean_reaches_the_plain_terminal() {
    let out = run_with_timeout(
        Command::new(env!("CARGO_BIN_EXE_chiltuipa"))
            .args(["--language", "ko", "seek"])
            .stdin(Stdio::null()),
        Duration::from_secs(15),
    );
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("seek에는 시간 오프셋이나 위치 하나가 필요합니다"), "{err:?}");

    let _dir = turn();
    chiltuipa::services::set_language_override("ko");
    let said = chiltuipa::player::start::reads_on();
    chiltuipa::services::clear_language_override();
    assert!(said.starts_with("chiltuipa가 백그라운드에서 음악 서버를 계속 읽는 중입니다."), "{said:?}");
}
