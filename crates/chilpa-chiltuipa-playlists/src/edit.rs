//! In-session edit history and move planning for open playlists.
//!
//! Playlists in Chilpa are addressed by position rather than stable row keys,
//! so each edit records the playlist id, name, and track ids as it left them
//! ([`Stamp`]). An edit is taken back only while the playlist still matches
//! that stamp, so a playlist changed elsewhere (or another playlist) is never
//! overwritten.
//!
//! Invariants: history keeps at most [`DEPTH`] edits (oldest dropped first);
//! `pop_if_matches` clears the stack on a stamp mismatch so stale edits can
//! never be applied out of order, and keeps it when the newest edit is of
//! another playlist, which has not changed by that; `plan_move` never steps outside `0..len`.

/// How many local playlist edits can be taken back in one session.
pub const DEPTH: usize = 50;

/// Snapshot of a playlist right after an edit, used to guard undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub playlist_id: i64,
    pub name: String,
    pub track_ids: Vec<i64>,
}

/// One reversible edit of a local playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaylistEdit {
    Move {
        playlist_id: i64,
        from: usize,
        to: usize,
        after: Stamp,
    },
    Remove {
        playlist_id: i64,
        position: usize,
        track_id: i64,
        /// Its queue entry: a song the library does not hold has no id to come back by.
        path: String,
        after: Stamp,
    },
    Rename {
        playlist_id: i64,
        old_name: String,
        new_name: String,
        after: Stamp,
    },
}

impl PlaylistEdit {
    /// The playlist id this edit touched.
    pub fn playlist_id(&self) -> i64 {
        match self {
            PlaylistEdit::Move { playlist_id, .. }
            | PlaylistEdit::Remove { playlist_id, .. }
            | PlaylistEdit::Rename { playlist_id, .. } => *playlist_id,
        }
    }

    /// The playlist state immediately after this edit ran.
    pub fn after(&self) -> &Stamp {
        match self {
            PlaylistEdit::Move { after, .. }
            | PlaylistEdit::Remove { after, .. }
            | PlaylistEdit::Rename { after, .. } => after,
        }
    }
}

/// Result of attempting to pop the latest edit for undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopResult {
    Edit(PlaylistEdit),
    Empty,
    /// The playlist no longer matches the state left by the latest edit.
    Changed,
}

/// Bounded stack of local playlist edits.
#[derive(Clone, Debug, Default)]
pub struct History {
    edits: Vec<PlaylistEdit>,
}

impl History {
    pub fn new() -> Self {
        Self { edits: Vec::new() }
    }

    pub fn push(&mut self, edit: PlaylistEdit) {
        self.edits.push(edit);
        if self.edits.len() > DEPTH {
            self.edits.remove(0);
        }
    }

    /// Pops the newest edit if `current` matches its post-edit stamp.
    /// Clears the stack on mismatch so stale edits are discarded. An edit of
    /// another playlist stays for that playlist: there is nothing to undo here.
    pub fn pop_if_matches(&mut self, current: &Stamp) -> PopResult {
        let Some(last) = self.edits.last() else {
            return PopResult::Empty;
        };
        if last.playlist_id() != current.playlist_id {
            return PopResult::Empty;
        }
        if last.after() != current {
            self.edits.clear();
            return PopResult::Changed;
        }
        match self.edits.pop() {
            Some(edit) => PopResult::Edit(edit),
            None => PopResult::Empty,
        }
    }

    pub fn clear(&mut self) {
        self.edits.clear();
    }

    pub fn len(&self) -> usize {
        self.edits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// True if the newest edit belongs to `playlist_id`.
    pub fn can_undo_for(&self, playlist_id: i64) -> bool {
        self.edits.last().is_some_and(|e| e.playlist_id() == playlist_id)
    }
}

/// Destination index when moving row `at` by one step in a list of `len` rows.
/// Returns `None` when the move would leave `0..len`.
pub fn plan_move(len: usize, at: usize, up: bool) -> Option<usize> {
    if len == 0 || at >= len {
        return None;
    }
    if up {
        at.checked_sub(1)
    } else if at + 1 < len {
        Some(at + 1)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(id: i64, name: &str, ids: &[i64]) -> Stamp {
        Stamp { playlist_id: id, name: name.to_string(), track_ids: ids.to_vec() }
    }

    #[test]
    fn move_bounds() {
        assert_eq!(plan_move(0, 0, true), None);
        assert_eq!(plan_move(0, 0, false), None);
        assert_eq!(plan_move(3, 0, true), None);
        assert_eq!(plan_move(3, 0, false), Some(1));
        assert_eq!(plan_move(3, 1, true), Some(0));
        assert_eq!(plan_move(3, 1, false), Some(2));
        assert_eq!(plan_move(3, 2, true), Some(1));
        assert_eq!(plan_move(3, 2, false), None);
        assert_eq!(plan_move(3, 3, true), None);
    }

    #[test]
    fn undo_matches_stamp_and_clears_on_mismatch() {
        let mut h = History::new();
        assert_eq!(h.pop_if_matches(&stamp(1, "Mix", &[10, 20])), PopResult::Empty);

        let e1 = PlaylistEdit::Move {
            playlist_id: 1,
            from: 0,
            to: 1,
            after: stamp(1, "Mix", &[20, 10]),
        };
        h.push(e1.clone());
        assert!(h.can_undo_for(1));
        assert!(!h.can_undo_for(2));

        assert_eq!(h.pop_if_matches(&stamp(1, "Mix", &[20, 10])), PopResult::Edit(e1));
        assert!(h.is_empty());

        h.push(PlaylistEdit::Remove {
            playlist_id: 1,
            position: 1,
            track_id: 10,
            path: "/music/ten.flac".into(),
            after: stamp(1, "Mix", &[20]),
        });
        assert_eq!(h.pop_if_matches(&stamp(1, "Mix", &[20, 99])), PopResult::Changed);
        assert!(h.is_empty());
    }

    #[test]
    fn undo_on_another_playlist_keeps_the_history() {
        let mut h = History::new();
        let edit = PlaylistEdit::Move { playlist_id: 1, from: 0, to: 1, after: stamp(1, "Mix", &[20, 10]) };
        h.push(edit.clone());
        assert_eq!(h.pop_if_matches(&stamp(2, "Other", &[30])), PopResult::Empty);
        assert_eq!(h.len(), 1);
        assert_eq!(h.pop_if_matches(&stamp(1, "Mix", &[20, 10])), PopResult::Edit(edit));
    }

    #[test]
    fn depth_cap_evicts_oldest() {
        let mut h = History::new();
        for i in 0..(DEPTH + 5) {
            h.push(PlaylistEdit::Rename {
                playlist_id: 1,
                old_name: format!("old-{i}"),
                new_name: format!("new-{i}"),
                after: stamp(1, &format!("new-{i}"), &[]),
            });
        }
        assert_eq!(h.len(), DEPTH);
        let newest = DEPTH + 4;
        assert_eq!(
            h.pop_if_matches(&stamp(1, &format!("new-{newest}"), &[])),
            PopResult::Edit(PlaylistEdit::Rename {
                playlist_id: 1,
                old_name: format!("old-{newest}"),
                new_name: format!("new-{newest}"),
                after: stamp(1, &format!("new-{newest}"), &[]),
            })
        );
    }
}
