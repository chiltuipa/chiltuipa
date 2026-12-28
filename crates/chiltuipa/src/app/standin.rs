//! A cover from another edition of the same record, for an edition that has none.
//!
//! The library may hold one record in several editions (Chilpa groups them by album artist and title); the one
//! shown is often the best in quality, and that one may have no cover file while another edition has. Then the
//! other edition's cover stands in: the one whose year is nearest, the best in quality first among equals.
//! Only a stand-in for drawing: nothing is written to the library or to a folder, an edition's own cover (a cover
//! chosen by hand is its own) always wins, no service is asked, and no folder is read for pictures: the paths are
//! the ones Chilpa already keeps for the editions.

use super::App;
use std::time::{Duration, Instant};

/// How long an answer is kept: a scan or a cover that arrived is taken up after this at the latest.
pub(super) const KEPT: Duration = Duration::from_secs(20);

impl App {
    /// The cover to draw for record `album`, whose own cover path is `own`.
    pub fn standin(&mut self, album: i64, own: String) -> String {
        standin_in(&mut self.api, &mut self.standins, self.standin_kept, album, own)
    }
}

pub(super) fn standin_in(
    api: &mut chilpa_api::Chilpa,
    standins: &mut std::collections::HashMap<i64, (Instant, String)>,
    kept: Duration,
    album: i64,
    own: String,
) -> String {
    if !own.is_empty() || album <= 0 {
        return own;
    }
    if let Some((at, path)) = standins.get(&album) {
        if at.elapsed() < kept {
            return path.clone();
        }
    }
    let path = other_edition_cover(api, album);
    if standins.len() > 4096 {
        standins.clear();
    }
    standins.insert(album, (Instant::now(), path.clone()));
    path
}

fn other_edition_cover(api: &mut chilpa_api::Chilpa, album: i64) -> String {
    // The row asked with the path it was read with; the library may have a cover for the record by now.
    let here = api.album(album);
    if let Some(path) = here.as_ref().map(|a| a.artwork_path.clone()).filter(|p| !p.is_empty()) {
        return path;
    }
    let versions = api.album_versions(album);
    if versions.len() < 2 {
        return String::new();
    }
    let year = here.and_then(|a| a.year);
    let mut best: Option<(u32, usize, String)> = None;
    for (rank, version) in versions.iter().enumerate().filter(|(_, v)| v.id != album) {
        let Some(other) = api.album(version.id) else { continue };
        if other.artwork_path.is_empty() || !std::path::Path::new(&other.artwork_path).is_file() {
            continue;
        }
        let apart = match (year, other.year) {
            (Some(a), Some(b)) => a.abs_diff(b),
            (Some(_), None) => u32::MAX - 1,
            _ => 0,
        };
        if best.as_ref().is_none_or(|(d, r, _)| (apart, rank) < (*d, *r)) {
            best = Some((apart, rank, other.artwork_path));
        }
    }
    best.map(|(_, _, path)| path).unwrap_or_default()
}
