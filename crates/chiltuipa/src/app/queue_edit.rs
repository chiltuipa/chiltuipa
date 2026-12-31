//! Edits of the queue page: move a row up or down, take it out, play it
//! next, undo the last edit. All of it goes through the facade's keyed row
//! actions (`move`, `remove`) and its own undo, so what the facade keeps
//! (stop-after, history, a second window on the same queue) stays its own.
//!
//! Invariants: only rows after the playing one move or go (the playing row
//! and history stay put); the keys are taken only when the facade's keymap
//! has no use for them (`n`, `J` and `K` are next track and volume there),
//! so no playback key stops working on this page; the keys of surviving rows
//! do not change when another row moves or goes, so an edit is remembered by
//! keys; after an edit the cursor stands on the row that was edited, or on
//! the row that took its place, so a screen reader reads where the user is.
//! The facade remembers no undo for a single row, so a short stack is kept
//! here, each edit with the queue as it left it: an edit is taken back only
//! while the queue is still that, so a replaced or other queue is never
//! touched. Every refused key says why on the notice line.

use super::{App, Item, Rows};
use chilpa_api::TrackRow;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// How many edits can be taken back.
const DEPTH: usize = 50;

/// One edit to take back: where the row stood, as the keys of its neighbours.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Edit {
    /// The row's key; empty once the row was removed.
    key: String,
    /// The key the removed row had; empty for a move.
    gone: String,
    /// The song, to put a removed row back.
    song: TrackRow,
    prev: Option<String>,
    next: Option<String>,
    /// The queue as the edit left it: the buffer, then the keys of its rows.
    after: Vec<String>,
}

impl Edit {
    /// A removed row came back under a new key: older edits follow it.
    fn rename(&mut self, old: &str, new: &str) {
        let swap = |k: &mut String| if k == old { *k = new.to_string() };
        swap(&mut self.key);
        swap(&mut self.gone);
        self.after.iter_mut().for_each(swap);
        for k in self.prev.iter_mut().chain(self.next.iter_mut()) {
            swap(k);
        }
    }
}

/// How long the window waits for the answer to a queue edit before it says so and goes on.
const HOLD: std::time::Duration = std::time::Duration::from_secs(10);

/// A queue edit that went to a player and has no answer yet.
pub(crate) struct Held {
    key: String,
    fallback: usize,
    /// The notice when it is done.
    said: String,
    /// What to remember for the undo; none for an undo.
    edit: Option<Edit>,
    /// An undo of a removal: the keys before, and the key the row had.
    put_back: Option<(Vec<String>, String)>,
    /// The player's refusals counted when it was sent.
    failed: usize,
    since: std::time::Instant,
}

/// What the keys of the queue page ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ask {
    Up,
    Down,
    Remove,
    Next,
    Undo,
    Save,
}

/// The keys of the queue page that the keymap leaves free: Alt+Up and
/// Alt+Down move, `d` or Delete removes, `t` plays next, `u` undoes,
/// `W` saves the queue as a playlist.
pub(super) fn asked(event: &KeyEvent) -> Option<Ask> {
    let alt = event.modifiers == KeyModifiers::ALT;
    let none = event.modifiers.is_empty();
    let letter = !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match event.code {
        KeyCode::Up if alt => Some(Ask::Up),
        KeyCode::Down if alt => Some(Ask::Down),
        KeyCode::Delete | KeyCode::Char('d') if none => Some(Ask::Remove),
        KeyCode::Char('t') if none => Some(Ask::Next),
        KeyCode::Char('u') if none => Some(Ask::Undo),
        KeyCode::Char('W') if letter => Some(Ask::Save),
        _ => None,
    }
}

/// The place of `key` among the track rows, and the keys around it that are
/// in the same section (no heading between).
fn around(items: &[Item], at: usize) -> (Option<String>, Option<String>) {
    let key = |i: usize| match items.get(i) {
        Some(Item::Track { key, .. }) if !key.is_empty() => Some(key.clone()),
        _ => None,
    };
    (at.checked_sub(1).and_then(key), key(at + 1))
}

