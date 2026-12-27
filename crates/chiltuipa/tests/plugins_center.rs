//! The plugins page's catalog, install, permissions, updates, repositories,
//! ZIP install, settings form, browser/SSH sign-in, and screen-reader output
//! against the real facade. Nothing here plays sound or opens a real browser.

mod common;

use chiltuipa::app::App;
use chiltuipa::reader::{Reader, Wanted};
use common::{app, settle, turn, wait};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_in(app: &mut App, text: &str) {
    text.chars().for_each(|c| press(app, KeyCode::Char(c)));
}

fn open(app: &mut App) {
    app.run("commands.open", &serde_json::Value::Null);
    type_in(app, "plugins");
    press(app, KeyCode::Enter);
    assert!(app.plugins.is_some(), "the plugins page did not open");
    wait(app, "plugin center snapshot loaded", |a| {
        a.plugins
            .as_ref()
            .is_some_and(|p| p.has_loaded() && !p.busy())
    });
}

/// Builds an uncompressed (STORE) ZIP archive in memory so tests need no extra zip dependency.
fn zip_bytes(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, body, mode) in files {
        let offset = out.len() as u32;
        let crc = crc32(body);
        let size = body.len() as u32;
        let name_bytes = name.as_bytes();
        let nlen = name_bytes.len() as u16;
        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(body);
        // Central directory header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&0x031eu16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&nlen.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&(mode << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Minimal valid WASM plugin module exporting memory, chilpa_alloc, and chilpa_api_version = 1.
fn wasm_stub() -> Vec<u8> {
    let mut out = vec![
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic + version
        0x01, 10, 0x02, 0x60, 0x01, 0x7f, 0x01, 0x7f, 0x60, 0x00, 0x01, 0x7f, // Type section
        0x03, 3, 0x02, 0x00, 0x01, // Function section
        0x05, 3, 0x01, 0x00, 0x01, // Memory section
        0x07, 46, 0x03, // Export section (3 exports)
    ];
    out.push(6);
    out.extend_from_slice(b"memory");
    out.extend_from_slice(&[0x02, 0x00]);
    out.push(12);
    out.extend_from_slice(b"chilpa_alloc");
    out.extend_from_slice(&[0x00, 0x00]);
    out.push(18);
    out.extend_from_slice(b"chilpa_api_version");
    out.extend_from_slice(&[0x00, 0x01]);
    out.extend_from_slice(&[
        0x0a, 12, 0x02, // Code section (2 bodies)
        0x05, 0x00, 0x41, 0x80, 0x20, 0x0b, // i32.const 4096
        0x04, 0x00, 0x41, 0x01, 0x0b, // i32.const 1
    ]);
    out
}

#[cfg(target_os = "linux")] // a program as a plugin runs only on Linux: Chilpa's sandbox, and bash
fn install_test_server_plugin(root: &std::path::Path) {
    let dir = root.join("com.test.server");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        r#"{"id":"com.test.server","name":"Test Server","version":"1.0.0","author":"Test","api_version":1,"kind":"source","runtime":"process","description":"Mock server plugin","capabilities":[{"type":"register_source"},{"type":"network","domains":["example.test"]}]}"#,
    )
    .unwrap();
    let script = r#"#!/usr/bin/bash
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocol":1,"capabilities":{"auth":"browser","search":true}}}\n' "$id" ;;
    *'"method":"settings.open"'*)
      if [[ -f /data/signed_in ]]; then
        printf '{"jsonrpc":"2.0","id":%s,"result":{"revision":2,"status":{"phase":"ready","label":"Signed in","description":"Account ready"},"form":{"fields":[],"actions":[]},"values":{}}}\n' "$id"
      elif [[ -f /data/waiting ]]; then
        touch /data/signed_in
        printf '{"jsonrpc":"2.0","id":%s,"result":{"revision":1,"wizard":{"steps":[{"label":"Connect","state":"current"}],"step":1,"title":"Sign in","description":"Open the link in your browser","waiting":true,"refresh_ms":1000},"status":{"phase":"waiting","label":"Waiting","description":"Waiting for browser answer"},"form":{"fields":[{"key":"code","label":"Code","description":"Copy this code","required":false,"control":{"type":"copy"}},{"key":"host","label":"Host","description":"","required":true,"control":{"type":"text","max_length":128}},{"key":"secret","label":"Password","description":"","required":false,"control":{"type":"secret","max_length":128}},{"key":"quality","label":"Quality","description":"","required":false,"control":{"type":"select","choices":[{"label":"High","value":"high"},{"label":"Low","value":"low"}]}},{"key":"sync","label":"Auto sync","description":"","required":false,"control":{"type":"toggle"}}],"actions":[{"key":"save","label":"Save","fields":["host","secret","quality","sync"]},{"key":"logout","label":"Sign out","fields":[],"destructive":"account"}]},"values":{"code":"ABCD-1234","host":"play.example.test","quality":"high","sync":true},"links":[{"url":"https://auth.example.test/login?code=ABCD-1234","label":"Open sign-in page","primary":true}]}}\n' "$id"
      else
        printf '{"jsonrpc":"2.0","id":%s,"result":{"revision":1,"status":{"phase":"pending","label":"Disconnected","description":"Enter settings or sign in"},"form":{"fields":[{"key":"host","label":"Host","description":"","required":true,"control":{"type":"text","max_length":128}},{"key":"secret","label":"Password","description":"","required":false,"control":{"type":"secret","max_length":128}},{"key":"quality","label":"Quality","description":"","required":false,"control":{"type":"select","choices":[{"label":"High","value":"high"},{"label":"Low","value":"low"}]}},{"key":"sync","label":"Auto sync","description":"","required":false,"control":{"type":"toggle"}},{"key":"code","label":"Device code","description":"","required":false,"control":{"type":"copy"}}],"actions":[{"key":"save","label":"Save","fields":["host","secret","quality","sync"]},{"key":"logout","label":"Sign out","fields":[],"destructive":"account"}]},"values":{"host":"play.example.test","quality":"high","sync":true,"code":"ABCD-1234"},"links":[{"url":"https://auth.example.test/login?code=ABCD-1234","label":"Open sign-in page","primary":true}]}}\n' "$id"
      fi ;;
    *'"method":"settings.submit"'*)
      if [[ "$line" == *'"action":"save"'* ]]; then
        touch /data/waiting
        printf '{"jsonrpc":"2.0","id":%s,"result":{"revision":2,"status":{"phase":"ready","label":"Saved","description":"Settings saved"},"form":{"fields":[],"actions":[]},"values":{}}}\n' "$id"
      elif [[ "$line" == *'"action":"logout"'* ]]; then
        printf '{"jsonrpc":"2.0","id":%s,"result":{"revision":3,"status":{"phase":"pending","label":"Signed out","description":"Signed out"},"form":{"fields":[],"actions":[]},"values":{}}}\n' "$id"
      else
        printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32602,"message":"Invalid action"}}\n' "$id"
      fi ;;
    *) printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
  esac
