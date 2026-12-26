//! The smallest frontend there can be: it adds a folder, plays its first
//! album and prints what the facade says. No toolkit, no display, no
//! session bus.
//!
//! `headless FOLDER OUTPUT SECONDS`, with `CHILPA_DEV=1` for `file:` outputs.
use chilpa_api::Chilpa;
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = args.next().expect("a folder");
    let output = args.next().expect("an output");
    let seconds: f64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(5.0);

    let started = Instant::now();
    let mut api = Chilpa::new();
    println!("facade ready in {:?}", started.elapsed());
    api.start_services();
    println!("services started in {:?}", started.elapsed());

    assert!(api.start_scan(folder.as_ref()), "{}", api.now_playing().error);
    while api.scan_status().running {
        api.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("scan: {:?}", api.scan_status().summary);
    let albums = api.albums(100, 0);
    for album in &albums {
        println!("album {} {} - {} ({} tracks) cover={:?}", album.id, album.artist, album.title, album.track_count, album.artwork_path);
    }
    api.use_output(&output, false);
    api.play_album(albums.first().expect("an album").id, &output, false);
    let from = Instant::now();
    let mut last = 0;
    while from.elapsed().as_secs_f64() < seconds {
        let now = api.poll();
        if from.elapsed().as_secs() > last {
            last = from.elapsed().as_secs();
            println!("{} | {} | {:.1}/{:.1}s | {} | {} | bit_perfect={} | {}", now.playing, now.title, now.seconds, now.total_seconds, now.quality.long(), now.format, now.bit_perfect, now.error);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("path: {}", api.audio_signal_path());
}
