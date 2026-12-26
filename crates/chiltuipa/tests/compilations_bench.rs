//! A generated library of about 100,000 songs (10,000 albums, 200 of them compilations torn into 5 to 30
//! parts, and 300 names shared by three artists that are not compilations) on a real Navidrome, which is
//! what tears them (the scanner of local files joins them itself): how long the list and the compilations
//! take and how long one tick is. Both tests are ignored; no owner music, only generated files.
//!
//! 1. `make_the_big_library` writes the songs into the folder `CT_BENCH_MUSIC` (`CT_BENCH_ALBUMS` sets the
//!    number of plain albums, 9800 by default).
//! 2. A Navidrome of the public image reads that folder (as `navidrome_live.rs` starts one).
//! 3. `the_compilations_of_a_big_server_are_found_in_small_slices` adds that server (`CT_BENCH_URL`,
//!    `CT_BENCH_PASS`) to a profile in `CT_BENCH_PROFILE` and times the program on it.

mod common;

use chiltuipa::app::App;
use common::terminal;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;
use std::time::{Duration, Instant};

fn plain() -> usize {
    std::env::var("CT_BENCH_ALBUMS").ok().and_then(|n| n.parse().ok()).unwrap_or(9800)
}

fn song(folder: &Path, number: usize, title: &str, artist: &str, album: &str, year: u32) {
    std::fs::create_dir_all(folder).unwrap();
    common::tiny_wav(&folder.join(format!("{number:02} {title}.wav")), &[("TIT2", title), ("TPE1", artist), ("TPE2", artist), ("TALB", album), ("TYER", &year.to_string()), ("TRCK", &number.to_string())]);
}

fn big(root: &Path) {
    for n in 0..plain() {
        let (artist, album) = (format!("Artist {:04}", n / 2), format!("Album {n:05}"));
        for t in 1..=10 {
            song(&root.join(&artist).join(&album), t, &format!("Song {t}"), &artist, &album, 1990 + (n % 30) as u32);
        }
    }
    // Compilations of 5 to 30 parts, one song each, named across the alphabet.
    for c in 0..200usize {
        let name = format!("{} Hits {c:03}", (b'A' + (c % 26) as u8) as char);
        for part in 1..=(5 + c % 26) {
            song(&root.join("Compilations").join(&name), part, &format!("Hit {part}"), &format!("Band {c:03} {part:02}"), &name, 2003);
        }
    }
    // Names shared by three artists whose songs do not fit together: read, and found to be none.
    for d in 0..300usize {
        for a in 0..3 {
            let artist = format!("Duo {d:03} {a}");
            song(&root.join(&artist).join("Same Name"), 1, "Only", &artist, &format!("Same Name {d:03}"), 1999);
        }
    }
}

fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn peak_mb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status.lines().find_map(|l| l.strip_prefix("VmHWM:")).and_then(|v| v.trim().trim_end_matches(" kB").parse::<u64>().ok()).unwrap_or(0) / 1024
}

#[test]
#[ignore = "a bench of its own: minutes"]
fn make_the_big_library() {
    big(Path::new(&std::env::var("CT_BENCH_MUSIC").expect("CT_BENCH_MUSIC")));
}