impl App {
    /// Handles a key of the queue page that the facade's keymap left alone
    /// (it is asked first, so next, volume and the rest keep working here);
    /// true when it was one of these.
    pub(super) fn queue_edit_key(&mut self, event: &KeyEvent) -> bool {
        if self.queue.is_none() || self.menu.is_some() || self.sheet.is_some() {
            return false;
        }
        let Some(ask) = asked(event) else { return false };
        if self.queue_held.is_some() {
            self.notice = self.api.t("The player is still changing the queue");
            return true;
        }
        self.notice.clear();
        if matches!(ask, Ask::Up | Ask::Down | Ask::Remove | Ask::Next) && self.marked_count() > 0 {
            self.notice = self.marks_of_queue();
            return true;
        }
        self.read_queue();
        // The undo needs the song itself, also far down a long queue.
        self.remote_queue_follow();
        match ask {
            Ask::Up => self.queue_step(true),
            Ask::Down => self.queue_step(false),
            Ask::Remove => self.queue_remove(),
            Ask::Next => self.queue_play_next(),
            Ask::Undo => self.queue_undo(),
            Ask::Save => self.queue_save(),
        }
        true
    }

    /// The keys of the track rows on the page, in order.
    fn queue_keys(&self) -> Vec<String> {
        self.queue_items().iter().filter_map(|i| match i { Item::Track { key, .. } => Some(key.clone()), _ => None }).collect()
    }

    /// A queue edit that went to a player waits for its answer: the window goes on, and `queue_held_tick`
    /// finishes the edit when the answer is in (said, remembered, the page read again). False when the window
    /// plays itself and the edit is already done.
    fn hold_edit(&mut self, key: &str, fallback: usize, said: &str, edit: Option<Edit>, put_back: Option<(Vec<String>, String)>) -> bool {
        let super::Playback::Remote(r) = &self.playback else { return false };
        self.queue_held = Some(Held { key: key.to_string(), fallback, said: said.to_string(), edit, put_back, failed: r.failed, since: std::time::Instant::now() });
        true
    }

    /// Finishes a queue edit whose answer has come, at a tick. True when the page or the notice changed.
    pub(super) fn queue_held_tick(&mut self) -> bool {
        let Some(held) = &self.queue_held else { return false };
        let super::Playback::Remote(r) = &self.playback else {
            self.queue_held = None;
            return false;
        };
        let lost = matches!(r.player.state(), crate::player::client::State::Lost(_));
        // Read before the sentences: an answer that is in by now has its sentence in too.
        let waiting = r.player.waiting() > 0;
        if waiting && !lost && held.since.elapsed() < HOLD {
            return false;
        }
        let since = held.failed;
        self.player_said();
        let super::Playback::Remote(r) = &self.playback else { return false };
        let failed = r.failed > since;
        let Some(held) = self.queue_held.take() else { return false };
        if lost {
            // The window says that the player has stopped.
            return true;
        }
        self.read_queue();
        if waiting {
            // No answer yet is no failure: the queue changes when it comes, and the page follows it.
            self.queue_reread(&held.key, held.fallback);
            self.notice = self.api.t("The player has not answered yet");
            return true;
        }
        if failed {
            self.queue_reread(&held.key, held.fallback);
            if self.notice.is_empty() {
                self.notice = self.api.t("The queue could not be changed");
            }
            return true;
        }
        let mut key = held.key.clone();
        if let Some((before, gone)) = &held.put_back {
            let added = self.queue_items().iter().find_map(|i| match i { Item::Track { key, .. } if !before.contains(key) => Some(key.clone()), _ => None });
            let Some(added) = added else {
                self.queue_edits.clear();
                self.notice = self.api.t("The queue could not be changed");
                return true;
            };
            // The row has a new key now; older edits know it by the old one.
            for older in &mut self.queue_edits {
                older.rename(gone, &added);
            }
            key = added;
        }
        self.notice = held.said;
        self.queue_reread(&key, held.fallback);
        if let Some(edit) = held.edit {
            self.remember(edit);
        }
        true
    }

    fn queue_items(&self)
 -> &[Item] {
        match self.queue.as_ref().map(|page| &page.rows) {
            Some(Rows::Mixed(items)) => items,
            _ => &[],
        }
    }

    /// The queue as an edit leaves it: the buffer and the keys of its rows,
    /// in order. An edit can be taken back only while this is unchanged, so a
    /// replaced queue, another buffer or another tab never gets an old edit.
    fn queue_stamp(&self) -> Vec<String> {
        let mut stamp = vec![self.api.listen_selected().to_string()];
        stamp.extend(self.queue_items().iter().filter_map(|i| match i {
            Item::Track { key, .. } => Some(key.clone()),
            _ => None,
        }));
        stamp
    }

