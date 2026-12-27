//! Fixtures are tab-separated rows, one track a line:
//! id, album, album artist, artist, disc, number, title, path, quality, image.
//! Quality is "FLAC/24/96000", "DSD/-/2822400" or "MP3".
#![allow(dead_code)]

use chilpa_copies::{Album, Quality, Tier, Track};

pub fn quality(spec: &str) -> Quality {
    let mut parts = spec.split('/');
    let format = parts.next().unwrap_or("").to_string();
    let bits = parts.next().and_then(|b| b.parse::<u8>().ok());
    let rate_hz = parts.next().and_then(|r| r.parse::<u32>().ok());
    let tier = match format.as_str() {
        "DSD" => Tier::Dsd,
        "MP3" | "AAC" | "Opus" | "Ogg" => Tier::Lossy,
        _ if bits.is_some_and(|b| b >= 24) || rate_hz.is_some_and(|r| r > 48_000) => Tier::HiRes,
        _ => Tier::Lossless,
    };
    Quality {
        format,
        tier,
        bits,
        rate_hz,
    }
}

pub fn fixture(name: &str) -> Vec<Track> {
    let text = std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}.tsv",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            assert_eq!(f.len(), 10, "{line}");
            Track {
                id: f[0].parse().unwrap(),
                album: f[1].into(),
                album_artist: f[2].into(),
                artist: f[3].into(),
                disc: f[4].parse().unwrap(),
                number: f[5].parse().unwrap(),
                title: f[6].into(),
                path: f[7].into(),
                quality: quality(f[8]),
                image: f[9] == "1",
            }
        })
        .collect()
}

/// The album that holds this track.
pub fn album_of(albums: &[Album], id: i64) -> &Album {
    let hits: Vec<&Album> = albums
        .iter()
        .filter(|a| {
            a.copies
                .iter()
                .any(|c| c.tracks.contains(&id) || c.also.contains(&id))
        })
        .collect();
    assert_eq!(hits.len(), 1, "track {id} must be in exactly one album");
    hits[0]
}

/// Every id once in the answer.
pub fn ids(albums: &[Album]) -> Vec<i64> {
    let mut all: Vec<i64> = albums
        .iter()
        .flat_map(|a| {
            a.copies
                .iter()
                .flat_map(|c| c.tracks.iter().chain(&c.also).copied())
        })
        .collect();
    all.sort_unstable();
    all
}
