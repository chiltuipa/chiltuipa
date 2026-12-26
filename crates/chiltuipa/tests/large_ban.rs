//! A ban on a library of 100,000 songs: what it adds to Enter on the page of all songs, and to the queue that
//! holds them all. Minutes to make; run by hand: `cargo test --release --test large_ban -- --ignored --nocapture`.

mod common;

use chilpa_api::Chilpa;
use chiltuipa::app::App;
use common::{level, terminal, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::path::Path;
use std::time::{Duration, Instant};

fn big(root: &Path) {
    let albums: usize = std::env::var("CT_LARGE_ALBUMS").ok().and_then(|n| n.parse().ok()).unwrap_or(10_000);
    for n in 0..albums {
        let folder = root.join(format!("a{:04}/b{n:05}", n / 2));
        std::fs::create_dir_all(&folder).unwrap();
        for t in 1..=10u32 {
            let (artist, album, title, number) = (format!("Artist {:04}", n / 2), format!("Album {n:05}"), format!("Song {n:05} {t}"), t.to_string());
            level(&folder.join(format!("{t:02}.wav")), if t == 1 { 300 * u32::from(n == 0) + 1 } else { 1 }, 0x1111, &[("TIT2", &title), ("TPE1", &artist), ("TPE2", &artist), ("TALB", &album), ("TRCK", &number)]);
        }
    }
}

fn draw(app: &mut App, screen: &mut ratatui::Terminal<TestBackend>) -> Duration {
    let at = Instant::now();
    app.tick();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    at.elapsed()
}

#[test]
#[ignore = "minutes"]
fn large() {
    let _turn = turn_with(big);
    let mut screen = ratatui::Terminal::new(TestBackend::new(110, 30)).unwrap();
    for banned in [0usize, 5] {
        println!("== {banned} banned artists");
        let mut api = Chilpa::new();
        api.clear_queue();
        for n in 0..banned {
            assert_eq!(api.blacklist_toggle_artist(&format!("Artist {:04}", 100 + n * 7), ""), Some(true));
        }
        let mut app = App::new(api, terminal(true, false), true);
        let until = Instant::now() + Duration::from_secs(4);
        while Instant::now() < until {
            draw(&mut app, &mut screen);
            std::thread::sleep(Duration::from_millis(10));
        }
        app.run("nav.nextTab", &serde_json::Value::Null);
        app.run("nav.nextTab", &serde_json::Value::Null);
        let until = Instant::now() + Duration::from_secs(30);
        while app.page().rows.len() < 1000 {
            draw(&mut app, &mut screen);
            assert!(Instant::now() < until);
        }
        println!("rows {}", app.page().rows.len());
        app.page().cursor = 0;
        for _ in 0..3 {
            draw(&mut app, &mut screen);
        }
        for round in 0..3 {
            let at = Instant::now();
            app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            println!("Enter on the first of all songs, round {round}: {:?}", at.elapsed());
            app.api.stop();
            app.api.clear_queue();
            draw(&mut app, &mut screen);
        }
        let at = Instant::now();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        println!("queue {} (the last Enter {:?})", app.now.count, at.elapsed());
        let mut worst = Duration::ZERO;
        for _ in 0..300 {
            worst = worst.max(draw(&mut app, &mut screen));
            std::thread::sleep(Duration::from_millis(3));
        }
        println!("longest tick with that queue: {worst:?}");
        // A ban that falls on songs that wait in a queue of 100,000.
        let at = Instant::now();
        assert!(app.api.blacklist_toggle_artist("Artist 3000", "").is_some());
        let mut longest = Duration::ZERO;
        while at.elapsed() < Duration::from_secs(6) {
            longest = longest.max(draw(&mut app, &mut screen));
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("longest tick after a ban with the queue: {longest:?}; notice {:?}", app.notice);
        app.api.stop();
        app.api.blacklist_toggle_artist("Artist 3000", "");
        for n in 0..banned {
            app.api.blacklist_toggle_artist(&format!("Artist {:04}", 100 + n * 7), "");
        }
        drop(app);
    }
}
