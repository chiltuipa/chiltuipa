//! Deterministic heap-memory and growth guard for CI pull requests.
//!
//! Uses a counting `#[global_allocator]` wrapping `System` in a dedicated `harness = false`
//! test binary so test-harness threads never interfere and numbers stay repeatable across
//! GitHub runners. Skipped during plain `cargo test` unless `CHILTUIPA_MEMORY_GUARD=1`,
//! `--run`, or `--ignored` is given.

mod common;
mod synth;

use chiltuipa::app::{App, Rows};
use chilpa_api::navigation::Screen;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::{Path, PathBuf};
use std::sync::atomic::{fence, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct CountingAlloc;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);
static ALLOC_OPS: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn record_add(bytes: usize) {
    let now = LIVE_BYTES.fetch_add(bytes, Ordering::Relaxed).saturating_add(bytes);
    PEAK_BYTES.fetch_max(now, Ordering::Relaxed);
}

#[inline]
fn record_sub(bytes: usize) {
    let mut cur = LIVE_BYTES.load(Ordering::Relaxed);
    loop {
        let next = cur.saturating_sub(bytes);
        match LIVE_BYTES.compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(actual) => cur = actual,
        }
    }
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: delegated directly to System with the same layout.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
            record_add(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: delegated directly to System with the same layout.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
            record_add(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: delegated directly to System with the same pointer and layout.
        unsafe { System.dealloc(ptr, layout) };
        record_sub(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: delegated directly to System with the same pointer, layout, and new_size.
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        if !out.is_null() {
            ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
            let old = layout.size();
            if new_size >= old {
                record_add(new_size - old);
            } else {
                record_sub(old - new_size);
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug)]
struct SceneMetrics {
    name: &'static str,
    peak_bytes: usize,
    end_bytes: usize,
    alloc_ops: usize,
    elapsed_ms: u128,
}

fn measure_scene<R>(name: &'static str, f: impl FnOnce() -> R) -> (SceneMetrics, R) {
    fence(Ordering::SeqCst);
    let base = LIVE_BYTES.load(Ordering::SeqCst);
    PEAK_BYTES.store(base, Ordering::SeqCst);
    let ops_before = ALLOC_OPS.load(Ordering::SeqCst);
    let started = Instant::now();
    let res = f();
    fence(Ordering::SeqCst);
    let end = LIVE_BYTES.load(Ordering::SeqCst);
    let peak = PEAK_BYTES.load(Ordering::SeqCst);
    let ops_after = ALLOC_OPS.load(Ordering::SeqCst);
    let metrics = SceneMetrics {
        name,
        peak_bytes: peak.saturating_sub(base),
        end_bytes: end.saturating_sub(base),
        alloc_ops: ops_after.saturating_sub(ops_before),
        elapsed_ms: started.elapsed().as_millis(),
    };
    (metrics, res)
}

fn rss_kb(field: &str) -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix(field)?.strip_prefix(':')?.split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

fn set_profile(dir: &Path) {
    for (var, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state")] {
        let p = dir.join(folder);
        std::fs::create_dir_all(&p).unwrap();
        std::env::set_var(var, p);
    }
    std::env::set_var("HOME", dir);
    std::env::set_var("TMPDIR", dir);
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
}

fn prepare_profile(root: &Path, tracks: usize, seed: u64, seconds: u32) {
    let music = root.join("music");
    let config_dir = root.join("config/chiltuipa");
    let marker = root.join(format!(".scanned-{tracks}-{seed}-{seconds}"));
    set_profile(root);
    if marker.exists() {
        return;
    }
    let _ = std::fs::remove_dir_all(root.join("data"));
    let _ = std::fs::remove_dir_all(root.join("cache"));
    let _ = std::fs::remove_dir_all(root.join("state"));
    std::fs::create_dir_all(&config_dir).unwrap();
    // Start on Albums with Discover off so first-screen measurements do not race background Discover.
    std::fs::write(config_dir.join("config"), "start = albums\nui.home.discover = off\n").unwrap();
    let made = synth::make(&music, synth::Spec { tracks, seed, seconds });
    assert_eq!(made.tracks, tracks);
    let mut api = chiltuipa::services::new_facade();
    assert!(api.start_scan(&music), "{}", api.now_playing().error);
    while api.scan_status().running {
        api.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = api.scan_status();
    assert!(status.error.is_empty(), "scan error: {}", status.error);
    api.use_output("file:capture", false);
    api.clear_queue();
    drop(api);
    chilpa_api::settle_preferences(Duration::from_secs(10));
    std::fs::write(marker, "ok\n").unwrap();
}

/// The library of 100,000 songs again, with genres as a real one has them: three in ten artists are "Rock", others have
/// one of a dozen styles, some none. Put into Chilpa's database by the sqlite3 program, because the made files have none.
fn prepare_genres(from: &Path, root: &Path) {
    let marker = root.join(".genres-1");
    if marker.exists() {
        return;
    }
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(root).unwrap();
    let copied = std::process::Command::new("cp").arg("-r").arg(from.join("config")).arg(root).status().unwrap();
    assert!(copied.success(), "the settings were not copied");
    // SQLite makes the copy: a facade that was just dropped may still be closing the database, and its files come and go.
    let library = common::library_file(&from.join("data")).expect("the library file");
    let db = root.join(library.strip_prefix(from).unwrap());
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let copied = std::process::Command::new("sqlite3").arg("-bail").arg(&library).arg(".timeout 30000").arg(format!(".backup '{}'", db.display())).status().expect("the sqlite3 program is needed for this scene");
    assert!(copied.success() && db.exists(), "the library was not copied");
    // An artist's name ends with a number, and that says the style. The files last a moment, and what is so short is in no list.
    let mut styles: Vec<(usize, &str)> = (0..12).map(|n| (n, "Rock")).chain((12..18).map(|n| (n, "Pop"))).collect();
    styles.extend((18..38).zip(["Jazz", "Jazz", "Blues", "Blues", "Soul", "Folk", "Folk", "Electronic", "Electronic", "Electronic", "Ambient", "Techno", "Metal", "Metal", "Hard Rock", "Punk", "Reggae", "Classical", "Classical", "Hip-Hop"]));
    let values = styles.iter().map(|(n, style)| format!("({n}, '{style}')")).collect::<Vec<_>>().join(", ");
    let sql = format!(
        "BEGIN;
         CREATE TEMP TABLE style(n INTEGER PRIMARY KEY, name TEXT);
         INSERT INTO style VALUES {values};
         INSERT OR IGNORE INTO genres(name) SELECT DISTINCT name FROM style;
         INSERT OR IGNORE INTO track_genres(track_id, genre_id)
             SELECT t.id, g.id FROM tracks t
             JOIN style ON style.n = CAST(replace(t.artist, rtrim(t.artist, '0123456789'), '') AS INTEGER) % 40
             JOIN genres g ON g.name = style.name;
         UPDATE tracks SET duration_ms = 200000;
         COMMIT;"
    );
    let done = std::process::Command::new("sqlite3").arg(&db).arg(&sql).status().expect("the sqlite3 program is needed for this scene");
    assert!(done.success());
    std::fs::write(marker, "ok\n").unwrap();
}

/// The songs of a genre.
fn of_genre(reader: &chilpa_api::Reader, genre: &str) -> Vec<i64> {
    reader.snapshot(&chilpa_api::Filter { genres: vec![genre.into()], ..Default::default() }, chilpa_api::TrackOrder::Title).ids
}

/// What a Song Swarm did before #466, made of the same calls: every song of the library is read into an index that stays.
fn whole_library(api: &mut chilpa_api::Chilpa) -> chilpa_chiltuipa_mix::Library {
    let mut genres: std::collections::HashMap<i64, Vec<String>> = Default::default();
    let ids = {
        let reader = api.reader().unwrap();
        for genre in reader.facets(&chilpa_api::Filter::default()).genres {
            for id in of_genre(&reader, &genre.key) {
                genres.entry(id).or_default().push(genre.key.clone());
            }
        }
        reader.snapshot(&chilpa_api::Filter::default(), chilpa_api::TrackOrder::Title).ids
    };
    let mut tracks = Vec::new();
    for chunk in ids.chunks(250) {
        for row in api.track_rows(chunk).into_iter().flatten() {
            tracks.push(chilpa_chiltuipa_mix::Track {
                id: row.id,
                album_artist: row.artist.clone(),
                artist: row.artist,
                title: row.title,
                album: row.album,
                genres: genres.get(&row.id).cloned().unwrap_or_default(),
                ..Default::default()
            });
        }
    }
    chilpa_chiltuipa_mix::Library::new(&tracks)
}

/// A Song Swarm on 100,000 songs, before and after #466: the time to the first list, the most memory for it and what
/// stays. The bounds are wide; the figures are printed for the pull request that changes them.
fn swarm_scene(root: &Path) {
    let (mut app, mut screen) = open_first_screen(root, false);
    let reader = app.api.reader().unwrap();
    let ask = |what: &str, question: &dyn Fn() -> usize| {
        let began = Instant::now();
        let found = question();
        println!("swarm query: {what}: {found} in {:.1} ms", began.elapsed().as_secs_f64() * 1000.0);
    };
    use chilpa_api::{Filter, TrackOrder};
    ask("all songs", &|| reader.snapshot(&Filter::default(), TrackOrder::Title).ids.len());
    for genre in ["Rock", "Jazz", "Punk"] {
        ask(genre, &|| of_genre(&reader, genre).len());
        ask(&format!("{genre}, the most played first"), &|| reader.snapshot(&Filter { genres: vec![genre.into()], ..Filter::default() }, TrackOrder::Plays).ids.len());
    }
    let jazz = of_genre(&reader, "Jazz");
    let rows = app.api.track_rows(&jazz);
    let mut names: Vec<String> = rows.into_iter().flatten().map(|row| row.artist).collect();
    names.sort();
    names.dedup();
    for n in [1, 4, 5, names.len()] {
        ask(&format!("songs of {n} artists"), &|| reader.snapshot(&Filter { artists: names[..n].to_vec(), ..Filter::default() }, TrackOrder::Title).ids.len());
    }
    let all = reader.snapshot(&Filter::default(), TrackOrder::Title).ids;
    ask("the genres of 5,000 songs", &|| reader.catalog_facts(&reader.paths(&all[..5_000])).unwrap().len());

    let (before, library) = measure_scene("swarm_before", || whole_library(&mut app.api));
    assert_eq!(library.len(), all.len());
    drop(library);
    // The other tab is read before, so that going there and back is not part of a list.
    for way in ["nav.nextTab", "nav.previousTab"] {
        app.run(way, &serde_json::Value::Null);
        settle_quiet(&mut app, &mut screen);
    }
    let seed = jazz[jazz.len() / 2];
    let mut lists = Vec::new();
    for roll in 1..=3u64 {
        let (after, slowest) = measure_scene("swarm_after", || {
            app.tabs.go(chilpa_api::navigation::Route { screen: Screen::Source, id: 0, key: format!("mix:{seed}:25:{roll}") });
            app.run("nav.nextTab", &serde_json::Value::Null);
            app.run("nav.previousTab", &serde_json::Value::Null);
            let (until, mut slowest) = (Instant::now() + Duration::from_secs(60), Duration::ZERO);
            loop {
                let began = Instant::now();
                app.tick();
                slowest = slowest.max(began.elapsed());
                if !app.mix_busy() {
                    break;
                }
                assert!(Instant::now() < until, "the list never came");
                std::thread::sleep(Duration::from_millis(1));
            }
            slowest
        });
        frame(&mut app, &mut screen);
        let Rows::Mixed(items) = &app.page().rows else { panic!("no list on the page") };
        let songs: Vec<i64> = items.iter().filter_map(|i| if let chiltuipa::app::Item::Pick { row, .. } = i { Some(row.id) } else { None }).collect();
        println!("swarm list {roll}: {} songs, slowest tick {:.1} ms", songs.len(), slowest.as_secs_f64() * 1000.0);
        assert!(slowest < Duration::from_millis(100), "a tick took {slowest:?}");
        assert!(songs.iter().all(|id| jazz.contains(id)), "a song that is no jazz");
        lists.push((after, songs));
    }
    println!("\n| Song Swarm, 100,000 songs | time to the list | most memory | stays |\n|---|---:|---:|---:|");
    let line = |name: &str, m: &SceneMetrics| println!("| {name} | {} ms | {:.1} MB | {:.1} MB |", m.elapsed_ms, m.peak_bytes as f64 / 1e6, m.end_bytes as f64 / 1e6);
    line("before (the whole library)", &before);
    for (n, (after, _)) in lists.iter().enumerate() {
        line(&format!("after, list {}", n + 1), after);
    }
    let (first, songs) = &lists[0];
    assert!(!songs.is_empty(), "the first list is empty");
    assert!(first.elapsed_ms < before.elapsed_ms, "asking for the songs takes longer than reading them all");
    assert!(first.peak_bytes < before.peak_bytes / 2, "one list takes {} B, the whole library {} B", first.peak_bytes, before.peak_bytes);
    assert!(first.end_bytes < before.end_bytes / 4, "a list leaves {} B, the whole library {} B", first.end_bytes, before.end_bytes);
}

fn frame(app: &mut App, screen: &mut ratatui::Terminal<TestBackend>) -> String {
    app.tick();
    screen.draw(|f| chiltuipa::ui::draw(f, app)).unwrap();
    common::text(screen.backend())
}

fn settle_quiet(app: &mut App, screen: &mut ratatui::Terminal<TestBackend>) {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        app.tick();
        screen.draw(|f| chiltuipa::ui::draw(f, app)).unwrap();
        if !app.busy() && !app.hunting() {
            break;
        }
        assert!(Instant::now() < until, "timed out settling app");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn open_first_screen(root: &Path, art: bool) -> (App, ratatui::Terminal<TestBackend>) {
    set_profile(root);
    let mut api = chiltuipa::services::new_facade();
    api.use_output("file:capture", false);
    api.clear_queue();
    let mut app = App::new(api, common::terminal(true, art), true);
    app.discover_pace(Duration::ZERO, Duration::ZERO);
    let mut screen = ratatui::Terminal::new(TestBackend::new(120, 40)).unwrap();
    settle_quiet(&mut app, &mut screen);
    assert!(app.item(0).is_some(), "expected first album row on screen");
    (app, screen)
}

fn prepare_covers(dir: &Path, count: usize) -> Vec<String> {
    std::fs::create_dir_all(dir).unwrap();
    let mut paths = Vec::with_capacity(count);
    for i in 0..count {
        let path = dir.join(format!("cover_{i:03}.png"));
        if !path.exists() {
            let c1 = [((i * 37) % 250) as u8, ((i * 73) % 250) as u8, ((i * 19) % 250) as u8];
            let c2 = [240u8.saturating_sub(c1[0]), 230u8.saturating_sub(c1[1]), 210u8.saturating_sub(c1[2])];
            image::RgbImage::from_fn(400, 400, |x, y| image::Rgb(if (x / 50 + y / 50) % 2 == 0 { c1 } else { c2 }))
                .save(&path)
                .unwrap();
        }
        paths.push(path.to_string_lossy().into_owned());
    }
    paths
}

struct Limit {
    peak_bytes: usize,
    end_bytes: usize,
}

fn load_limits(path: &Path) -> std::collections::BTreeMap<String, Limit> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut map = std::collections::BTreeMap::new();
    let mut section = String::new();
    let (mut peak, mut end) = (None, None);
    let flush = |sec: &str, p: Option<usize>, e: Option<usize>, map: &mut std::collections::BTreeMap<String, Limit>| {
        if !sec.is_empty() {
            if let (Some(peak_bytes), Some(end_bytes)) = (p, e) {
                map.insert(sec.to_string(), Limit { peak_bytes, end_bytes });
            }
        }
    };
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            flush(&section, peak, end, &mut map);
            section = name.trim().to_string();
            peak = None;
            end = None;
        } else if let Some((k, v)) = line.split_once('=') {
            let val: usize = v.trim().parse().expect("limit must be an integer byte count");
            match k.trim() {
                "peak_bytes" => peak = Some(val),
                "end_bytes" => end = Some(val),
                other => panic!("unknown limit key {other:?}"),
            }
        }
    }
    flush(&section, peak, end, &mut map);
    map
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // cargo-nextest asks every test program for its tests and reads each line as a name. This one has none to offer.
    if args.iter().any(|a| a == "--list") {
        return;
    }
    let run = std::env::var_os("CHILTUIPA_MEMORY_GUARD").is_some()
        || args.iter().any(|a| matches!(a.as_str(), "--run" | "--ignored" | "--measure"));
    if !run {
        println!("memory_guard: skipped (set CHILTUIPA_MEMORY_GUARD=1 or pass -- --run)");
        return;
    }
    let measure_only = std::env::var_os("CHILTUIPA_MEMORY_MEASURE").is_some()
        || args.iter().any(|a| a == "--measure");

    let base_dir = std::env::var_os("MEMORY_GUARD_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
                .unwrap_or_else(std::env::temp_dir)
                .join("chiltuipa-memory-guard")
        });
    let dir_1k = base_dir.join("lib-1k");
    let dir_100k = base_dir.join("lib-100k");
    let dir_genres = base_dir.join("lib-genres-100k");
    let dir_covers = base_dir.join("covers-100");
    let dir_play = base_dir.join("lib-play");

    // Prepare fixtures before measuring any scene.
    prepare_profile(&dir_1k, 1_000, 1, 0);
    prepare_profile(&dir_100k, 100_000, 1, 0);
    prepare_genres(&dir_100k, &dir_genres);
    // Use 10 s tracks so slow runners do not cross a track boundary mid-scene under realtime capture.
    prepare_profile(&dir_play, 120, 7, 10);
    let covers = prepare_covers(&dir_covers, 100);

    // Warm up one-time process catalog initialization so cold and warm library runs match.
    let _ = chilpa_i18n::t("Albums");

    let mut results = Vec::new();

    // 1. First screen with 1,000 songs.
    let (m1, _) = measure_scene("first_screen_1000", || {
        let (mut app, mut screen) = open_first_screen(&dir_1k, false);
        frame(&mut app, &mut screen);
        drop(app);
    });
    results.push(m1);

    // 2. First screen with 100,000 songs (keep app open for scenes 3..5).
    let (m2, (mut app, mut screen)) = measure_scene("first_screen_100000", || open_first_screen(&dir_100k, false));
    results.push(m2);

    // 3. Scroll through all albums (100,000-song library).
    let (m3, _) = measure_scene("scroll_albums_100000", || {
        press(&mut app, KeyCode::Home);
        frame(&mut app, &mut screen);
        loop {
            let before = app.page().cursor;
            press(&mut app, KeyCode::PageDown);
            frame(&mut app, &mut screen);
            if app.page().cursor == before {
                break;
            }
        }
        press(&mut app, KeyCode::Home);
        frame(&mut app, &mut screen);
    });
    results.push(m3);

    // 4. One search on the 100,000-song library, then close back to Albums.
    let (m4, _) = measure_scene("search_100000", || {
        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, synth::COMMON_WORD);
        press(&mut app, KeyCode::Enter);
        settle_quiet(&mut app, &mut screen);
        let text = frame(&mut app, &mut screen);
        assert!(text.contains(synth::COMMON_WORD), "search results missing");
        press(&mut app, KeyCode::Esc);
        settle_quiet(&mut app, &mut screen);
    });
    results.push(m4);

    // 5. A queue of 100,000 tracks: enqueue all tracks, open queue page, draw, close queue.
    let (m5, _) = measure_scene("queue_100000", || {
        for _ in 0..8 {
            if app.tabs.current().screen == Screen::Tracks {
                break;
            }
            app.run("nav.nextTab", &serde_json::Value::Null);
        }
        settle_quiet(&mut app, &mut screen);
        let row_count = app.page().rows.len();
        eprintln!("tracks tab has {row_count} grouped rows");
        assert!(matches!(app.page().rows, Rows::Tracks(_)) && row_count > 50_000, "expected tracks tab, on {:?} with {row_count} rows", app.tabs.current().screen);
        app.page().cursor = 0;
        frame(&mut app, &mut screen);
        press(&mut app, KeyCode::Enter);
        frame(&mut app, &mut screen);
        if app.now.count < 100_000 {
            let need = 100_000 - app.now.count;
            let extra: Vec<String> = (0..need).map(|i| format!("/nonexistent-queue-fill/{i}.wav")).collect();
            let id = app.api.listen_selected();
            app.api.listen_add(id, &extra);
            frame(&mut app, &mut screen);
        }
        assert!(app.now.count >= 100_000, "expected 100,000 queued tracks, got {}", app.now.count);
        press(&mut app, KeyCode::Char('q'));
        settle_quiet(&mut app, &mut screen);
        press(&mut app, KeyCode::PageDown);
        frame(&mut app, &mut screen);
        press(&mut app, KeyCode::Esc);
        settle_quiet(&mut app, &mut screen);
        app.api.stop();
        app.api.clear_queue();
        frame(&mut app, &mut screen);
    });
    results.push(m5);

    drop(app);
    drop(screen);

    // 6. A hundred covers looked at one after another.
    let (mut app_cov, mut screen_cov) = open_first_screen(&dir_1k, true);
    let (m6, _) = measure_scene("covers_100", || {
        for cover in &covers {
            let _ = app_cov.gallery.get(cover, 40, 20);
            let until = Instant::now() + Duration::from_secs(10);
            while app_cov.gallery.waiting() {
                app_cov.gallery.collect();
                assert!(Instant::now() < until, "cover decode timed out");
                std::thread::sleep(Duration::from_millis(1));
            }
            app_cov.gallery.collect();
        }
        frame(&mut app_cov, &mut screen_cov);
    });
    results.push(m6);
    drop(app_cov);
    drop(screen_cov);

    // 7. An hour of ticks while playing (14,400 x 250 ms ticks = 3,600 s).
    let (mut app_play, mut screen_play) = open_first_screen(&dir_play, false);
    app_play.api.set_repeat(chilpa_api::Repeat::All);
    press(&mut app_play, KeyCode::Home);
    press(&mut app_play, KeyCode::Enter);
    settle_quiet(&mut app_play, &mut screen_play);
    press(&mut app_play, KeyCode::Home);
    press(&mut app_play, KeyCode::Enter);
    let wait_play = Instant::now() + Duration::from_secs(10);
    while !app_play.now.playing {
        frame(&mut app_play, &mut screen_play);
        assert!(Instant::now() < wait_play, "playback did not start");
        std::thread::sleep(Duration::from_millis(10));
    }
    let (m7, _) = measure_scene("play_hour_ticks", || {
        for _ in 0..14_400 {
            if app_play.tick() {
                screen_play.draw(|f| chiltuipa::ui::draw(f, &mut app_play)).unwrap();
            }
        }
    });
    results.push(m7);
    app_play.api.stop();
    app_play.api.clear_queue();
    drop(app_play);
    drop(screen_play);

    // 8. Player alone with 100,000 songs (no window, nothing in the queue, nothing playing).
    #[cfg(unix)]
    {
        let wait_live_stable = |max_wait: Duration, stable_for: Duration| {
            let deadline = Instant::now() + max_wait;
            let mut last_live = LIVE_BYTES.load(Ordering::SeqCst);
            let mut stable_since = Instant::now();
            while Instant::now() < deadline && stable_since.elapsed() < stable_for {
                std::thread::sleep(Duration::from_millis(15));
                fence(Ordering::SeqCst);
                let now_live = LIVE_BYTES.load(Ordering::SeqCst);
                if now_live != last_live {
                    last_live = now_live;
                    stable_since = Instant::now();
                }
            }
        };
        // Settle scene 7 teardown before taking scene 8's baseline; otherwise unsettled
        // allocations around drop(app_play) (~33 KB) inflate `base` and mask real retention.
        chilpa_api::settle_preferences(Duration::from_secs(10));
        wait_live_stable(Duration::from_secs(2), Duration::from_millis(250));
        let (m8, _) = measure_scene("player_alone_100000", || {
            use chilpa_chiltuipa_tui_player::Engine;
            set_profile(&dir_100k);
            let mark = |label: &str, base: usize| {
                fence(Ordering::SeqCst);
                let live = LIVE_BYTES.load(Ordering::SeqCst);
                eprintln!("player_alone_100000 phase {label}: live={} B (delta={} B)", live, live as isize - base as isize);
                live
            };
            let b0 = mark("before", 0);
            let mut api = chiltuipa::services::new_facade();
            let b1 = mark("after new_facade", b0);
            api.start_plugins();
            let b2 = mark("after start_plugins", b1);
            api.start_scrobbling();
            let b3 = mark("after start_scrobbling", b2);
            api.start_servers();
            let b4 = mark("after start_servers", b3);
            let mut engine = chiltuipa::player::process::ProcessEngine::new(chiltuipa::player::FacadeEngine::new(api));
            let b5 = mark("after ProcessEngine::new", b4);
            chiltuipa::player::process::trim_heap();
            let b6 = mark("after trim_heap", b5);
            engine.tick();
            let b7 = mark("after tick", b6);
            let _ = b7;
            drop(engine);
            chilpa_api::settle_preferences(Duration::from_secs(10));
            // Background threads started by start_plugins/start_servers/media::start exit
            // asynchronously after drop(engine); give them a moment to finish dropping.
            wait_live_stable(Duration::from_secs(3), Duration::from_millis(250));
            mark("after settle", b0);
        });
        results.push(m8);
    }

    // 9. A Song Swarm: not against the kept limits, but against what it took before.
    swarm_scene(&dir_genres);

    let limits_path = std::env::var_os("CHILTUIPA_MEMORY_LIMITS")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| {
            let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/memory_limits.toml");
            p.exists().then_some(p)
        })
        .unwrap_or_else(|| PathBuf::from("crates/chiltuipa/tests/memory_limits.toml"));
    let limits = load_limits(&limits_path);
    let mut failures = Vec::new();

    println!("\n| scene | peak_bytes | peak_limit | end_bytes | end_limit | alloc_ops | ms |");
    println!("|---|---:|---:|---:|---:|---:|---:|");
    for m in &results {
        let lim = limits.get(m.name);
        let peak_lim = lim.map(|l| l.peak_bytes);
        let end_lim = lim.map(|l| l.end_bytes);
        println!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            m.name,
            m.peak_bytes,
            peak_lim.map_or("none".into(), |v| v.to_string()),
            m.end_bytes,
            end_lim.map_or("none".into(), |v| v.to_string()),
            m.alloc_ops,
            m.elapsed_ms
        );
        if measure_only {
            continue;
        }
        let Some(l) = lim else {
            failures.push(format!("scene {}: missing entry in {}", m.name, limits_path.display()));
            continue;
        };
        for (metric, measured, limit) in [("peak_bytes", m.peak_bytes, l.peak_bytes), ("end_bytes", m.end_bytes, l.end_bytes)] {
            if measured > limit {
                failures.push(format!(
                    "{}.{}: new figure {} exceeds old limit {} (over by {} bytes)",
                    m.name,
                    metric,
                    measured,
                    limit,
                    measured - limit
                ));
            } else if limit >= 65_536 && measured.saturating_mul(120) / 100 < limit {
                let suggested = measured.saturating_mul(110) / 100;
                failures.push(format!(
                    "{}.{}: figure {} is smaller than limit {}; lower the limit to {} in {}",
                    m.name,
                    metric,
                    measured,
                    limit,
                    suggested,
                    limits_path.display()
                ));
            }
        }
    }
    println!(
        "\nprocess VmRSS={} KB, VmHWM={} KB",
        rss_kb("VmRSS"),
        rss_kb("VmHWM")
    );

    if measure_only {
        println!("\n# Suggested memory_limits.toml (measured + 10%):");
        for m in &results {
            let p = (m.peak_bytes.saturating_mul(110) / 100).max(16_384);
            let e = (m.end_bytes.saturating_mul(110) / 100).max(16_384);
            println!("\n[{}]\npeak_bytes = {}\nend_bytes = {}", m.name, p, e);
        }
        return;
    }

    if !failures.is_empty() {
        eprintln!("\nmemory_guard failed:\n  {}", failures.join("\n  "));
        std::process::exit(1);
    }
}
