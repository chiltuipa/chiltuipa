//! What the ban costs while nothing happens: the list was read again every 200 ms, whole (Chilpa builds and sorts
//! a document of all its names); now only its switch and counts are asked, and the whole list when they change.
//! With 5, 500 and 5,000 banned names. By hand: `cargo test --release --test ban_speed -- --ignored --nocapture`.

mod common;

use chilpa_api::Chilpa;
use chiltuipa::app::App;
use common::{terminal, turn};
use std::time::{Duration, Instant};

#[test]
#[ignore = "timing, by hand"]
fn the_list_is_not_read_again_while_it_stays() {
    let _turn = turn();
    for count in [5usize, 500, 5_000] {
        let mut api = Chilpa::new();
        api.clear_queue();
        let made = Instant::now();
        for n in 0..count {
            assert!(api.blacklist_toggle_artist(&format!("Banned Artist {n:05} X"), "").is_some());
        }
        let made = made.elapsed();
        let mut app = App::new(api, terminal(true, false), true);
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until {
            app.tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        let at = Instant::now();
        let mut json = 0;
        for _ in 0..10 { json += app.api.blacklist_json(0, "").len(); }
        let whole = at.elapsed() / 10;
        let at = Instant::now();
        let mut short = 0;
        for _ in 0..10 { short += app.api.blacklist_summary_json().len(); }
        let summary = at.elapsed() / 10;
        // An idle window: ticks over two seconds, the longest and the average.
        let (mut longest, mut total, mut n) = (Duration::ZERO, Duration::ZERO, 0u32);
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            let at = Instant::now();
            app.tick();
            let took = at.elapsed();
            longest = longest.max(took);
            total += took;
            n += 1;
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("{count} names (made in {made:?}): the whole list {whole:?} ({json} bytes), its summary {summary:?} ({short} bytes); idle ticks: {n}, longest {longest:?}, average {:?}", total / n.max(1));
        for n in 0..count {
            app.api.blacklist_toggle_artist(&format!("Banned Artist {n:05} X"), "");
        }
    }
}
