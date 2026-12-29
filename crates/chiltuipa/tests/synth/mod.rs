//! A synthetic library of any size, the same for the same numbers: tiny
//! silent WAV files with ID3 tags, many artists, records with more than one
//! edition, names in several scripts and some very long titles. Nothing in it
//! comes from anybody's music. The large-library and soak tests and
//! `examples/synth.rs` use it; the CI caches the result by this file's hash.
#![allow(dead_code)]

use std::collections::HashSet;
use std::path::Path;

/// Raise on every change that alters what is written, so that a kept copy is
/// not taken for the new one.
const VERSION: u32 = 1;

/// A word every hundredth title or so has: a search with many hits.
pub const COMMON_WORD: &str = "Harbor";
/// Exactly one title has it: a search with one hit.
pub const RARE_WORD: &str = "Xylograph";

const FIRST: &[&str] = &[
    "Silver", "Hollow", "Amber", "Northern", "Paper", "Velvet", "Quiet", "Iron", "Little", "Crimson", "Wandering", "Glass",
    "Distant", "Burning", "Salt", "Golden", "Midnight", "Slow", "Wild", "Pale", "夜の", "Мороз", "Ærø", "Café", "Zażółć", "Ελληνικά", "Đà", "Ünal",
];
const SECOND: &[&str] = &[
    "Orchard", "Engine", "Lanterns", "Tide", "Choir", "Harbor", "Meadow", "Machine", "Foxes", "Station", "Archive", "Sparrows",
    "Cartographers", "Weather", "Orchestra", "Garden", "Signal", "Ferry", "Kites", "Furnace", "庭園", "Звезда", "Łódź", "Straße", "Ħamrun",
];
const WORDS: &[&str] = &[
    "Morning", "Harbor", "Lantern", "Field", "Stones", "River", "Winter", "Window", "Letter", "Ocean", "Machine", "Garden", "Shadow", "Echo",
    "Thunder", "Bridge", "Mirror", "Paper", "Carousel", "Orbit", "Satellite", "Lighthouse", "Meridian", "Atlas", "Cinder", "Ember", "Static",
    "Daybreak", "Lullaby", "Overture", "Interlude", "Nocturne", "Sonata", "Rhapsody", "Anthem", "Requiem", "Prelude", "Fugue", "Ballad",
    "Dew", "Gate", "Lark", "Moss", "Rain", "Salt", "Smoke", "Tide", "Vessel", "Wire", "Yarrow", "Zephyr", "Blue", "Green", "Red", "Gold",
    "Falling", "Rising", "Waiting", "Burning", "Sleeping", "Walking", "Over", "Under", "Beyond", "Before", "Again", "Tonight", "Always",
    "月光", "雨", "Печаль", "Zażółć", "Œuvre", "Ångström", "Smörgås", "Ñandú", "Çay", "Ελπίδα", "Ünter",
];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a>(&mut self, words: &[&'a str]) -> &'a str {
        words[self.below(words.len())]
    }
}

/// What to make. `seconds` of 0 gives the smallest valid files (50 ms).
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub tracks: usize,
    pub seed: u64,
    pub seconds: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    pub tracks: usize,
    pub albums: usize,
    pub artists: usize,
    /// Records that have a second edition in a folder of its own.
    pub twice: usize,
}

fn title(rng: &mut Rng, long: bool) -> String {
    let count = if long { 14 + rng.below(8) } else { 1 + rng.below(4) };
    let mut words = Vec::new();
    for _ in 0..count {
        words.push(rng.pick(WORDS));
    }
    let mut text = words.join(" ");
    // Folder and file names stay under the limit of 255 bytes.
    while text.len() > 150 {
        text.pop();
    }
    text.trim().to_string()
}

