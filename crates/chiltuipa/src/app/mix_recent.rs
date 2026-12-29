//! What the last Song Swarms had, kept for some days so that the next one steps back from it (#311).
//!
//! `chilpa-chiltuipa-mix` has no clock and no files: this file keeps the lists, the page of `mix.rs` hands them to the draw with the
//! days since. The file `swarm-recent.json` lies beside the other state of the program, belongs to its owner alone (0600),
//! is never larger than a few hundred kilobytes (the newest lists, none older than three weeks) and is read with a limit;
//! one that is damaged or too big is ignored and written new.

use chilpa_chiltuipa_mix::Recent;
use std::path::{Path, PathBuf};

/// So many lists are kept, so many days, and so many songs of each.
pub(super) const MOST_LISTS: usize = 40;
pub(super) const DAYS_KEPT: u64 = 21;
pub(super) const MOST_SONGS: usize = 150;
/// The most the file may hold when it is read.
const MOST_BYTES: u64 = 1 << 20;
const DAY: u64 = 86_400;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    /// The song the swarm started from.
    seed: i64,
    /// When it was shown, in seconds since 1970.
    at: u64,
    ids: Vec<i64>,
}

/// The lists of the last days, oldest first.
#[derive(Default)]
pub(super) struct Recents {
    lists: Vec<Entry>,
    loaded: bool,
}

fn file() -> Option<PathBuf> {
    crate::config::Config::path().map(|p| p.with_file_name("swarm-recent.json"))
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A number for the roll of a new list: the clock and a counter, so two lists in one instant differ. Never 0.
pub(super) fn fresh_seed() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let mixed = (nanos ^ COUNT.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (mixed ^ (mixed >> 29)).max(1)
}

impl Recents {
    /// Reads the file the first time it is asked.
    fn load(&mut self, now: u64) {
        if !self.loaded {
            self.loaded = true;
            if let Some(path) = file() {
                self.lists = Self::read_from(&path).unwrap_or_default();
                self.prune(now);
            }
        }
    }

    /// What the earlier lists had, for the draw of a list from `seed`.
    pub(super) fn recent(&mut self, now: u64, seed: i64) -> Vec<Recent> {
        self.load(now);
        self.lists
            .iter()
            .flat_map(|e| e.ids.iter().map(move |&id| Recent { id, days: (now.saturating_sub(e.at) / DAY).min(u64::from(u32::MAX)) as u32, same_song: e.seed == seed }))
            .collect()
    }

    /// A list that was shown. Written at once: a window that is closed does not lose it.
    pub(super) fn add(&mut self, now: u64, seed: i64, ids: &[i64]) {
        self.load(now);
        self.lists.push(Entry { seed, at: now, ids: ids.iter().copied().filter(|&id| id != seed).take(MOST_SONGS).collect() });
        self.prune(now);
        if let Some(path) = file() {
            self.write_to(&path);
        }
    }

    fn prune(&mut self, now: u64) {
        self.lists.retain(|e| now.saturating_sub(e.at) <= DAYS_KEPT * DAY);
        let extra = self.lists.len().saturating_sub(MOST_LISTS);
        self.lists.drain(..extra);
    }

    fn write_to(&self, path: &Path) {
        let lists: Vec<serde_json::Value> = self.lists.iter().map(|e| serde_json::json!({"seed": e.seed, "at": e.at, "ids": e.ids})).collect();
        let text = serde_json::json!({ "lists": lists }).to_string();
        let new = path.with_extension("json.new");
        let written = {
            use std::io::Write as _;
            let _ = std::fs::remove_file(&new);
            // Owner only: it holds what somebody listens to.
            owner_only().open(&new).and_then(|mut f| f.write_all(text.as_bytes()))
        };
        if written.is_ok() {
            let _ = std::fs::rename(new, path);
        }
    }

    fn read_from(path: &Path) -> Option<Vec<Entry>> {
        if std::fs::metadata(path).ok()?.len() > MOST_BYTES {
            let _ = std::fs::remove_file(path);
            return None;
        }
        let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        let lists = value.get("lists")?.as_array()?;
        Some(
            lists
                .iter()
                .filter_map(|l| {
                    let ids = l.get("ids")?.as_array()?.iter().filter_map(serde_json::Value::as_i64).take(MOST_SONGS).collect();
                    Some(Entry { seed: l.get("seed")?.as_i64()?, at: l.get("at")?.as_u64()?, ids })
                })
                .collect(),
        )
    }
}

/// A new file that only its owner can read. On Windows the profile's folder already is the user's alone.
fn owner_only() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(days: u64) -> u64 {
        10_000_000 + days * DAY
    }

    #[test]
    fn days_and_the_same_song_are_told_to_the_draw() {
        let mut r = Recents { lists: Vec::new(), loaded: true };
        r.lists.push(Entry { seed: 1, at: at(0), ids: vec![5, 6] });
        r.lists.push(Entry { seed: 2, at: at(3), ids: vec![7] });
        let got = r.recent(at(5), 1);
        assert_eq!(got, vec![Recent { id: 5, days: 5, same_song: true }, Recent { id: 6, days: 5, same_song: true }, Recent { id: 7, days: 2, same_song: false }]);
    }

    #[test]
    fn old_and_many_lists_are_dropped_and_the_seed_is_not_kept() {
        let mut r = Recents { lists: Vec::new(), loaded: true };
        for i in 0..60 {
            r.lists.push(Entry { seed: i, at: at(0), ids: vec![i] });
        }
        r.prune(at(1));
        assert_eq!(r.lists.len(), MOST_LISTS);
        assert_eq!(r.lists[0].seed, 20, "the newest are kept");
        r.prune(at(DAYS_KEPT + 1));
        assert!(r.lists.is_empty(), "nothing older than {DAYS_KEPT} days");
    }

    #[test]
    fn written_for_the_owner_alone_and_read_again_and_junk_is_ignored() {
        let dir = std::env::temp_dir().join(format!("swarm-recent-{}", fresh_seed()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("swarm-recent.json");
        let mut r = Recents { lists: Vec::new(), loaded: true };
        r.lists.push(Entry { seed: 4, at: at(1), ids: (0..400).collect() });
        r.lists[0].ids.truncate(MOST_SONGS);
        r.write_to(&path);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
        assert_eq!(Recents::read_from(&path), Some(r.lists.clone()));
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Recents::read_from(&path), None);
        std::fs::write(&path, vec![b' '; (MOST_BYTES + 1) as usize]).unwrap();
        assert_eq!(Recents::read_from(&path), None);
        assert!(!path.exists(), "a file that is too big is removed");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_new_seeds_differ_and_are_never_zero() {
        let a = fresh_seed();
        assert!(a != 0 && a != fresh_seed());
    }
}