    /// The row under the cursor that may be edited: its position, key and
    /// song. Says why when there is none or it stays where it is.
    fn queue_row(&mut self) -> Option<(usize, String, TrackRow)> {
        let at = self.queue.as_ref()?.cursor;
        if !self.queue_items().iter().any(|i| matches!(i, Item::Track { .. })) {
            self.notice = self.api.t("The queue is empty");
            return None;
        }
        let row = match self.queue_items().get(at) {
            Some(Item::Track { row, key }) if !key.is_empty() => Some((at, key.clone(), row.clone())),
            _ => None,
        };
        if row.is_none() {
            self.notice = self.api.t("Select a song to edit the queue");
        } else if !self.is_up_next(at) {
            let up = self.api.t("Up next");
            let any = self.queue_items().iter().any(|i| matches!(i, Item::Heading(text) if *text == up));
            self.notice = if any { self.api.t("The playing song and history stay where they are") } else { self.api.t("Play a song to edit what comes next") };
            return None;
        }
        row
    }

    /// Whether the row at `at` is in the section of what comes up next: the
    /// last heading above it is the facade's "Up next".
    fn is_up_next(&self, at: usize) -> bool {
        let up = self.api.t("Up next");
        let items = self.queue_items();
        items[..=at.min(items.len().saturating_sub(1))].iter().rev().find_map(|item| match item {
            Item::Heading(text) => Some(*text == up),
            _ => None,
        }).unwrap_or(false)
    }

    /// Reads the queue again and puts the cursor on `key`, or at `fallback`.
    fn queue_reread(&mut self, key: &str, fallback: usize) {
        self.read_queue();
        let at = self.queue_items().iter().position(|item| matches!(item, Item::Track { key: k, .. } if k == key));
        if let Some(page) = self.queue.as_mut() {
            page.cursor = at.unwrap_or(fallback.min(page.rows.len().saturating_sub(1)));
            page.settle(1);
        }
    }

    /// Remembers an edit that was just made, with the queue as it now stands.
    fn remember(&mut self, mut edit: Edit) {
        edit.after = self.queue_stamp();
        self.queue_edits.push(edit);
        if self.queue_edits.len() > DEPTH {
            self.queue_edits.remove(0);
        }
    }

    fn queue_step(&mut self, up: bool) {
        let Some((at, key, song)) = self.queue_row() else { return };
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        let target = to.filter(|&to| self.is_up_next(to) && self.queue_items().len() > to);
        let Some(Item::Track { key: target, .. }) = target.and_then(|to| self.queue_items().get(to)).cloned() else {
            self.notice = if up { self.api.t("Already the next song") } else { self.api.t("Already the last song") };
            return;
        };
        let (prev, next) = around(self.queue_items(), at);
        if self.queue_act(&key, "move", &target) {
            let said = if up { self.api.t("Move up") } else { self.api.t("Move down") };
            let edit = Edit { key: key.clone(), gone: String::new(), song, prev, next, after: Vec::new() };
            if self.hold_edit(&key, at, &said, Some(edit.clone()), None) {
                return;
            }
            self.notice = said;
            self.queue_reread(&key, at);
            self.remember(edit);
        } else {
            self.queue_reread(&key, at);
            self.notice = self.api.t("The queue could not be changed");
        }
    }

    fn queue_remove(&mut self) {
        let Some((at, key, song)) = self.queue_row() else { return };
        let (prev, next) = around(self.queue_items(), at);
        if self.queue_act(&key, "remove", "") {
            let said = self.api.t("Remove from queue");
            let edit = Edit { key: String::new(), gone: key, song, prev, next, after: Vec::new() };
            if self.hold_edit("", at, &said, Some(edit.clone()), None) {
                return;
            }
            self.notice = said;
            self.queue_reread("", at);
            self.remember(edit);
        } else {
            self.queue_reread("", at);
            self.notice = self.api.t("The queue could not be changed");
        }
    }

    /// The row goes to the place right after the playing one.
    fn queue_play_next(&mut self) {
        let Some((at, key, song)) = self.queue_row() else { return };
        let items = self.queue_items();
        let first = (0..items.len()).find(|&i| self.is_up_next(i) && matches!(&items[i], Item::Track { .. }));
        let Some(first) = first.filter(|&first| first < at) else {
            self.notice = self.api.t("Already the next song");
            return;
        };
        let Some(Item::Track { key: target, .. }) = items.get(first).cloned() else { return };
        let (prev, next) = around(items, at);
        if self.queue_act(&key, "move", &target) {
            let said = self.api.t("Play next");
            let edit = Edit { key: key.clone(), gone: String::new(), song, prev, next, after: Vec::new() };
            if self.hold_edit(&key, first, &said, Some(edit.clone()), None) {
                return;
            }
            self.notice = said;
            self.queue_reread(&key, first);
            self.remember(edit);
        } else {
            self.queue_reread(&key, first);
            self.notice = self.api.t("The queue could not be changed");
        }
    }

