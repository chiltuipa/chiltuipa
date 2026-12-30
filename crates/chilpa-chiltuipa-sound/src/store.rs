//! Standalone SQLite cache (`chiltuipa-sound.db`, WAL mode).
//!
//! Never opens or touches Chilpa's library database.

use crate::distance::nearest_for_seed;
use crate::{SoundVec, ALGO_VER};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

/// One row of the `track_sound` cache table.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundEntry {
    pub track_id: i64,
    pub size: i64,
    pub mtime: i64,
    pub algo_ver: u32,
    pub vec: SoundVec,
}

#[derive(Debug)]
pub enum StoreError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::Sqlite(e) => write!(f, "sqlite error: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err)
    }
}

pub struct SoundStore {
    conn: Connection,
}

impl SoundStore {
    /// Opens or creates the cache database at `path` in WAL mode.
    pub fn open(path: &Path) -> crate::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        precreate_private_file(path)?;
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS track_sound (
                 track_id INTEGER PRIMARY KEY,
                 size     INTEGER NOT NULL,
                 mtime    INTEGER NOT NULL,
                 algo_ver INTEGER NOT NULL,
                 vec      BLOB    NOT NULL
             );",
        )?;
        Ok(Self { conn })
    }

    /// Opens an existing cache database read-only without creating or modifying it.
    pub fn open_readonly(path: &Path) -> crate::Result<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags)?;
        conn.busy_timeout(std::time::Duration::from_millis(500))?;
        Ok(Self { conn })
    }

    /// Returns the stored entry for `track_id`, if present and valid.
    pub fn get(&self, track_id: i64) -> Result<Option<SoundEntry>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT track_id, size, mtime, algo_ver, vec FROM track_sound WHERE track_id = ?1",
                params![track_id],
                |r| {
                    let track_id: i64 = r.get(0)?;
                    let size: i64 = r.get(1)?;
                    let mtime: i64 = r.get(2)?;
                    let algo_ver: u32 = r.get(3)?;
                    let blob: Vec<u8> = r.get(4)?;
                    Ok((track_id, size, mtime, algo_ver, blob))
                },
            )
            .optional()?;
        Ok(row.and_then(|(track_id, size, mtime, algo_ver, blob)| {
            SoundVec::from_bytes(&blob).map(|vec| SoundEntry {
                track_id,
                size,
                mtime,
                algo_ver,
                vec,
            })
        }))
    }

    /// Returns `true` when `track_id` is missing or its `size`, `mtime`, or `algo_ver` differs.
    pub fn needs_update(&self, track_id: i64, size: i64, mtime: i64, algo_ver: u32) -> Result<bool, StoreError> {
        let row: Option<(i64, i64, u32)> = self
            .conn
            .query_row(
                "SELECT size, mtime, algo_ver FROM track_sound WHERE track_id = ?1",
                params![track_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(row != Some((size, mtime, algo_ver)))
    }

    /// Inserts or replaces a single track vector.
    pub fn upsert(&mut self, entry: &SoundEntry) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO track_sound (track_id, size, mtime, algo_ver, vec)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(track_id) DO UPDATE SET
                 size = excluded.size,
                 mtime = excluded.mtime,
                 algo_ver = excluded.algo_ver,
                 vec = excluded.vec",
            params![entry.track_id, entry.size, entry.mtime, entry.algo_ver, entry.vec.as_bytes()],
        )?;
        Ok(())
    }

    /// Inserts or replaces a batch of track vectors inside one transaction.
    pub fn upsert_batch(&mut self, entries: &[SoundEntry]) -> Result<(), StoreError> {
        if entries.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO track_sound (track_id, size, mtime, algo_ver, vec)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(track_id) DO UPDATE SET
                     size = excluded.size,
                     mtime = excluded.mtime,
                     algo_ver = excluded.algo_ver,
                     vec = excluded.vec",
            )?;
            for entry in entries {
                stmt.execute(params![
                    entry.track_id,
                    entry.size,
                    entry.mtime,
                    entry.algo_ver,
                    entry.vec.as_bytes()
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Removes a track entry from the cache.
    pub fn remove(&mut self, track_id: i64) -> Result<(), StoreError> {
        self.conn.execute("DELETE FROM track_sound WHERE track_id = ?1", params![track_id])?;
        Ok(())
    }

    /// Counts rows currently stored in `track_sound`.
    pub fn count(&self) -> Result<usize, StoreError> {
        let count: i64 = self.conn.query_row("SELECT COUNT(*) FROM track_sound", [], |r| r.get(0))?;
        Ok(count.max(0) as usize)
    }

    /// Loads all valid vectors matching the current [`ALGO_VER`].
    pub fn load_all_vectors(&self) -> Result<Vec<(i64, SoundVec)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_id, vec FROM track_sound WHERE algo_ver = ?1")?;
        let rows = stmt.query_map(params![ALGO_VER], |r| {
            let id: i64 = r.get(0)?;
            let blob: Vec<u8> = r.get(1)?;
            Ok((id, blob))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, blob) = row?;
            if let Some(vec) = SoundVec::from_bytes(&blob) {
                out.push((id, vec));
            }
        }
        Ok(out)
    }
}

fn precreate_private_file(path: &Path) -> crate::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(StoreError::Io(e)),
    }
}

/// Computes `Context::nearness` for `seed_id` directly from `chiltuipa-sound.db`.
///
/// Graceful no-op (empty map) when the database is absent, unreadable, empty, or
/// does not contain `seed_id`.
pub fn nearness_from_db(path: &Path, seed_id: i64) -> BTreeMap<i64, u32> {
    if !path.is_file() {
        return BTreeMap::new();
    }
    let Ok(store) = SoundStore::open_readonly(path) else {
        return BTreeMap::new();
    };
    let Ok(entries) = store.load_all_vectors() else {
        return BTreeMap::new();
    };
    nearest_for_seed(seed_id, &entries)
}
