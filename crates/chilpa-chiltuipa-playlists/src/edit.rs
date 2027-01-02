//! In-session edit history of open playlists.
//!
//! Playlists in Chilpa are addressed by position rather than stable row keys,
//! so each edit records the playlist id, its name and its songs as it left them
//! ([`Stamp`]). An edit is taken back, or made again, only while the playlist
//! still matches that stamp, so a playlist changed elsewhere (or another
//! playlist) is never overwritten.
//!
//! An edit is kept as what it did ([`Change`]). Taking it back is the same
//! kind of change the other way round ([`Change::turned`]), so undo and redo
//! need no code of their own for each edit.
//!
//! Invariants: history keeps at most [`DEPTH`] edits (oldest dropped first);
//! a stamp mismatch clears both the undo and the redo side, so stale edits can
//! never be applied out of order, and an edit of another playlist stays, which
//! has not changed by that; a new edit drops what could be made again.

/// How many local playlist edits can be taken back in one session.
pub const DEPTH: usize = 50;

/// Snapshot of a playlist right after an edit, used to guard undo and redo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub playlist_id: i64,
    pub name: String,
    /// By id and path: all songs that the library does not hold have the id 0.
    pub songs: Vec<Song>,
}

/// A song as an edit keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    pub id: i64,
    /// Its queue entry: a song the library does not hold has no id to come back by.
    pub path: String,
}

/// What an edit did to a playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Single moves `(from, to)`, one after another.
    Move(Vec<(usize, usize)>),
    /// These songs were taken out; the places (ascending) are those they had.
    Remove(Vec<(usize, Song)>),
    /// These songs were put in; the places (ascending) are those they have now.
    Insert(Vec<(usize, Song)>),
    /// All songs were exchanged for others, as when a playlist is read from its file again.
    Replace { from: Vec<Song>, to: Vec<Song> },
    Rename { from: String, to: String },
}

impl Change {
    /// The change that takes this one back.
    pub fn turned(&self) -> Change {
        match self {
            Change::Move(moves) => Change::Move(moves.iter().rev().map(|&(from, to)| (to, from)).collect()),
            Change::Remove(songs) => Change::Insert(songs.clone()),
            Change::Insert(songs) => Change::Remove(songs.clone()),
            Change::Replace { from, to } => Change::Replace { from: to.clone(), to: from.clone() },
            Change::Rename { from, to } => Change::Rename { from: to.clone(), to: from.clone() },
        }
    }
}

/// One reversible edit of a local playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistEdit {
    pub change: Change,
    /// The playlist as the edit left it, or as its undo did.
    pub after: Stamp,
}

/// Result of attempting to pop the latest edit for undo or redo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopResult {
    Edit(PlaylistEdit),
    Empty,
    /// The playlist no longer matches the state left by the latest edit.
    Changed,
}

/// Bounded stacks of local playlist edits: those to take back, and those taken back.
#[derive(Clone, Debug, Default)]
pub struct History {
    edits: Vec<PlaylistEdit>,
    undone: Vec<PlaylistEdit>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// A new edit: what was taken back before it can not be made again.
    pub fn push(&mut self, edit: PlaylistEdit) {
        self.undone.clear();
        self.keep(edit);
    }

    /// An edit that was made again.
    pub fn push_redone(&mut self, edit: PlaylistEdit) {
        self.keep(edit);
    }

    /// An edit that was taken back; its stamp is the playlist after that.
    pub fn push_undone(&mut self, edit: PlaylistEdit) {
        self.undone.push(edit);
    }

    fn keep(&mut self, edit: PlaylistEdit) {
        self.edits.push(edit);
        if self.edits.len() > DEPTH {
            self.edits.remove(0);
        }
    }

    /// Pops the newest edit if `current` matches its stamp.
    /// Clears the history on mismatch so stale edits are discarded. An edit of
    /// another playlist stays for that playlist: there is nothing to undo here.
    pub fn pop_if_matches(&mut self, current: &Stamp) -> PopResult {
        let found = pop(&mut self.edits, current);
        self.unless_changed(found)
    }

    /// The same for the newest edit that was taken back.
    pub fn pop_undone_if_matches(&mut self, current: &Stamp) -> PopResult {
        let found = pop(&mut self.undone, current);
        self.unless_changed(found)
    }

    fn unless_changed(&mut self, found: PopResult) -> PopResult {
        if found == PopResult::Changed {
            self.clear();
        }
        found
    }

    pub fn clear(&mut self) {
        self.edits.clear();
        self.undone.clear();
    }

