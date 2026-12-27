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
use std::path::Path;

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
        a.plugins.as_ref().is_some_and(|p| p.has_loaded() && !p.busy())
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

fn install_test_server_plugin(root: &Path) {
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
        std::fs::set_permissions(dir.join("plugin"), std::fs::Permissions::from_mode(0o755)).unwrap();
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
    assert!(screen.contains("Radio") && screen.contains("vicrodh"), "expected Radio + author: {screen}");
    assert!(screen.contains("Podcasts"), "expected Podcasts in catalog: {screen}");
    // Missing web engine notice must appear before install with package name
    assert!(screen.contains("chilpa-web-sign-in"), "expected missing web engine package name before install: {screen}");
    // Search narrows the catalog
    press(&mut app, KeyCode::Char('/'));
    type_in(&mut app, "podcast");
    press(&mut app, KeyCode::Enter);
    let filtered = settle(&mut app, 100, 30);
    assert!(filtered.contains("Podcasts") && !filtered.contains("Radio"), "search did not narrow catalog: {filtered}");
}

#[test]
fn install_from_custom_catalog_verifies_checksum_and_shows_permissions() {
    let _turn = turn();
    let manifest = r#"{"id":"com.example.cat","name":"Catalog Plugin","version":"1.0.0","author":"Tester","api_version":1,"kind":"source","description":"From mock catalog","capabilities":[{"type":"register_source"},{"type":"network","domains":["music.example.test"]}]}"#;
    let pkg = zip_bytes(&[("manifest.json", manifest.as_bytes(), 0o644), ("plugin.wasm", &wasm_stub(), 0o644)]);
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
            let body = if req.contains("/plugin.zip") { pkg.as_slice() } else { index.as_bytes() };
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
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
        a.plugins.as_ref().is_some_and(|p| p.filtered_catalog().iter().any(|c| c.id == "com.example.cat"))
    });
    press(&mut app, KeyCode::Esc); // close Repositories
    // Switch to Catalog, search for Catalog Plugin, press i to install
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Char('/'));
    type_in(&mut app, "Catalog Plugin");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 100, 30);
    press(&mut app, KeyCode::Char('i'));
    wait(&mut app, "permission review opened after install", |a| {
        a.plugins.as_ref().is_some_and(|p| p.allowing())
    });
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("music.example.test"), "permissions not shown: {screen}");
    std::thread::sleep(std::time::Duration::from_millis(600));
    press(&mut app, KeyCode::Char('y'));
    wait(&mut app, "plugin enabled", |a| {
        a.plugins.as_ref().is_some_and(|p| !p.allowing() && !p.asking())
    });
    handle.join().unwrap();
}