done
"#;
    std::fs::write(dir.join("plugin"), script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("plugin"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
}

#[test]
fn catalog_tab_shows_official_plugins_author_compatibility_and_search() {
    let _turn = turn();
    let mut app = app(true, false);
    open(&mut app);
    // Switch from Installed to Catalog
    press(&mut app, KeyCode::Tab);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Catalog"), "expected Catalog tab: {screen}");
    assert!(
        screen.contains("Radio") && screen.contains("vicrodh"),
        "expected Radio + author: {screen}"
    );
    assert!(
        screen.contains("Podcasts"),
        "expected Podcasts in catalog: {screen}"
    );
    // Missing web engine notice must appear before install with package name
    assert!(
        screen.contains("chilpa-web-sign-in"),
        "expected missing web engine package name before install: {screen}"
    );
    // Search narrows the catalog
    press(&mut app, KeyCode::Char('/'));
    type_in(&mut app, "podcast");
    press(&mut app, KeyCode::Enter);
    let filtered = settle(&mut app, 100, 30);
    assert!(
        filtered.contains("Podcasts") && !filtered.contains("Radio"),
        "search did not narrow catalog: {filtered}"
    );
}

#[test]
fn install_from_custom_catalog_verifies_checksum_and_shows_permissions() {
    let _turn = turn();
    let manifest = r#"{"id":"com.example.cat","name":"Catalog Plugin","version":"1.0.0","author":"Tester","api_version":1,"kind":"source","description":"From mock catalog","capabilities":[{"type":"register_source"},{"type":"network","domains":["music.example.test"]}]}"#;
    let pkg = zip_bytes(&[
        ("manifest.json", manifest.as_bytes(), 0o644),
        ("plugin.wasm", &wasm_stub(), 0o644),
    ]);
    let digest = format!("{:x}", Sha256::digest(&pkg));
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    let index = serde_json::json!({
        "version": 1,
        "plugins": [{
            "id": "com.example.cat",
            "name": "Catalog Plugin",
            "version": "1.0.0",
            "description": "From mock catalog",
            "author": "Tester",
            "repository": "https://example.test/repo",
            "package": format!("http://{addr}/plugin.zip"),
            "sha256": digest,
            "api": {"min": 1, "max": 1}
        }]
    })
    .to_string();
    let handle = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = server.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if req.contains("/plugin.zip") {
                pkg.as_slice()
            } else {
                index.as_bytes()
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(body).unwrap();
        }
    });

    let mut app = app(true, false);
    open(&mut app);
    // Open Repositories view, add repository URL
    press(&mut app, KeyCode::Char('R'));
    let repo_screen = settle(&mut app, 100, 30);
    assert!(repo_screen.contains("Repositories"), "{repo_screen}");
    press(&mut app, KeyCode::Char('a'));
    type_in(&mut app, &format!("http://{addr}/index.json"));
    press(&mut app, KeyCode::Enter);
    wait(&mut app, "repository catalog added", |a| {
        a.plugins.as_ref().is_some_and(|p| {
            p.filtered_catalog()
                .iter()
                .any(|c| c.id == "com.example.cat")
        })
    });
    press(&mut app, KeyCode::Esc); // close Repositories
                                   // Switch to Catalog, search for Catalog Plugin, press i to install
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Char('/'));
    type_in(&mut app, "Catalog Plugin");
    press(&mut app, KeyCode::Enter);
    // At once, while the catalog is still put together: Esc withdraws it, and it is not installed later.
    press(&mut app, KeyCode::Char('i'));
    assert!(app.plugins.as_ref().unwrap().installing());
    press(&mut app, KeyCode::Esc);
    settle(&mut app, 100, 30);
    // The server hands the package out once only: an install that went on after Esc would fail the one below.
    assert!(!app.plugins.as_ref().unwrap().waiting() && !app.plugins.as_ref().unwrap().allowing());
    assert!(
        app.plugins
            .as_ref()
            .unwrap()
            .filtered_catalog()
            .iter()
            .any(|c| c.id == "com.example.cat"),
        "catalog plugin disappeared after search"
    );
    // Again at once, and now it stays: the question about its permissions must open.
    press(&mut app, KeyCode::Char('/'));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('i'));
    wait(&mut app, "permission review opened after install", |a| {
        a.plugins.as_ref().is_some_and(|p| p.allowing())
    });
    let screen = settle(&mut app, 100, 30);
    assert!(
        screen.contains("music.example.test"),
        "permissions not shown: {screen}"
    );
    std::thread::sleep(std::time::Duration::from_millis(600));
    press(&mut app, KeyCode::Char('y'));
    wait(&mut app, "plugin enabled", |a| {
        a.plugins
            .as_ref()
            .is_some_and(|p| !p.allowing() && !p.asking())
    });
    handle.join().unwrap();
}

