//! What planning costs: `cargo run --release -p chilpa-chiltuipa-dj-plan --example cost`.
//! Made-up songs of five minutes with everything known, which is the most work there is.
use chilpa_chiltuipa_dj_plan::{plan, Beat, Chroma, Desk, Ending, EndingKind, Mark, Song, SongNotes, Stretch, Voice};
use std::hint::black_box;
use std::time::{Duration, Instant};

const SECONDS: f64 = 300.0;

fn song(id: u64) -> Song {
    // From 116 to 125 beats a minute.
    let beat = 60.0 / (116.0 + (id * 7 % 10) as f64);
    let count = (SECONDS / beat) as usize;
    let piece = |n: usize| (n as f64 * 2.0, n as f64 * 2.0 + 2.0);
    let mut strength = [0.1; 12];
    for (note, how) in [(0, 1.0), (4, 0.8), (7, 0.9)] { strength[note] = how; }
    let voices = (4..60).map(|n| Voice { from: n as f64 * 4.0 + 0.2, to: n as f64 * 4.0 + 3.6, certainty: 0.9 });
    Song {
        id,
        length: SECONDS,
        notes: SongNotes {
            loudness: Some(-9.0),
            level: Some(vec![-9.0; SECONDS as usize * 10]),
            ending: Some(Ending { kind: EndingKind::Cut, certainty: 0.9 }),
            beats: Some((0..count).map(|n| Beat { time: n as f64 * beat, place: (n % 4) as u8 + 1, certainty: 0.9 }).collect()),
            stretches: Some(vec![Stretch { from: 0.0, to: (count - 1) as f64 * beat, certainty: 0.95 }]),
            phrases: Some((0..count / 16).map(|n| Mark { time: n as f64 * 16.0 * beat, certainty: 0.9 }).collect()),
            voices: Some(voices.collect()),
            notes: Some((0..150).map(piece).map(|(from, to)| Chroma { from, to, strength, certainty: 0.9 }).collect()),
            ..SongNotes::default()
        },
        ..Song::default()
    }
}

fn main() {
    let songs: Vec<Song> = (0..30).map(song).collect();
    let best = |work: &dyn Fn()| (0..7).map(|_| { let start = Instant::now(); work(); start.elapsed() }).min().unwrap_or(Duration::ZERO);
    let whole = best(&|| { black_box(plan(black_box(&songs), &[])); });
    let desk = Desk::new(songs[0].clone(), [songs[1].clone()]);
    let once = best(&|| { let mut desk = desk.clone(); desk.notes(1, songs[1].notes.clone()); black_box(desk.ready()); });
    println!("{} {}, one thread", std::env::consts::ARCH, std::env::consts::OS);
    println!("30 songs of 5 minutes planned at once: {:.2} ms", whole.as_secs_f64() * 1e3);
    println!("one change planned anew when notes arrive: {:.3} ms", once.as_secs_f64() * 1e3);
}