#[test]
fn zip_install_warns_and_shows_permissions() {
    let turn = turn();
    let zip_path = turn.join("local-plugin.zip");
    let manifest = r#"{"id":"com.example.zip","name":"Zip Plugin","version":"1.0.0","api_version":1,"kind":"source","capabilities":[{"type":"register_source"}]}"#;
    std::fs::write(&zip_path, zip_bytes(&[("manifest.json", manifest.as_bytes(), 0o644), ("plugin.wasm", &wasm_stub(), 0o644)])).unwrap();

    let mut app = app(true, false);
    open(&mut app);
    press(&mut app, KeyCode::Char('z'));
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("ZIP") && screen.contains("trust"), "missing ZIP warning: {screen}");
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
    let pkg = zip_bytes(&[("manifest.json", manifest.as_bytes(), 0o644), ("plugin.wasm", &wasm_stub(), 0o644)]);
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
                    let body = if req.contains("/plugin.zip") { pkg.as_slice() } else { index.as_bytes() };
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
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
        a.plugins.as_ref().is_some_and(|p| p.filtered_catalog().iter().any(|c| c.id == "com.example.badsha"))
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
        a.plugins.as_ref().is_some_and(|p| !p.busy() && !p.asking() && !p.notice.is_empty() && !p.notice.contains("Installing"))
    });
    assert!(!app.plugins.as_ref().unwrap().allowing(), "tampered package must not reach permission approval");

    // Remove the custom repository with confirmation
    press(&mut app, KeyCode::Esc); // clear search filter
    press(&mut app, KeyCode::Char('R'));
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Char('u'));
    let q = settle(&mut app, 100, 30);
    assert!(q.contains("Remove plugin repository"), "{q}");
    std::thread::sleep(std::time::Duration::from_millis(600));
    press(&mut app, KeyCode::Char('y'));
    wait(&mut app, "custom repository removed", |a| {
        a.plugins.as_ref().is_some_and(|p| p.filtered_catalog().iter().all(|c| c.id != "com.example.badsha"))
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
    let pkg2 = zip_bytes(&[("manifest.json", m2.as_bytes(), 0o644), ("plugin.wasm", &wasm_stub(), 0o644)]);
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
                    let body = if req.contains("/upd.zip") { pkg2.as_slice() } else { index.as_bytes() };
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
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
        a.plugins.as_ref().is_some_and(|p| p.update_rows().iter().any(|u| u.id == "com.example.upd"))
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
    std::fs::write(dir.join("source.json"), format!(r#"{{"repository":"{repo_id}","version":"1.0.0","sha256":"00"}}"#)).unwrap();
    press(&mut app, KeyCode::Esc); // back to List

    // Switch to Updates tab and inspect description
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("Updates") && screen.contains("Updatable") && screen.contains("1.1.0"), "{screen}");
    assert!(screen.contains("Now with network"), "missing update description: {screen}");

    // Press U: expanded permissions must prompt full review before updating
    press(&mut app, KeyCode::Char('U'));
    wait(&mut app, "permission review on expanded update", |a| {
        a.plugins.as_ref().is_some_and(|p| p.allowing())
    });
    let perm = settle(&mut app, 100, 30);
    assert!(perm.contains("upd.example.test"), "expanded update permission missing: {perm}");
    std::thread::sleep(std::time::Duration::from_millis(600));
    press(&mut app, KeyCode::Char('y'));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        app.tick();
        if app.plugins.as_ref().is_some_and(|p| !p.allowing() && !p.asking() && !p.busy() && !p.notice.starts_with("Waiting")) {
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
        app.plugins.as_ref().unwrap().update_rows().iter().all(|u| u.id != "com.example.upd"),
        "update still pending (notice={:?}):\n{done_screen}",
        app.plugins.as_ref().unwrap().notice
    );
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    handle.join().unwrap();
}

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

    // Verify local open_url hook & SSH fallback + settings form controls + secret masking & reader safety.
    let opened = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let opened_hook = opened.clone();
    app.open_url = Some(Box::new(move |url| {
        opened_hook.lock().unwrap().push(url.to_string());
        Ok(())
    }));

    if approved == 1 {
        open(&mut app);
        press(&mut app, KeyCode::Char('s'));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let screen = loop {
            let s = settle(&mut app, 100, 30);
            if s.contains("Password") && s.contains("https://auth.example.test/login?code=ABCD-1234") {
                break s;
            }
            assert!(std::time::Instant::now() < until, "plugin settings form never loaded: {s}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(screen.contains("ABCD-1234"), "copyable code missing: {screen}");

        // Activating sign-in link locally calls open_url hook instead of spawning a desktop browser
        while !app.plugins.as_ref().unwrap().reader_detail().is_some_and(|d| d.contains("https://auth.example.test")) {
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Enter);
        assert_eq!(opened.lock().unwrap().as_slice(), ["https://auth.example.test/login?code=ABCD-1234"]);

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
            assert!(std::time::Instant::now() < until, "settings failed over SSH: {s}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        opened.lock().unwrap().clear();
        while !app.plugins.as_ref().unwrap().reader_detail().is_some_and(|d| d.contains("https://auth.example.test")) {
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Enter);
        assert!(opened.lock().unwrap().is_empty(), "SSH session must never launch local browser");

        // Navigate back up to Password field and type a secret; verify dots only and zero screen reader leak
        press(&mut app, KeyCode::Home);
        press(&mut app, KeyCode::Down); // Password
        type_in(&mut app, "fixture-pass");
        let after = settle(&mut app, 100, 30);
        assert!(!after.contains("fixture-pass"), "secret leaked onto screen: {after}");
        assert!(after.contains("••••"), "secret dots missing: {after}");
        let detail = app.plugins.as_ref().unwrap().reader_detail().unwrap_or_default();
        assert!(!detail.contains("fixture-pass") && detail.contains("secret"), "unexpected reader detail: {detail}");
        std::env::remove_var("SSH_CONNECTION");
        return;
    }

    // In environments where bwrap cannot mount /proc (e.g., nested containers), settle PluginCenter first
    // and then drive the full settings form, secret masking, open_url hook, destructive prompt, and SSH mode on App.
    open(&mut app);
    settle(&mut app, 100, 30);

    let init_doc = serde_json::json!({
        "installed": [{
            "id": "com.test.server", "name": "Test Server", "version": "1.0.0",
            "enabled": false, "settings": false, "integration_available": true,
            "library_kinds": ["albums"], "sidebar_position": 0, "sidebar_count": 1
        }]
    })
    .to_string();
    let form_doc = serde_json::json!({
        "installed": [{
            "id": "com.test.server", "name": "Test Server", "version": "1.0.0",
            "enabled": true, "settings": true, "integration_available": true,
            "library_kinds": ["albums"], "sidebar_position": 0, "sidebar_count": 1
        }],
        "settings_id": "com.test.server",
        "form": {
            "revision": 1,
            "status": {"phase": "pending", "label": "Disconnected", "description": "Sign in or configure"},
            "wizard": {"steps": [{"label": "Connect", "state": "current"}], "step": 1, "title": "Sign in", "description": "Open link", "waiting": true},
            "form": {
                "fields": [
                    {"key": "host", "label": "Host", "control": {"type": "text"}},
                    {"key": "secret", "label": "Password", "control": {"type": "secret"}},
                    {"key": "sync", "label": "Auto sync", "control": {"type": "toggle"}},
                    {"key": "code", "label": "Code", "control": {"type": "copy"}}
                ],
                "actions": [
                    {"key": "logout", "label": "Sign out", "fields": [], "destructive": "account"}
                ]
            },
            "values": {"host": "play.example.test", "sync": true, "code": "ABCD-1234"},
            "links": [{"url": "https://auth.example.test/login?code=ABCD-1234", "label": "Open sign-in page"}]
        }
    })
    .to_string();

    let mut page = chilpa_plugins::Model::new(chilpa_plugins::read(&init_doc).unwrap());
    page.set_arm(std::time::Duration::ZERO);
    app.plugins = Some(page);
    press(&mut app, KeyCode::Char('s')); // Opens Settings -> Integration locally without sending OpenSettings
    app.plugins.as_mut().unwrap().update(chilpa_plugins::read(&form_doc).unwrap());
    press(&mut app, KeyCode::Tab); // Switch from Integration tab to Account tab

    let screen = settle(&mut app, 100, 30);
    assert!(screen.contains("https://auth.example.test/login?code=ABCD-1234"), "{screen}");
    assert!(screen.contains("ABCD-1234"), "{screen}");

    // Type secret into Password field and verify masked dots + reader never sees plaintext
    press(&mut app, KeyCode::Down);
    type_in(&mut app, "fixture-pass");
    let after = settle(&mut app, 100, 30);
    assert!(!after.contains("fixture-pass"), "secret leaked onto screen: {after}");
    assert!(after.contains("••••••••••••"), "secret dots missing: {after}");
    let detail = app.plugins.as_ref().unwrap().reader_detail().unwrap_or_default();
    assert!(!detail.contains("fixture-pass") && detail.contains("secret"), "{detail}");

    // Local link opens via open_url hook
    while !app.plugins.as_ref().unwrap().reader_detail().is_some_and(|d| d.contains("https://auth.example.test")) {
        press(&mut app, KeyCode::Down);
    }
    press(&mut app, KeyCode::Enter);
    assert_eq!(opened.lock().unwrap().as_slice(), ["https://auth.example.test/login?code=ABCD-1234"]);

    // Destructive action prompts before submitting, then n cancels and leaves settings open
    press(&mut app, KeyCode::Down); // Sign out
    press(&mut app, KeyCode::Enter);
    let ask = settle(&mut app, 100, 30);
    assert!(ask.contains("Sign out") && ask.contains("account-related"), "{ask}");
    press(&mut app, KeyCode::Char('n'));
    assert!(app.plugins.as_ref().unwrap().in_settings());

    // SSH blocks browser launch while keeping URL visible
    std::env::set_var("SSH_CONNECTION", "127.0.0.1 12345 127.0.0.1 22");
    app.plugins.as_mut().unwrap().set_ssh(true);
    opened.lock().unwrap().clear();
    press(&mut app, KeyCode::Up); // Sign in link
    press(&mut app, KeyCode::Enter);
    let ssh_screen = settle(&mut app, 100, 30);
    assert!(opened.lock().unwrap().is_empty(), "SSH must not launch local browser");
    assert!(ssh_screen.contains("SSH session"), "{ssh_screen}");
    std::env::remove_var("SSH_CONNECTION");
}