#[test]
fn zip_install_warns_and_shows_permissions() {
    let turn = turn();
    let zip_path = turn.join("local-plugin.zip");
    let manifest = r#"{"id":"com.example.zip","name":"Zip Plugin","version":"1.0.0","api_version":1,"kind":"source","capabilities":[{"type":"register_source"}]}"#;
    std::fs::write(
        &zip_path,
        zip_bytes(&[
            ("manifest.json", manifest.as_bytes(), 0o644),
            ("plugin.wasm", &wasm_stub(), 0o644),
        ]),
    )
    .unwrap();

    let mut app = app(true, false);
    open(&mut app);
    press(&mut app, KeyCode::Char('z'));
    let screen = settle(&mut app, 100, 30);
    assert!(
        screen.contains("ZIP") && screen.contains("trust"),
        "missing ZIP warning: {screen}"
    );
    // On Windows a name of another machine is a share there, so a path that is no address at all stands for it.
    type_in(&mut app, if cfg!(windows) { "file://" } else { "file://example.invalid/plugin.zip" });
    press(&mut app, KeyCode::Enter);
    let bad = settle(&mut app, 100, 30);
    assert!(
        app.plugins.as_ref().unwrap().zip_prompt(),
        "bad ZIP path left the prompt: {bad}"
    );
    assert!(
        !app.plugins.as_ref().unwrap().installing(),
        "bad ZIP path entered Installing: {bad}"
    );
    assert!(
        !app.plugins.as_ref().unwrap().notice.is_empty(),
        "resolve error missing: {bad}"
    );
    press(&mut app, KeyCode::Esc);
    // While the catalog is put together the install waits; the page says so, and Esc withdraws it.
    press(&mut app, KeyCode::Char('R'));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Char('/'));
    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('z'));
    type_in(&mut app, &zip_path.display().to_string());
    press(&mut app, KeyCode::Enter);
    assert!(app.plugins.as_ref().unwrap().installing() && app.plugins.as_ref().unwrap().held());
    press(&mut app, KeyCode::Esc);
    settle(&mut app, 100, 30);
    assert!(!app.plugins.as_ref().unwrap().allowing() && !app.plugins.as_ref().unwrap().waiting());
    assert!(!chilpa_api::Chilpa::plugins_dir().join("com.example.zip").exists(), "installed after Esc");
    press(&mut app, KeyCode::Char('z'));
    type_in(&mut app, &zip_path.display().to_string());
    press(&mut app, KeyCode::Enter);
    wait(&mut app, "permission review after local zip install", |a| {
        a.plugins.as_ref().is_some_and(|p| p.allowing())
    });
    let perm = settle(&mut app, 100, 30);
    assert!(perm.contains("Zip Plugin"), "{perm}");
}

