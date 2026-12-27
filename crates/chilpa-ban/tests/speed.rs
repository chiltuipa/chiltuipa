//! How long the question takes on 75,000 songs with 5, 500 and 5,000 banned names, by the lookup and by comparing
//! with every name as it was before. By hand: `cargo test --release -p chilpa-ban --test speed -- --ignored --nocapture`.

use chilpa_ban::{key, Names};
use std::time::Instant;

fn name(n: usize) -> String {
    format!("Banned Artist {n:05} X")
}

#[test]
#[ignore = "timing, by hand"]
fn on_75000_songs() {
    let credits: Vec<String> = (0..75_000)
        .map(|n| format!("Artist {:04} & Friend {}", n / 10, n % 7))
        .collect();
    for count in [5usize, 500, 5_000] {
        let list: Names = (0..count).map(name).collect();
        let keys: Vec<String> = (0..count).map(|n| key(&name(n))).collect();
        let at = Instant::now();
        let hits = credits
            .iter()
            .filter(|credit| list.bans(credit, "Song", |_| Vec::new()))
            .count();
        let after = at.elapsed();
        let at = Instant::now();
        let mut old = 0;
        for credit in &credits {
            let inside = key(credit);
            old += usize::from(keys.iter().any(|name| inside.contains(name.as_str())));
        }
        let before = at.elapsed();
        println!("{count} names, 75,000 songs: by the lookup {after:?}, comparing with every name {before:?} (hits {hits}, {old})");
    }
}