fn until(what: &str, seconds: u64, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
#[ignore = "a bench of its own: minutes"]
fn the_compilations_of_a_big_server_are_found_in_small_slices() {
    let (url, pass) = (std::env::var("CT_BENCH_URL").expect("CT_BENCH_URL"), std::env::var("CT_BENCH_PASS").expect("CT_BENCH_PASS"));
    let root = std::path::PathBuf::from(std::env::var("CT_BENCH_PROFILE").expect("CT_BENCH_PROFILE"));
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(name, root.join(folder));
    }
    for (name, value) in [("CHILPA_DEV", "1"), ("CHILPA_CAPTURE_REALTIME", "1"), ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")] {
        std::env::set_var(name, value);
    }
    let mut api = chiltuipa::services::new_facade();
    if api.servers().is_empty() {
        api.start_servers();
        api.setup_server("subsonic");
        api.setup_address(&url);
        until("the address is taken", 30, || { api.poll(); api.server_setup().step == "signin" });
        api.setup_sign_in("admin", &pass, false);
        until("the sign-in is taken", 30, || { api.poll(); matches!(api.server_setup().step.as_str(), "libraries" | "done") });
        let libraries: Vec<String> = api.server_setup().choices.iter().map(|c| c.0.clone()).collect();
        if api.server_setup().step == "libraries" {
            assert!(api.setup_finish(&libraries), "{}", api.server_setup().error);
        }
        let t = Instant::now();
        let mut said = Instant::now();
        until("the server is synced", 3000, || {
            api.poll();
            let state = api.servers().first().map(|s| (s.syncing, s.albums));
            if said.elapsed() > Duration::from_secs(15) {
                said = Instant::now();
                println!("  waiting: {state:?} {}", api.server_setup().error);
            }
            state.is_some_and(|(syncing, albums)| !syncing && albums >= 9000)
        });
        println!("synced {} albums in {} s", api.servers()[0].albums, t.elapsed().as_secs());
    }
    api.use_output("file:capture", false);
    api.clear_queue();
    drop(api);
    let api = chiltuipa::services::new_facade();
    let start = Instant::now();
    let mut ticks: Vec<(u128, Duration)> = Vec::new();
    let mut app = App::new(api, terminal(true, false), true);
    ticks.push((0, start.elapsed()));
    let (mut first, mut moved) = (None, None);
    while first.is_none() || app.hunting() {
        let t = Instant::now();
        app.tick();
        ticks.push((start.elapsed().as_millis(), t.elapsed()));
        if first.is_none() && app.item(0).is_some() {
            first = Some(start.elapsed());
            let rows = app.page().rows.len();
            // The cursor goes to the last album while the compilations are still being read.
            key(&mut app, KeyCode::End);
            let at = app.page().cursor;
            moved = Some((at, rows, app.item(at)));
        }
        assert!(start.elapsed() < Duration::from_secs(600), "never done");
        std::thread::sleep(Duration::from_millis(20));
    }
    let all = start.elapsed();
    let (at, rows, item) = moved.unwrap();
    let (now_at, now_rows) = (app.page().cursor, app.page().rows.len());
    let now_item = app.item(now_at);
    let (slowest, count) = (ticks.iter().max_by_key(|t| t.1).unwrap(), ticks.len());
    let joined = (0..now_rows).filter_map(|i| app.item(i)).filter(|i| matches!(i, chiltuipa::app::Item::Album(a) if a.artist == "Various Artists")).count();
    println!("first list after {} ms; every compilation known after {} ms; {count} ticks", first.unwrap().as_millis(), all.as_millis());
    println!("longest tick {} ms (at {} ms); first tick (App::new) {} ms", slowest.1.as_millis(), slowest.0, ticks[0].1.as_millis());
    let mut sorted: Vec<u128> = ticks.iter().map(|t| t.1.as_micros()).collect();
    sorted.sort();
    println!("median tick {} us, 95th {} us", sorted[sorted.len() / 2], sorted[sorted.len() * 95 / 100]);
    for (when, took) in ticks.iter().filter(|t| t.1 > Duration::from_millis(15)) {
        println!("  tick at {when} ms took {} ms", took.as_millis());
    }
    println!("rows {rows} -> {now_rows}; compilations in the list {joined}; cursor {at} -> {now_at}; peak memory {} MB", peak_mb());
    let name = |i: &Option<chiltuipa::app::Item>| match i { Some(chiltuipa::app::Item::Album(a)) => (a.title.clone(), a.artist.clone()), _ => Default::default() };
    println!("under the cursor before: {:?}; after: {:?}", name(&item), name(&now_item));
    assert_eq!(joined, 200);
    let (before, after) = (name(&item), name(&now_item));
    assert!(before == after || (before.0 == after.0 && after.1 == "Various Artists"), "the cursor kept its album");
}