#[test]
fn bad_checksum_in_catalog_is_refused_and_repo_can_be_refreshed_and_removed() {
    let _turn = turn();
    let manifest = r#"{"id":"com.example.badsha","name":"Bad Digest","version":"1.0.0","author":"Tester","api_version":1,"kind":"source","description":"Tampered package","capabilities":[{"type":"register_source"}]}"#;
    let pkg = zip_bytes(&[
        ("manifest.json", manifest.as_bytes(), 0o644),
        ("plugin.wasm", &wasm_stub(), 0o644),
    ]);
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    let index = serde_json::json!({
        "version": 1,
        "plugins": [{
            "id": "com.example.badsha",
            "name": "Bad Digest",
            "version": "1.0.0",
            "description": "Tampered package",
            "author": "Tester",
            "repository": "https://example.test/repo",
            "package": format!("http://{addr}/plugin.zip"),
            "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
            "api": {"min": 1, "max": 1}
        }]
    })
    .to_string();
    server.set_nonblocking(true).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_srv = stop.clone();
    let handle = std::thread::spawn(move || {
        while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
            match server.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let body = if req.contains("/plugin.zip") {
                        pkg.as_slice()
                    } else {
                        index.as_bytes()
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(body);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    let mut app = app(true, false);
    open(&mut app);
    press(&mut app, KeyCode::Char('R'));
    press(&mut app, KeyCode::Char('a'));
    type_in(&mut app, &format!("http://{addr}/index.json"));
    press(&mut app, KeyCode::Enter);
    wait(&mut app, "bad-digest repo added", |a| {
        a.plugins.as_ref().is_some_and(|p| {
            p.filtered_catalog()
                .iter()
                .any(|c| c.id == "com.example.badsha")
        })
    });
    // Refresh the added repository (last row)
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Char('r'));
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Esc);

    // Try installing the tampered package: Chilpa refuses on SHA-256 mismatch
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Char('/'));
    type_in(&mut app, "Bad Digest");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Char('i'));
    wait(&mut app, "checksum mismatch error shown", |a| {
        a.plugins.as_ref().is_some_and(|p| {
            !p.busy() && !p.asking() && !p.notice.is_empty() && !p.notice.contains("Installing")
        })
    });
    assert!(
        !app.plugins.as_ref().unwrap().allowing(),
        "tampered package must not reach permission approval"
    );

    // Remove the custom repository with confirmation
    press(&mut app, KeyCode::Esc); // clear search filter
    press(&mut app, KeyCode::Char('R'));
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Char('u'));
    let q = settle(&mut app, 100, 30);
    assert!(q.contains("Remove plugin repository"), "{q}");
    std::thread::sleep(std::time::Duration::from_millis(600));
    press(&mut app, KeyCode::Char('y'));
    let again = settle(&mut app, 100, 30);
    assert!(again.contains("Confirm again"), "{again}");
    std::thread::sleep(std::time::Duration::from_millis(1250));
    press(&mut app, KeyCode::Char('y'));
    wait(&mut app, "custom repository removed", |a| {
        a.plugins.as_ref().is_some_and(|p| {
            p.filtered_catalog()
                .iter()
                .all(|c| c.id != "com.example.badsha")
        })
    });
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn updates_tab_shows_updates_and_u_installs_with_permission_review_if_expanded() {
    let _turn = turn();
    let root = chilpa_api::Chilpa::plugins_dir();
    let dir = root.join("com.example.upd");
    std::fs::create_dir_all(&dir).unwrap();
    let m1 = r#"{"id":"com.example.upd","name":"Updatable","version":"1.0.0","author":"Tester","api_version":1,"kind":"source","description":"Updatable plugin","capabilities":[{"type":"register_source"}]}"#;
    let m2 = r#"{"id":"com.example.upd","name":"Updatable","version":"1.1.0","author":"Tester","api_version":1,"kind":"source","description":"Now with network","capabilities":[{"type":"register_source"},{"type":"network","domains":["upd.example.test"]}]}"#;
    std::fs::write(dir.join("manifest.json"), m1).unwrap();
    std::fs::write(dir.join("plugin.wasm"), wasm_stub()).unwrap();
    let pkg2 = zip_bytes(&[
        ("manifest.json", m2.as_bytes(), 0o644),
        ("plugin.wasm", &wasm_stub(), 0o644),
    ]);
    let digest2 = format!("{:x}", Sha256::digest(&pkg2));

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    let index = serde_json::json!({
        "version": 1,
        "plugins": [{
            "id": "com.example.upd",
            "name": "Updatable",
            "version": "1.1.0",
            "description": "Now with network",
            "author": "Tester",
            "repository": "https://example.test/upd",
            "package": format!("http://{addr}/upd.zip"),
            "sha256": digest2,
            "api": {"min": 1, "max": 1}
        }]
    })
    .to_string();
    server.set_nonblocking(true).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_srv = stop.clone();
    let handle = std::thread::spawn(move || {
        while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
            match server.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let body = if req.contains("/upd.zip") {
                        pkg2.as_slice()
                    } else {
                        index.as_bytes()
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(body);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    let mut app = app(true, false);
    open(&mut app);
    press(&mut app, KeyCode::Char('R'));
    press(&mut app, KeyCode::Char('a'));
    type_in(&mut app, &format!("http://{addr}/index.json"));
    press(&mut app, KeyCode::Enter);
    wait(&mut app, "repo with update added", |a| {
        a.plugins
            .as_ref()
            .is_some_and(|p| p.update_rows().iter().any(|u| u.id == "com.example.upd"))
    });
    // Point source.json at the added repository ID so Chilpa accepts the update from that repo
    let repo_id = app
        .plugins
        .as_ref()
        .unwrap()
        .update_rows()
        .into_iter()
        .find(|u| u.id == "com.example.upd")
        .unwrap()
        .repository;
    std::fs::write(
        dir.join("source.json"),
        format!(r#"{{"repository":"{repo_id}","version":"1.0.0","sha256":"00"}}"#),
    )
    .unwrap();
    press(&mut app, KeyCode::Esc); // back to List

    // Switch to Updates tab and inspect description
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    let screen = settle(&mut app, 100, 30);
    assert!(
        screen.contains("Updates") && screen.contains("Updatable") && screen.contains("1.1.0"),
        "{screen}"
    );
    assert!(
        screen.contains("Now with network"),
        "missing update description: {screen}"
    );

    // Press U: expanded permissions must prompt full review before updating
    press(&mut app, KeyCode::Char('U'));
    wait(&mut app, "permission review on expanded update", |a| {
        a.plugins.as_ref().is_some_and(|p| p.allowing())
    });
    let perm = settle(&mut app, 100, 30);
    assert!(
        perm.contains("upd.example.test"),
        "expanded update permission missing: {perm}"
    );
    std::thread::sleep(std::time::Duration::from_millis(600));
    press(&mut app, KeyCode::Char('y'));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        app.tick();
        if app.plugins.as_ref().is_some_and(|p| {
            !p.allowing() && !p.asking() && !p.busy() && !p.notice.starts_with("Waiting")
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < until,
            "never updated: allowing={} asking={} busy={} notice={:?} updates={:?}",
            app.plugins.as_ref().is_some_and(|p| p.allowing()),
            app.plugins.as_ref().is_some_and(|p| p.asking()),
            app.plugins.as_ref().is_some_and(|p| p.busy()),
            app.plugins.as_ref().map(|p| p.notice.as_str()),
            app.plugins.as_ref().map(|p| p.update_rows()),
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let done_screen = settle(&mut app, 100, 30);
    assert!(
        app.plugins
            .as_ref()
            .unwrap()
            .update_rows()
            .iter()
            .all(|u| u.id != "com.example.upd"),
        "update still pending (notice={:?}):\n{done_screen}",
        app.plugins.as_ref().unwrap().notice
    );
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    handle.join().unwrap();
}

#[cfg(target_os = "linux")] // a program as a plugin runs only on Linux: Chilpa's sandbox, and bash
#[test]
fn plugin_settings_form_masks_secrets_opens_url_and_handles_ssh_and_screen_reader() {
    let _turn = turn();
    let root = chilpa_api::Chilpa::plugins_dir();
    install_test_server_plugin(&root);

    let mut app = app(true, false);
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    app.api.load_plugins();
    let approved = app.api.approve_plugin("com.test.server");
    assert_eq!(
        approved, 1,
        "test-server plugin could not start (approve_plugin returned {approved})"
    );

    // Verify local open_url hook & SSH fallback + settings form controls + secret masking & reader safety.
    let opened = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let opened_hook = opened.clone();
    app.open_url = Some(Box::new(move |url| {
        opened_hook.lock().unwrap().push(url.to_string());
        Ok(())
    }));

    open(&mut app);
    press(&mut app, KeyCode::Char('s'));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let screen = loop {
        let s = settle(&mut app, 100, 30);
        if s.contains("Password") && s.contains("https://auth.example.test/login?code=ABCD-1234") {
            break s;
        }
        assert!(
            std::time::Instant::now() < until,
            "plugin settings form never loaded: {s}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(
        screen.contains("ABCD-1234"),
        "copyable code missing: {screen}"
    );

    // Activating sign-in link locally calls open_url hook instead of spawning a desktop browser
    while !app
        .plugins
        .as_ref()
        .unwrap()
        .reader_detail()
        .is_some_and(|d| d.contains("https://auth.example.test"))
    {
        press(&mut app, KeyCode::Down);
    }
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        ["https://auth.example.test/login?code=ABCD-1234"]
    );

    // Re-open under SSH: no local browser launch, URL and code shown cleanly
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    std::env::set_var("SSH_CONNECTION", "127.0.0.1 12345 127.0.0.1 22");
    open(&mut app);
    press(&mut app, KeyCode::Char('s'));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let s = settle(&mut app, 100, 30);
        if s.contains("Password") {
            break;
        }
        assert!(
            std::time::Instant::now() < until,
            "settings failed over SSH: {s}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    opened.lock().unwrap().clear();
    while !app
        .plugins
        .as_ref()
        .unwrap()
        .reader_detail()
        .is_some_and(|d| d.contains("https://auth.example.test"))
    {
        press(&mut app, KeyCode::Down);
    }
    press(&mut app, KeyCode::Enter);
    assert!(
        opened.lock().unwrap().is_empty(),
        "SSH session must never launch local browser"
    );

    // Navigate back up to Password field and type a secret; verify dots only and zero screen reader leak
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Down); // Password
    type_in(&mut app, "fixture-pass");
    let after = settle(&mut app, 100, 30);
    assert!(
        !after.contains("fixture-pass"),
        "secret leaked onto screen: {after}"
    );
    assert!(after.contains("••••"), "secret dots missing: {after}");
    let detail = app
        .plugins
        .as_ref()
        .unwrap()
        .reader_detail()
        .unwrap_or_default();
    assert!(
        !detail.contains("fixture-pass") && detail.contains("secret"),
        "unexpected reader detail: {detail}"
    );
    let heard = said(&mut app);
    assert!(
        heard.contains("secret, 12 characters") && !heard.contains("fixture-pass"),
        "the reader line does not say the secret field: {heard}"
    );
    std::env::remove_var("SSH_CONNECTION");
}

/// What the screen reader says now: the lines of the place under the page.
fn said(app: &mut App) -> String {
    let page = settle(app, 100, 30);
    let place = app.reader.place;
    page.lines()
        .skip(usize::from(place.y))
        .take(usize::from(place.height))
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_screen_reader_hears_the_empty_tabs_and_the_zip_prompt() {
    let _turn = turn();
    let mut app = app(true, false);
    app.reader = Reader::new(Wanted::On);
    app.gallery.renew(chiltuipa::art::Kind::Off);
    open(&mut app);
    said(&mut app);

    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Char('/'));
    type_in(&mut app, "zzzz");
    let heard = said(&mut app);
    assert!(
        heard.contains("No matching plugins"),
        "a search without a match is not said: {heard}"
    );
    press(&mut app, KeyCode::Esc);
    said(&mut app);
    press(&mut app, KeyCode::Tab);
    let heard = said(&mut app);
    assert!(
        heard.contains("No plugin updates available"),
        "an empty tab says nothing: {heard}"
    );
    press(&mut app, KeyCode::Tab);
    said(&mut app);

    press(&mut app, KeyCode::Char('z'));
    let heard = said(&mut app);
    assert!(heard.contains("Path to plugin ZIP file"), "{heard}");
}

/// What the screen reader is told now: the place under the page.
fn told(app: &mut App, height: u16) -> String {
    let page = settle(app, 80, height);
    let place = app.reader.place;
    page.lines().skip(usize::from(place.y)).take(usize::from(place.height)).map(str::trim).collect::<Vec<_>>().join(" ").trim().to_string()
}

/// A plugin on disk that asks for nine servers; gives back their names.
fn install_asking_plugin() -> Vec<String> {
    let dir = chilpa_api::Chilpa::plugins_dir().join("app.example.first");
    let domains: Vec<String> = (1..=9).map(|n| format!("music-{n}.example.org")).collect();
    let network = domains.iter().map(|d| format!(r#","{d}""#)).collect::<String>();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("plugin.wasm"), wasm_stub()).unwrap();
    std::fs::write(dir.join("manifest.json"), format!(r#"{{"id":"app.example.first","name":"First","version":"1.0.0","api_version":1,"kind":"source","capabilities":[{{"type":"register_source"}},{{"type":"network","domains":[{}]}}]}}"#, &network[1..])).unwrap();
    domains
}

/// Goes through the open question with Down, with a yes too early at every piece, and gives back all that was told of it.
fn hear_all(app: &mut App, height: u16, last: &str) -> String {
    app.plugins.as_mut().unwrap().set_arm(std::time::Duration::ZERO);
    let mut all = Vec::new();
    loop {
        let piece = told(app, height);
        assert!(!piece.contains('…'), "cut: {piece}");
        all.push(piece);
        if all.last().unwrap().ends_with(last) {
            return all.join(" ");
        }
        assert!(all.len() < 40, "never told to the end: {all:?}");
        press(app, KeyCode::Char('y'));
        assert!(app.plugins.as_ref().unwrap().asking(), "a yes counted before all was told: {all:?}");
        told(app, height);
        press(app, KeyCode::Down);
    }
}

#[test]
fn a_screen_reader_hears_every_permission_whole_before_a_yes_counts() {
    for height in [24, 23] {
        let _turn = turn();
        let domains = install_asking_plugin();
        let mut app = app(true, false);
        app.reader = Reader::new(Wanted::On);
        open(&mut app);
        told(&mut app, height);
        press(&mut app, KeyCode::Enter);
        wait(&mut app, "the review", |a| a.plugins.as_ref().is_some_and(|p| p.allowing()));
        let heard = hear_all(&mut app, height, "Allow this and turn it on? y yes, n no");
        assert!(heard.starts_with("y yes, n no. Down reads on. Turn on \"First\" (app.example.first)?"), "{heard}");
        assert!(domains.iter().all(|d| heard.contains(d.as_str())), "a permission is broken or was not told: {heard}");
        press(&mut app, KeyCode::Char('y'));
        assert!(!app.plugins.as_ref().unwrap().asking(), "80x{height}: the yes at the end does not count");
        // Chilpa turns it on in the background: done before the next round puts the plugin there anew, turned off.
        wait(&mut app, "Chilpa is done", |a| a.plugins.as_ref().is_some_and(|p| !p.notice.starts_with("Waiting")));
    }
}

#[test]
fn a_screen_reader_hears_the_end_of_the_question_before_a_plugin_is_removed() {
    for height in [24, 23] {
        let _turn = turn();
        install_asking_plugin();
        let mut app = app(true, false);
        app.reader = Reader::new(Wanted::On);
        open(&mut app);
        told(&mut app, height);
        press(&mut app, KeyCode::Char('u'));
        let heard = hear_all(&mut app, height, "y yes, n no");
        assert!(heard.starts_with("y yes, n no. Down reads on. Remove "), "{heard}");
        assert!(heard.contains("its account, settings and cached library from Chilpa?"), "{heard}");
        press(&mut app, KeyCode::Char('n'));
    }
}