    pub fn len(&self) -> usize {
        self.edits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// True if the newest edit belongs to `playlist_id`.
    pub fn can_undo_for(&self, playlist_id: i64) -> bool {
        self.edits.last().is_some_and(|e| e.after.playlist_id == playlist_id)
    }

    /// True if the newest edit taken back belongs to `playlist_id`.
    pub fn can_redo_for(&self, playlist_id: i64) -> bool {
        self.undone.last().is_some_and(|e| e.after.playlist_id == playlist_id)
    }
}

fn pop(edits: &mut Vec<PlaylistEdit>, current: &Stamp) -> PopResult {
    match edits.last() {
        Some(last) if last.after.playlist_id != current.playlist_id => PopResult::Empty,
        Some(last) if last.after != *current => PopResult::Changed,
        _ => edits.pop().map_or(PopResult::Empty, PopResult::Edit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(id: i64, name: &str, ids: &[i64]) -> Stamp {
        Stamp { playlist_id: id, name: name.to_string(), songs: ids.iter().map(|&id| song(id, &format!("/music/{id}.flac"))).collect() }
    }

    fn song(id: i64, path: &str) -> Song {
        Song { id, path: path.to_string() }
    }

    fn moved(from: usize, to: usize, after: Stamp) -> PlaylistEdit {
        PlaylistEdit { change: Change::Move(vec![(from, to)]), after }
    }

    #[test]
    fn undo_matches_stamp_and_clears_on_mismatch() {
        let mut h = History::new();
        assert_eq!(h.pop_if_matches(&stamp(1, "Mix", &[10, 20])), PopResult::Empty);

        let e1 = moved(0, 1, stamp(1, "Mix", &[20, 10]));
        h.push(e1.clone());
        assert!(h.can_undo_for(1));
        assert!(!h.can_undo_for(2));

        assert_eq!(h.pop_if_matches(&stamp(1, "Mix", &[20, 10])), PopResult::Edit(e1));
        assert!(h.is_empty());

        let gone = Song { id: 10, path: "/music/ten.flac".into() };
        h.push(PlaylistEdit { change: Change::Remove(vec![(1, gone)]), after: stamp(1, "Mix", &[20]) });
        assert_eq!(h.pop_if_matches(&stamp(1, "Mix", &[20, 99])), PopResult::Changed);
        assert!(h.is_empty());
    }

    #[test]
    fn songs_without_an_id_are_told_apart_by_their_paths() {
        let holds = |paths: [&str; 2]| Stamp { playlist_id: 1, name: "Mix".into(), songs: paths.iter().map(|path| song(0, path)).collect() };
        let added = PlaylistEdit { change: Change::Insert(vec![(1, song(0, "/b.flac"))]), after: holds(["/a.flac", "/b.flac"]) };
        let mut h = History::new();
        h.push(added.clone());
        assert_eq!(h.pop_if_matches(&holds(["/b.flac", "/a.flac"])), PopResult::Changed);
        h.push(added.clone());
        assert_eq!(h.pop_if_matches(&holds(["/a.flac", "/c.flac"])), PopResult::Changed);
        h.push(added.clone());
        assert_eq!(h.pop_if_matches(&holds(["/a.flac", "/b.flac"])), PopResult::Edit(added));
    }

    #[test]
    fn undo_on_another_playlist_keeps_the_history() {
        let mut h = History::new();
        let edit = moved(0, 1, stamp(1, "Mix", &[20, 10]));
        h.push(edit.clone());
        assert_eq!(h.pop_if_matches(&stamp(2, "Other", &[30])), PopResult::Empty);
        assert_eq!(h.len(), 1);
        assert_eq!(h.pop_if_matches(&stamp(1, "Mix", &[20, 10])), PopResult::Edit(edit));
    }

    #[test]
    fn what_was_taken_back_is_made_again_until_a_new_edit() {
        let mut h = History::new();
        let before = stamp(1, "Mix", &[10, 20]);
        h.push_undone(moved(0, 1, before.clone()));
        assert!(h.can_redo_for(1) && !h.can_redo_for(2));
        assert_eq!(h.pop_undone_if_matches(&stamp(2, "Other", &[])), PopResult::Empty);
        assert_eq!(h.pop_undone_if_matches(&before), PopResult::Edit(moved(0, 1, before.clone())));
        h.push_undone(moved(0, 1, before.clone()));
        h.push_redone(moved(1, 0, before.clone()));
        assert!(h.can_redo_for(1), "an edit made again leaves the ones after it");
        h.push(moved(1, 0, before.clone()));
        assert_eq!(h.pop_undone_if_matches(&before), PopResult::Empty);
        h.push_undone(moved(0, 1, before));
        assert_eq!(h.pop_undone_if_matches(&stamp(1, "Mix", &[1])), PopResult::Changed);
        assert!(h.is_empty(), "neither side is trusted after a change elsewhere");
    }

    #[test]
    fn a_change_turned_twice_is_the_change() {
        let song = |id| Song { id, path: format!("/{id}") };
        for change in [
            Change::Move(vec![(0, 3), (5, 1)]),
            Change::Remove(vec![(1, song(1)), (4, song(2))]),
            Change::Insert(vec![(0, song(3))]),
            Change::Replace { from: vec![song(1), song(2)], to: vec![song(3)] },
            Change::Rename { from: "a".into(), to: "b".into() },
        ] {
            assert_ne!(change.turned(), change);
            assert_eq!(change.turned().turned(), change);
        }
        assert_eq!(Change::Move(vec![(0, 3), (5, 1)]).turned(), Change::Move(vec![(1, 5), (3, 0)]));
    }

    #[test]
    fn depth_cap_evicts_oldest() {
        let mut h = History::new();
        let renamed = |i: usize| PlaylistEdit { change: Change::Rename { from: format!("old-{i}"), to: format!("new-{i}") }, after: stamp(1, &format!("new-{i}"), &[]) };
        for i in 0..(DEPTH + 5) {
            h.push(renamed(i));
        }
        assert_eq!(h.len(), DEPTH);
        let newest = DEPTH + 4;
        assert_eq!(h.pop_if_matches(&stamp(1, &format!("new-{newest}"), &[])), PopResult::Edit(renamed(newest)));
    }
}
