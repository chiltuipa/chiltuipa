//! A library of 100,000 songs (#306): first screen time and peak memory on Home shelves.
//! Ignored: writes and scans 100,000 tiny files once under `CT_100K_DIR` (or temp dir).
//!
//! `cargo test -p chiltuipa --test intro_bench -- --ignored --nocapture`

mod common;

use chiltuipa::app::App;
use ratatui::backend::TestBackend;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn big(root: &Path) {
    for n in 0..10_000usize {
        let artist = format!("Artist {:04}", n / 2);
        let album = format!("Album {n:05}");
        let folder = root.join(&artist).join(&album);
        std::fs::create_dir_all(&folder).unwrap();
        if n < 30 {
            image::RgbImage::from_fn(64, 64, |x, y| {
                image::Rgb([((n * 37) % 255) as u8, (x * 4) as u8, (y * 4) as u8])
            })
            .save(folder.join("cover.png"))
            .unwrap();
        }
        for t in 1..=10 {
            common::tiny_wav(
                &folder.join(format!("{t:02} Song {t}.wav")),
                &[
                    ("TIT2", &format!("Song {t}")),
                    ("TPE1", &artist),
                    ("TPE2", &artist),
                    ("TALB", &album),
                    ("TYER", "2001"),
                    ("TRCK", &t.to_string()),
                ],
            );
        }
    }
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.trim().trim_end_matches(" kB").parse::<u64>().ok())
        .unwrap_or(0)
}

fn hwm_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.trim().trim_end_matches(" kB").parse::<u64>().ok())
        .unwrap_or(0)
}

#[test]
#[ignore = "a bench of its own: writes and scans 100,000 files"]
fn first_screen_on_a_hundred_thousand_songs() {
    let dir = std::env::var_os("CT_100K_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| common::base_temp().join("chiltuipa-bench-100k"));
    let ready = dir.join("scanned.ok");
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        std::env::set_var(name, dir.join(folder));
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    if !ready.exists() {
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["config", "data", "cache", "music"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        big(&dir.join("music"));
        let mut api = chiltuipa::services::new_facade();
        assert!(api.start_scan(&dir.join("music")), "{}", api.now_playing().error);
        while api.scan_status().running {
            api.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        api.use_output("file:capture", false);
        drop(api);
        std::fs::write(&ready, "ok").unwrap();
    }
    let intro_off = std::env::var_os("CT_100K_INTRO").is_some_and(|v| v == "off");
    std::fs::create_dir_all(dir.join("config/chiltuipa")).unwrap();
    let cfg = if intro_off { "ui.home.discover = off\nintro = off\n" } else { "ui.home.discover = off\n" };
    std::fs::write(dir.join("config/chiltuipa/config"), cfg).unwrap();

    let started = Instant::now();
    let mut api = chiltuipa::services::new_facade();
    let _ = api.stats();
    let mut app = App::new(api, common::terminal(true, true), true);
    if !intro_off {
        app.arm_intro(false);
    }
    let mut screen = ratatui::Terminal::new(TestBackend::new(129, 29)).unwrap();
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let first_frame = started.elapsed();
    let until = Instant::now() + Duration::from_secs(30);
    while app.busy() {
        assert!(Instant::now() < until, "still busy");
        std::thread::sleep(Duration::from_millis(10));
        app.tick();
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    }
    let settled = started.elapsed();
    let rss_settled = rss_kb() / 1024;
    if app.intro.is_some() {
        app.intro_at(Duration::from_millis(1500));
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    }
    eprintln!(
        "100k bench (intro={}): first_frame={} ms, settled={} ms, rss_settled={} MiB, rss_after={} MiB, peak={} MiB",
        if intro_off { "off" } else { "on" },
        first_frame.as_millis(),
        settled.as_millis(),
        rss_settled,
        rss_kb() / 1024,
        hwm_kb() / 1024
    );
}
