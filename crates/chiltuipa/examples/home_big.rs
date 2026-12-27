//! The home page on a library of 100,000 songs (issue 40: the page within half a second, covers in the
//! background, bounded memory). The library is made of tiny WAV files with tags, as the other benches do
//! (`tests/compilations_bench.rs`): the facade has no way to write rows without reading files. It is read once
//! into `CT_BIG_DIR` (default: a folder in the temp directory, kept for the next run).
//!
//! `home_big` prints: the first frame of the home page as lines (no shelves, no Discover) and as shelves with
//! Discover, the time until Discover has its list, the longest tick while the page is idle, the memory of the
//! process before and after 200 drawings with the cursor going through every shelf. It fails when the shelves
//! are more than half a second slower to the first frame than the lines, or when a tick takes more than 50 ms.

#[path = "../tests/common/mod.rs"]
mod common;

use chilpa_api::Chilpa;
use chiltuipa::app::{App, Item, Rows};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ALBUMS: usize = 8334;
const TRACKS: usize = 12;
const GENRES: [&str; 8] = ["Jazz", "Rock", "Folk", "Garage", "Ambient", "Blues", "Soul", "Funk"];

fn rss_mb() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = status.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.trim().trim_end_matches(" kB").trim().parse::<f64>().ok()).unwrap_or(0.0);
    kb / 1024.0
}

fn make(music: &Path) {
    for n in 0..ALBUMS {
        let (artist, album) = (format!("Artist {:04}", n / 2), format!("Album {n:05}"));
        let folder = music.join(&artist).join(&album);
        std::fs::create_dir_all(&folder).unwrap();
        let (year, genre) = ((1970 + n % 50).to_string(), GENRES[n % GENRES.len()]);
        for t in 1..=TRACKS {
            let number = t.to_string();
            common::tiny_wav(&folder.join(format!("{t:02} Song.wav")), &[("TIT2", &format!("Song {t}")), ("TPE1", &artist), ("TPE2", &artist), ("TALB", &album), ("TYER", &year), ("TCON", genre), ("TRCK", &number)]);
        }
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn shelf_records(app: &mut App) -> usize {
    let Rows::Mixed(items) = &app.page().rows else { return 0 };
    let at = items.iter().position(|i| matches!(i, Item::Heading(h) if h == "Discover"));
    at.map_or(0, |at| items[at + 1..].iter().take_while(|i| matches!(i, Item::Found { .. })).count())
}

/// Starts the program on the profile and draws until the home page has its first rows; seconds to that frame.
fn first_frame(config: &str, screen: &mut ratatui::Terminal<TestBackend>) -> (App, f64) {
    std::fs::write(chiltuipa::config::Config::path().unwrap(), config).unwrap();
    let _ = std::fs::remove_file(PathBuf::from(std::env::var_os("XDG_CACHE_HOME").unwrap()).join("chiltuipa/discover"));
    let start = Instant::now();
    let mut api = Chilpa::new();
    api.clear_queue();
    let mut app = App::new(api, common::terminal(true, true), true);
    loop {
        app.tick();
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        if common::text(screen.backend()).contains("Album 0") {
            return (app, start.elapsed().as_secs_f64());
        }
        assert!(start.elapsed() < Duration::from_secs(60), "no first frame");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn main() {
    let root = std::env::var_os("CT_BIG_DIR").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("chiltuipa-home-big"));
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    std::fs::create_dir_all(root.join("config/chiltuipa")).ok();
    let music = root.join("music");
    if !root.join("scanned").exists() {
        let made = Instant::now();
        make(&music);
        println!("made {} files in {:.0} s", ALBUMS * TRACKS, made.elapsed().as_secs_f64());
        let read = Instant::now();
        let mut api = Chilpa::new();
        assert!(api.start_scan(&music), "{}", api.now_playing().error);
        while api.scan_status().running {
            api.poll();
            std::thread::sleep(Duration::from_millis(50));
        }
        println!("scanned in {:.0} s, {} albums", read.elapsed().as_secs_f64(), api.albums(1, 0).len());
        std::fs::write(root.join("scanned"), "").unwrap();
    }
    std::fs::create_dir_all(chiltuipa::config::Config::path().unwrap().parent().unwrap()).unwrap();
    let mut screen = ratatui::Terminal::new(TestBackend::new(120, 40)).unwrap();

    // The page without shelves and without Discover.
    let (lines, base) = first_frame("ui.home.view = lines\nui.home.discover = off\n", &mut screen);
    drop(lines);
    println!("first frame, lines, no Discover: {:.3} s", base);

    // The page as shelves, Discover on.
    let before_start = rss_mb();
    let (mut app, first) = first_frame("ui.home.view = shelves\nui.home.discover = on\n", &mut screen);
    println!("first frame, shelves + Discover: {first:.3} s (extra {:.3} s)", first - base);
    let asked = Instant::now();
    let mut longest = Duration::ZERO;
    while shelf_records(&mut app) == 0 {
        let t = Instant::now();
        app.tick();
        longest = longest.max(t.elapsed());
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        assert!(asked.elapsed() < Duration::from_secs(60), "Discover has no list");
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("Discover has {} records {:.3} s after the first frame; longest tick on the way {:.1} ms", shelf_records(&mut app), asked.elapsed().as_secs_f64(), longest.as_secs_f64() * 1e3);

    // Idle: ticks and frames for three seconds.
    let (mut tick_max, mut draw_max) = (Duration::ZERO, Duration::ZERO);
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        let t = Instant::now();
        app.tick();
        tick_max = tick_max.max(t.elapsed());
        let t = Instant::now();
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        draw_max = draw_max.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("idle: longest tick {:.1} ms, longest frame {:.1} ms", tick_max.as_secs_f64() * 1e3, draw_max.as_secs_f64() * 1e3);

    // 200 frames, the cursor along every shelf and down to the next.
    let rss_before = rss_mb();
    let keys = [KeyCode::Right, KeyCode::Right, KeyCode::Right, KeyCode::Right, KeyCode::Right, KeyCode::Tab, KeyCode::Down, KeyCode::Left];
    let (mut scroll_tick, mut scroll_draw, mut key) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    for n in 0..200 {
        let whole = Instant::now();
        press(&mut app, keys[n % keys.len()]);
        let t = Instant::now();
        app.tick();
        scroll_tick = scroll_tick.max(t.elapsed());
        let t = Instant::now();
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        scroll_draw = scroll_draw.max(t.elapsed());
        key = key.max(whole.elapsed());
    }
    let rss_after = rss_mb();
    println!("a key, from the press to the end of its frame: longest {:.1} ms", key.as_secs_f64() * 1e3);
    println!("200 frames with scrolling: longest tick {:.1} ms, longest frame {:.1} ms", scroll_tick.as_secs_f64() * 1e3, scroll_draw.as_secs_f64() * 1e3);
    println!("memory VmRSS: before the page {before_start:.0} MB, page up and idle {rss_before:.0} MB, after 200 frames {rss_after:.0} MB");
    assert!(first - base < 0.5, "the shelves are {:.3} s slower to the first frame", first - base);
    assert!(tick_max < Duration::from_millis(50) && scroll_tick < Duration::from_millis(50) && key < Duration::from_millis(50), "a tick or a key took more than 50 ms");
}