    /// Takes back the last edit made on this queue, and only if the queue is
    /// still as that edit left it. The facade's own undo (clear, replace) is
    /// not reached from here: it stops playback.
    fn queue_undo(&mut self) {
        let Some(edit) = self.queue_edits.pop() else {
            self.notice = self.api.t("Nothing to undo");
            return;
        };
        self.read_queue();
        if self.queue_stamp() != edit.after {
            self.queue_edits.clear();
            self.notice = self.api.t("The queue has changed, nothing to undo");
            return;
        }
        let key = self.undo_one(&edit);
        if self.queue_held.is_some() {
            return;
        }
        self.notice = self.api.t("Undo queue edit");
        self.queue_reread(&key, 0);
    }

    /// Opens the playlist picker with the library tracks of the open queue, in order.
    fn queue_save(&mut self) {
        let (ids, left_out) = self.remote_queue_ids().unwrap_or_else(|| {
            let mut all: Vec<i64> = self.queue_items().iter().filter_map(|item| match item { Item::Track { row, .. } => Some(row.id), _ => None }).collect();
            let songs = all.len();
            all.retain(|id| *id > 0);
            let left_out = songs - all.len();
            (all, left_out)
        });
        if ids.is_empty() && left_out == 0 {
            self.notice = self.api.t("The queue is empty");
            return;
        }
        if ids.is_empty() {
            self.notice = self.api.t("Only tracks in the library can be added to a playlist");
            return;
        }
        self.pick_playlist_for(ids, "");
        if left_out > 0 {
            self.notice = self.api.tf("{} song is not in the library and is left out", "{} songs are not in the library and are left out", left_out as i64, &[&left_out.to_string()]);
        }
    }

    /// Puts the row back between the keys it stood between; gives its key.
    fn undo_one(&mut self, edit: &Edit) -> String {
        if edit.key.is_empty() && self.is_remote() {
            // The player puts it back right after its old neighbour, in one command: no second step to wait for.
            let before = self.queue_keys();
            let said = self.api.t("Undo queue edit");
            if self.queue_put_back(&edit.song, edit.prev.as_deref()) {
                self.hold_edit("", 0, &said, None, Some((before, edit.gone.clone())));
            } else {
                self.queue_edits.clear();
                self.notice = self.api.t("The queue could not be changed");
            }
            return String::new();
        }
        let key = if edit.key.is_empty() {
            let before: Vec<String> = self.queue_items().iter().filter_map(|i| match i { Item::Track { key, .. } => Some(key.clone()), _ => None }).collect();
            self.queue_put_back(&edit.song, None);
            self.read_queue();
            let added = self.queue_items().iter().find_map(|i| match i { Item::Track { key, .. } if !before.contains(key) => Some(key.clone()), _ => None });
            let Some(added) = added else {
                self.queue_edits.clear();
                return String::new();
            };
            // The row has a new key now; older edits know it by the old one.
            for older in &mut self.queue_edits {
                older.rename(&edit.gone, &added);
            }
            added
        } else {
            edit.key.clone()
        };
        let place = |app: &App, k: &str| app.queue_items().iter().position(|i| matches!(i, Item::Track { key, .. } if key == k));
        let (me, prev) = (place(self, &key), edit.prev.as_deref().and_then(|k| place(self, k)));
        // Before its old neighbour above: take that one's place, and land
        // after it; otherwise land before the one that followed.
        let target = match (me, prev) {
            (Some(me), Some(prev)) if me < prev => edit.prev.clone(),
            _ => edit.next.clone(),
        };
        if let Some(target) = target.filter(|t| *t != key) {
            if self.queue_act(&key, "move", &target) {
                let said = self.api.t("Undo queue edit");
                self.hold_edit(&key, 0, &said, None, None);
            }
        }
        key
    }
}


impl App {
    /// How many songs the open queue holds and how long they last, as the
    /// facade words it ("12 songs 1 hr 3 min"); empty until it has read the
    /// rows once.
    pub fn queue_total(&self) -> String {
        if let Some(total) = self.remote_total() {
            return total;
        }
        let footer: serde_json::Value = serde_json::from_str(&self.api.listen_footer()).unwrap_or_default();
        footer["summary"].as_str().unwrap_or_default().to_string()
    }
}

impl App {
    /// The title of the track at `at` of the queue page; empty for a heading.
    pub fn item_of_queue(&self, at: usize) -> Option<String> {
        match self.queue_items().get(at) {
            Some(Item::Track { row, .. }) => Some(row.title.clone()),
            _ => None,
        }
    }

    /// The title under the cursor of the queue page.
    pub fn queue_cursor_title(&self) -> String {
        self.queue.as_ref().and_then(|page| self.item_of_queue(page.cursor)).unwrap_or_default()
    }
}
