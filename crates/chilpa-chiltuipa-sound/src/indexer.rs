//! Bounded batch indexer for populating `chiltuipa-sound.db`.
//!
//! Skips entries that are already up to date for `(track_id, size, mtime, ALGO_VER)`,
//! enforces a per-run cap, extracts acoustic feature vectors, writes them in one
//! SQLite transaction, and counts unreadable/failed files without aborting.

use crate::features::extract_features_from_file;
use crate::store::{SoundEntry, SoundStore, StoreError};
use crate::ALGO_VER;
use std::path::PathBuf;

/// Track candidate supplied to [`index_batch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexItem {
    pub track_id: i64,
    pub path: PathBuf,
    pub size: i64,
    pub mtime: i64,
}

/// Counts produced by one bounded [`index_batch`] run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexSummary {
    /// Number of items inspected during this run (at most `max_per_run`).
    pub scanned: usize,
    /// Number of tracks newly extracted and written to the store.
    pub indexed: usize,
    /// Number of tracks skipped because their cached row is already current.
    pub skipped_current: usize,
    /// Number of tracks whose file could not be read or decoded.
    pub failed: usize,
}

/// Indexes up to `max_per_run` items into `store`, writing new rows in one batch.
///
/// Already-current `(track_id, size, mtime, ALGO_VER)` rows are skipped without
/// reading audio files. Individual decode/IO failures increment
/// [`IndexSummary::failed`] and do not abort the rest of the batch.
pub fn index_batch(
    store: &mut SoundStore,
    items: &[IndexItem],
    max_per_run: usize,
) -> Result<IndexSummary, StoreError> {
    let mut summary = IndexSummary::default();
    if max_per_run == 0 || items.is_empty() {
        return Ok(summary);
    }

    let mut pending = Vec::new();
    for item in items.iter().take(max_per_run) {
        summary.scanned += 1;
        if !store.needs_update(item.track_id, item.size, item.mtime, ALGO_VER)? {
            summary.skipped_current += 1;
            continue;
        }
        match extract_features_from_file(&item.path) {
            Ok(vec) if vec.is_finite() => {
                pending.push(SoundEntry {
                    track_id: item.track_id,
                    size: item.size,
                    mtime: item.mtime,
                    algo_ver: ALGO_VER,
                    vec,
                });
            }
            _ => {
                summary.failed += 1;
            }
        }
    }

    if !pending.is_empty() {
        summary.indexed = pending.len();
        store.upsert_batch(&pending)?;
    }

    Ok(summary)
}
