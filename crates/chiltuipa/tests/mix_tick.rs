//! How long one tick blocks while the mix reads a big library: 32 made-up songs in four styles, and
//! then rows copied inside the library file until it holds about 96,000. The copies share the styles'
//! genres and years only for the first 32, so the time of the query thread is not measured here (it
//! is not on the window's thread); what is measured is every tick of the main thread.
//! Ignored by default: it needs the sqlite3 program and takes a while. Run with --ignored --nocapture.

mod common;

use common::{app, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};

fn find(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find(&path) { return Some(found); }
        } else if path.extension().is_some_and(|e| e == "db") && path.file_name().is_some_and(|n| n.to_string_lossy().contains("library")) {
            return Some(path);
        }
    }
    None
}

#[test]
#[ignore]
fn a_tick_while_reading_a_big_library_stays_short() {
    let root = turn_with(common::styles).clone();
    let db = find(&root.join("data")).expect("the library file");
    let copies: u32 = std::env::var("MIX_COPIES").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    let sql = format!(
        "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM c WHERE n<{copies}) \
         INSERT INTO tracks (source_id, external_id, title, artist, album_id, track_number, disc_number, duration_ms, sample_rate_hz, bit_depth, channels, codec, present, added_at) \
         SELECT source_id, external_id || '#' || n, title || ' ' || n, artist, album_id, track_number, disc_number, duration_ms, sample_rate_hz, bit_depth, channels, codec, present, added_at FROM tracks, c;"
    );
    let done = std::process::Command::new("sqlite3").arg(&db).arg(&sql).status().expect("sqlite3");
    assert!(done.success());
    let mut app = app(true, false);
    for c in ":search Jazz song 1\n".chars() {
        app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
    }
    common::settle(&mut app, 100, 24);
    app.key(KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
    let mut ticks: Vec<Duration> = Vec::new();
    let began = Instant::now();
    let mut keys_worked = false;
    while Instant::now() < began + Duration::from_secs(120) {
        let t = Instant::now();
        app.tick();
        ticks.push(t.elapsed());
        if t.elapsed() > Duration::from_millis(16) { println!("slow tick {} took {:?} busy={}", ticks.len(), t.elapsed(), app.busy()); }
        if app.busy() && !keys_worked {
            // A key during the reading is answered: the help sheet opens.
            let t = Instant::now();
            app.key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE));
            keys_worked = app.sheet.is_some();
            println!("key during reading: opened={keys_worked} in {:?}", t.elapsed());
            app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        }
        if !app.busy() && ticks.len() > 2 { break; }
        std::thread::sleep(Duration::from_millis(2));
    }
    ticks.sort();
    let rows: usize = 32 * copies as usize + 32;
    println!("rows={rows} ticks={} median={:?} p95={:?} max={:?} total={:?}", ticks.len(), ticks[ticks.len() / 2], ticks[ticks.len() * 95 / 100], ticks[ticks.len() - 1], began.elapsed());
    assert!(ticks[ticks.len() - 1] < Duration::from_millis(100), "a tick took {:?}", ticks[ticks.len() - 1]);
    assert!(keys_worked, "no key was answered while reading");
    // Longer and shorter lists on the big library: the length asked for is the length given.
    for want in [25usize, 50] {
        for c in format!(":mix {want}\n").chars() {
            app.key(KeyEvent::new(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE));
        }
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(30) && !matches!(&app.page().rows, chiltuipa::app::Rows::Mixed(items) if items.len() > 1) {
            app.tick();
            std::thread::sleep(Duration::from_millis(2));
        }
        let got = match &app.page().rows {
            chiltuipa::app::Rows::Mixed(items) => items.iter().filter(|i| matches!(i, chiltuipa::app::Item::Pick { .. })).count(),
            _ => 0,
        };
        println!("mix {want} on {rows} rows gave {got} songs");
        // The generated library has 16 artists and 8 albums, so the caps on one artist and one album end a list at 24 songs, whatever length was asked; the 100,000 songs of many artists in crates/chilpa-chiltuipa-mix/tests/scale.rs give exactly 25, 50 and 100.
        assert!(got >= 20 && got <= want, "asked {want}, got {got}");
    }
}