/// Writes the library under `root`, or finds it there complete from before.
pub fn make(root: &Path, spec: Spec) -> Made {
    let mark = root.join(format!(".synthetic-{}-{}-{}-v{VERSION}", spec.tracks, spec.seed, spec.seconds));
    if let Some(made) = std::fs::read_to_string(&mark).ok().and_then(|t| parse(&t)) {
        return made;
    }
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(root).unwrap();
    let mut rng = Rng(spec.seed);
    let artists = (spec.tracks / 25).max(1);
    let names: Vec<String> = (0..artists).map(|n| format!("{} {} {}", rng.pick(FIRST), rng.pick(SECOND), n + 1)).collect();
    let mut seen = HashSet::new();
    let (mut tracks, mut albums, mut twice) = (0, 0, 0);
    while tracks < spec.tracks {
        let at = albums % artists;
        let mut album = title(&mut rng, false);
        while !seen.insert((at, album.clone())) {
            album = title(&mut rng, false);
        }
        let year = (1960 + rng.below(65)).to_string();
        let count = (8 + rng.below(7)).min(spec.tracks - tracks);
        let songs: Vec<String> = (0..count)
            .map(|n| {
                let long = rng.below(50) == 0;
                let mut song = title(&mut rng, long);
                if tracks + n == spec.tracks / 2 {
                    song = format!("{RARE_WORD} {song}");
                }
                song
            })
            .collect();
        let editions: &[&str] = if albums % 4 == 3 && tracks + 2 * count <= spec.tracks { &["[CD 16-44.1]", "[24-96]"] } else { &[""] };
        for edition in editions {
            let folder = if edition.is_empty() { album.clone() } else { format!("{album} {edition}") };
            let place = root.join(&names[at]).join(folder);
            std::fs::create_dir_all(&place).unwrap();
            for (n, song) in songs.iter().enumerate() {
                let number = (n + 1).to_string();
                wav(&place.join(format!("{number:0>2} {song}.wav")), spec.seconds, &[
                    ("TIT2", song), ("TPE1", &names[at]), ("TPE2", &names[at]), ("TALB", &album), ("TYER", &year), ("TRCK", &number),
                ]);
            }
            tracks += count;
        }
        twice += editions.len() - 1;
        albums += 1;
    }
    let made = Made { tracks, albums, artists: artists.min(albums), twice };
    std::fs::write(&mark, format!("{} {} {} {}\n", made.tracks, made.albums, made.artists, made.twice)).unwrap();
    made
}

fn parse(text: &str) -> Option<Made> {
    let n: Vec<usize> = text.split_whitespace().filter_map(|w| w.parse().ok()).collect();
    (n.len() == 4).then(|| Made { tracks: n[0], albums: n[1], artists: n[2], twice: n[3] })
}

/// Mono, 8 bits, 8 kHz silence with an ID3 chunk: 400 bytes of sound for the
/// smallest file, 8,000 for each second.
fn wav(path: &Path, seconds: u32, tags: &[(&str, &str)]) {
    let sound = vec![0x80u8; if seconds == 0 { 400 } else { 8000 * seconds as usize }];
    let mut frames = Vec::new();
    for (id, text) in tags {
        let mut body = vec![1u8, 0xff, 0xfe];
        body.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        frames.extend(id.as_bytes());
        frames.extend((body.len() as u32).to_be_bytes());
        frames.extend([0, 0]);
        frames.extend(body);
    }
    let size = frames.len() as u32;
    let mut id3 = b"ID3\x03\x00\x00".to_vec();
    id3.extend([21, 14, 7, 0].map(|by| (size >> by & 0x7f) as u8));
    id3.extend(frames);
    if id3.len() % 2 == 1 {
        id3.push(0);
    }
    let mut file = Vec::new();
    let mut chunk = |name: &[u8], body: &[u8]| {
        file.extend(name);
        file.extend((body.len() as u32).to_le_bytes());
        file.extend(body);
        if body.len() % 2 == 1 {
            file.push(0);
        }
    };
    let mut format = Vec::new();
    format.extend(1u16.to_le_bytes());
    format.extend(1u16.to_le_bytes());
    format.extend(8000u32.to_le_bytes());
    format.extend(8000u32.to_le_bytes());
    format.extend(1u16.to_le_bytes());
    format.extend(8u16.to_le_bytes());
    chunk(b"fmt ", &format);
    chunk(b"data", &sound);
    chunk(b"id3 ", &id3);
    let mut out = b"RIFF".to_vec();
    out.extend((file.len() as u32 + 4).to_le_bytes());
    out.extend(b"WAVE");
    out.extend(file);
    std::fs::write(path, out).unwrap();
}
