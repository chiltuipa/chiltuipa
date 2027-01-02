//! Turning what an engine reports into the smallest sensible changes.
//!
//! In the player process the engine (Chilpa's facade) is the truth about queue and playback: it
//! moves on to the next track, shuffles and drops entries by itself. So the player does not apply
//! a command to the [`State`] first; it asks the engine, looks at the result ([`Observed`]) and
//! lets [`State::observe`] say what changed, as [`Event`]s with the next `seq`.
//!
//! What "smallest" means here:
//!
//! - An entry that stays keeps its [`ItemId`], also when the queue is moved, shuffled or holds
//!   the same track several times. Entries are told apart by the track and the engine's own key
//!   where it has a stable one; without keys, equal entries are paired in order, and an entry
//!   that is still at the same place is always paired with itself.
//! - Removals come first, then moves (only the entries outside a longest run that already stands
//!   in the right order), then insertions, so a mirror never sees an id before it is there.
//! - An ordinary advance to the next track is a `QueueCurrent`, a `NowPlaying` and the
//!   `Transport` anchor again, never a new queue.
//! - The position is an anchor: while playing it is expected to move at the rate, so ordinary
//!   playing gives no change. A difference of more than [`POSITION_JUMP_MS`] against the
//!   expected place (a seek, a stall) does. The time comes in as an argument; no clock is read.
//!
//! Every change is applied to the model with the same function a mirror uses, so the model and
//! a mirror fed the changes cannot differ. Values past the limits of the protocol are cut to
//! them first, so no change here is refused by a mirror.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use crate::mirror::apply_change;
use crate::state::{
    piece_len, server_state_weight, setup_choice_weight, Change, Event, ItemId, Mode, NowPlaying, QueueItem, Repeat, ServerSetup,
    ServerState, Sound, State, Transport, MAX_ENQUEUE, MAX_POSITION_MS, MAX_QUEUE, MAX_RATE_MILLI, MAX_SERVER_STATES,
    MAX_SERVER_STATES_WEIGHT, MAX_SERVER_STATE_TEXT, MAX_SETUP_CHOICES, MAX_SETUP_CHOICES_WEIGHT, MAX_TEXT,
};

/// How far the position may be from the expected place before it is a change (milliseconds).
pub const POSITION_JUMP_MS: u64 = 1000;

/// One queue entry as the engine reports it: the library's id of the track and, where the engine
/// has one, a key that stays with the entry for as long as it is in the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObservedItem {
    pub track: u64,
    pub key: Option<u64>,
}

/// The text of what plays (the same shape as the text of an entry that is not a library track).
pub use crate::state::ItemText as ObservedText;

/// Everything about the engine that a window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    pub queue: Vec<ObservedItem>,
    /// The index of the current entry in `queue`.
    pub current: Option<usize>,
    pub mode: Mode,
    pub position_ms: u64,
    /// Speed in thousandths (1000 = normal).
    pub rate_milli: u32,
    /// Percent, 0 to 100.
    pub volume: u8,
    pub shuffle: bool,
    pub stop_after: bool,
    pub repeat: Repeat,
    pub now_playing: Option<ObservedText>,
    /// The text of the queue's entries that are not library tracks (numbers from [`crate::state::INTERNED_FROM`] up), by
    /// track number. It is only read for an entry that is new in the queue.
    pub texts: HashMap<u64, ObservedText>,
    /// The sound and its output; texts are cut to the limit like the others.
    pub sound: Sound,
    /// Active music-server setup view on the player.
    pub server_setup: ServerSetup,
    /// Per-server runtime sync and auth states on the player.
    pub servers: Vec<ServerState>,
}

/// What [`State::observe_or_whole`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    pub events: Vec<Event>,
    /// The change was too large to send as events (a shuffled queue, thousands of changes): the model
    /// already holds it, `events` must not be sent, and every window gets a fresh snapshot instead.
    pub whole: bool,
}

/// More than this many entries moved, or events in one observation, is sent as a snapshot.
pub const MANY: usize = 200;

impl State {
    /// Compares the engine's state with the model and returns the changes that make the model
    /// equal to it (the model is updated, `seq` goes up by one for each). `now` is the time of
    /// the observation; the position anchor is judged against it.
    pub fn observe(&mut self, o: &Observed, now: Instant) -> Vec<Event> {
        self.observe_inner(o, now, usize::MAX).events
    }

    /// [`State::observe`], except that a change of more than `many` entries that stay but have to move
    /// (a shuffle: one `QueueMove` each, each applied to the whole queue, is 10,000 messages and
    /// quadratic work), or of more than `many` events, is put into the model in one step (`seq` up by one)
    /// and reported as `whole`.
    pub fn observe_or_whole(&mut self, o: &Observed, now: Instant, many: usize) -> Changes {
        self.observe_inner(o, now, many)
    }

    fn observe_inner(&mut self, o: &Observed, now: Instant, many: usize) -> Changes {
        let mut out = Vec::new();
        let queue = &o.queue[..o.queue.len().min(MAX_QUEUE)];
        // Every command and every poll comes by here twice or more, nearly always with the queue as it was. The maps
        // below cost with every entry of it, so they are only made when an entry came, went or moved.
        let mut whole = false;
        let current = if self.unmoved(queue) {
            o.current.and_then(|i| self.model.queue.get(i)).map(|m| m.id)
        } else {
            let (ids, all) = self.observe_queue(o, queue, many, &mut out);
            whole = all;
            o.current.and_then(|i| ids.get(i)).copied()
        };

        // 4. Current and what plays.
        let current_changed = self.model.current != current;
        if current_changed {
            self.push(Change::QueueCurrent { id: current }, &mut out);
        }
        let np = match (current, &o.now_playing) {
            (Some(item), Some(t)) => Some(NowPlaying {
                item,
                title: cut(&t.title),
                artist: cut(&t.artist),
                album: cut(&t.album),
                duration_ms: t.duration_ms.min(MAX_POSITION_MS),
            }),
            _ => None,
        };
        if self.model.now_playing != np {
            self.push(Change::NowPlaying(np), &mut out);
        }

        // 5. The transport anchor.
        let t = Transport {
            mode: o.mode,
            position_ms: o.position_ms.min(MAX_POSITION_MS),
            rate_milli: if o.rate_milli == 0 { 1000 } else { o.rate_milli.min(MAX_RATE_MILLI) },
        };
        let have = self.model.transport;
        let expected = match (have.mode, self.anchor_at) {
            (Mode::Playing, Some(at)) => {
                let ms = now.saturating_duration_since(at).as_millis().min(u128::from(MAX_POSITION_MS));
                have.position_ms.saturating_add(u64::try_from(ms).unwrap_or(0).saturating_mul(u64::from(have.rate_milli)) / 1000)
            }
            _ => have.position_ms,
        };
        let jump = t.position_ms.abs_diff(expected) > POSITION_JUMP_MS;
        if current_changed || have.mode != t.mode || have.rate_milli != t.rate_milli || jump {
            self.push(Change::Transport(t), &mut out);
            self.anchor_at = Some(now);
        }

        // 6. Volume.
        let volume = o.volume.min(100);
        if self.model.volume != volume {
            self.push(Change::Volume(volume), &mut out);
        }

        // 7. Shuffle, stop-after, and repeat.
        if self.model.shuffle != o.shuffle {
            self.push(Change::Shuffle(o.shuffle), &mut out);
        }
        if self.model.stop_after != o.stop_after {
            self.push(Change::StopAfter(o.stop_after), &mut out);
        }
        if self.model.repeat != o.repeat {
            self.push(Change::Repeat(o.repeat), &mut out);
        }

        // 8. Sound.
        let sound = cut_sound(&o.sound);
        if self.model.sound != sound {
            self.push(Change::Sound(sound), &mut out);
        }

        // 9. Server setup.
        let setup = cut_server_setup(&o.server_setup);
        if self.model.server_setup != setup {
            self.push(Change::ServerSetup(setup), &mut out);
        }

        // 10. Music-server runtime states.
        let servers = cut_servers(&o.servers);
        if self.model.servers != servers {
            self.push(Change::Servers(servers), &mut out);
        }
        whole |= out.len() > many;
        Changes { events: out, whole }
    }

    /// Steps 1 to 3: makes the model's queue equal to `queue`. Returns the ids in the new order, and whether the
    /// change was put into the model in one step (see [`State::observe_or_whole`]).
    fn observe_queue(&mut self, o: &Observed, queue: &[ObservedItem], many: usize, out: &mut Vec<Event>) -> (Vec<ItemId>, bool) {
        let mut whole = false;
        let targets = self.pair(queue);
        let fresh: HashSet<ItemId> = targets.iter().filter(|(_, new)| *new).map(|(id, _)| *id).collect();
        let ids: Vec<ItemId> = targets.iter().map(|(id, _)| *id).collect();
        let kept: HashSet<ItemId> = ids.iter().copied().filter(|id| !fresh.contains(id)).collect();

        let gone: Vec<ItemId> = self.model.queue.iter().map(|q| q.id).filter(|id| !kept.contains(id)).collect();
        let order: Vec<ItemId> = ids.iter().copied().filter(|id| kept.contains(id)).collect();
        // How many of the entries that stay have to move: all but a longest run that is in order already.
        let place: HashMap<ItemId, usize> = self.model.queue.iter().enumerate().map(|(i, q)| (q.id, i)).collect();
        let at: Vec<usize> = order.iter().filter_map(|id| place.get(id).copied()).collect();
        let stays = longest_increasing(&at);
        let moves = stays.iter().filter(|s| !**s).count();
        for id in &gone {
            self.keys.remove(id);
        }
        if moves > many {
            // The whole queue in its new order, in one step.
            whole = true;
            let old: HashMap<ItemId, QueueItem> = self.model.queue.iter().map(|q| (q.id, q.clone())).collect();
            let items: Vec<QueueItem> = ids.iter().enumerate().map(|(i, id)| match old.get(id).filter(|_| !fresh.contains(id)) {
                Some(q) => q.clone(),
                None => QueueItem { id: *id, track: queue[i].track, text: o.texts.get(&queue[i].track).map(cut_text) },
            }).collect();
            self.model.queue = std::sync::Arc::new(items);
            if self.model.current.is_some_and(|c| !kept.contains(&c)) {
                self.model.current = None;
            }
            self.model.seq += 1;
        } else {
            // 1. Removals.
            for part in gone.chunks(MAX_ENQUEUE) {
                self.push(Change::QueueRemove { ids: part.to_vec() }, out);
            }
            // 2. Moves of the entries that stay.
            self.reorder(&order, &stays, out);

            // 3. Insertions, each run of new entries after the entry before it.
            let mut p = 0;
            while p < ids.len() {
            if !fresh.contains(&ids[p]) {
                p += 1;
                continue;
            }
            let mut after = p.checked_sub(1).map(|k| ids[k]);
            let mut end = p;
            while end < ids.len() && fresh.contains(&ids[end]) {
                end += 1;
            }
            // A piece ends at a count or at a weight (long texts): one frame must hold it.
            let run: Vec<QueueItem> = (p..end)
                .map(|k| QueueItem { id: ids[k], track: queue[k].track, text: o.texts.get(&queue[k].track).map(cut_text) })
                .collect();
            let mut from = 0;
            while from < run.len() {
                let n = piece_len(&run[from..], MAX_ENQUEUE);
                let items = run[from..from + n].to_vec();
                let last = items.last().map(|i| i.id);
                self.push(Change::QueueInsert { after, items }, out);
                after = last;
                from += n;
            }
                p = end;
            }
        }
        (ids, whole)
    }

    /// Whether every entry is still at its place with its key (or, with no key, its track). No maps needed.
    fn unmoved(&self, queue: &[ObservedItem]) -> bool {
        queue.len() == self.model.queue.len()
            && queue.iter().zip(self.model.queue.iter()).all(|(it, m)| match (it.key, self.keys.get(&m.id)) {
                (Some(a), Some(b)) => a == *b && it.track == m.track,
                (None, None) => it.track == m.track,
                _ => false,
            })
    }

    /// Applies one change to the model and records it with the next `seq`.
    fn push(&mut self, change: Change, out: &mut Vec<Event>) {
        // A change made here is valid by construction; if one were not, it is left out and the
        // next observation puts it right, so the model is still what the events say.
        if apply_change(&mut self.model, &change).is_ok() {
            self.model.seq += 1;
            out.push(Event { seq: self.model.seq, change });
        }
    }

    /// Pairs each observed entry with the id of an entry of the model, or a new id. Returns the
    /// id for every observed entry and whether it is new.
    ///
    /// An entry with an engine key is paired by that key alone, wherever it stands: the key is
    /// what the engine says is the same entry, so two entries of one track are never mixed up
    /// (queue `[A1, A2, B]`, `A1` removed: `A2` keeps its id). A key that shows twice in one
    /// observation is used once; the second entry is new and gets no key. Only entries without
    /// a key are paired by track: one still at its place is its own, the rest take the first
    /// free keyless entry of the same track in order. That second way cannot tell twins apart
    /// (removing the first of two equal tracks leaves the first one's id on the survivor, and
    /// the last is dropped), which is why an engine should give keys.
    fn pair(&mut self, queue: &[ObservedItem]) -> Vec<(ItemId, bool)> {
        let mut assigned: Vec<Option<ItemId>> = vec![None; queue.len()];
        let mut used: HashSet<ItemId> = HashSet::new();
        // Keyed entries of the model, by key (the first one if a key was ever doubled).
        let mut by_key: HashMap<u64, (ItemId, u64)> = HashMap::new();
        for m in self.model.queue.iter() {
            if let Some(k) = self.keys.get(&m.id) {
                by_key.entry(*k).or_insert((m.id, m.track));
            }
        }
        // An observed entry counts as keyless if it has no key or if its key came earlier in this
        // observation (a fault of the engine; the entry is then paired like one without a key).
        let mut seen: HashSet<u64> = HashSet::new();
        let mut keyless: Vec<bool> = Vec::with_capacity(queue.len());
        for (i, it) in queue.iter().enumerate() {
            let first = it.key.is_some_and(|k| seen.insert(k));
            keyless.push(!first);
            if let (true, Some(k)) = (first, it.key) {
                // A key that now stands for another track is not the same entry.
                if let Some((id, _)) = by_key.remove(&k).filter(|(_, track)| *track == it.track) {
                    assigned[i] = Some(id);
                    used.insert(id);
                }
            }
        }
        // Without a key: an entry still at its place is its own.
        for (i, it) in queue.iter().enumerate() {
            if !keyless[i] || assigned[i].is_some() {
                continue;
            }
            if let Some(m) = self.model.queue.get(i) {
                if !self.keys.contains_key(&m.id) && !used.contains(&m.id) && m.track == it.track {
                    assigned[i] = Some(m.id);
                    used.insert(m.id);
                }
            }
        }
        // The others take the first free keyless entry of the same track.
        let mut pool: HashMap<u64, VecDeque<ItemId>> = HashMap::new();
        for m in self.model.queue.iter() {
            if !used.contains(&m.id) && !self.keys.contains_key(&m.id) {
                pool.entry(m.track).or_default().push_back(m.id);
            }
        }
        let mut out = Vec::with_capacity(queue.len());
        for (i, it) in queue.iter().enumerate() {
            let hit = match assigned[i] {
                Some(id) => Some(id),
                None if keyless[i] => pool.get_mut(&it.track).and_then(VecDeque::pop_front),
                None => None,
            };
            match hit {
                Some(id) => out.push((id, false)),
                None => {
                    let id = ItemId(self.next_id);
                    self.next_id += 1;
                    if let (false, Some(k)) = (keyless[i], it.key) {
                        self.keys.insert(id, k);
                    }
                    out.push((id, true));
                }
            }
        }
        out
    }

    /// Moves entries until the model's queue, which holds exactly `order`'s ids, is in that order.
    fn reorder(&mut self, order: &[ItemId], stays: &[bool], out: &mut Vec<Event>) {
        for (j, id) in order.iter().enumerate() {
            if !stays[j] {
                let after = j.checked_sub(1).map(|k| order[k]);
                self.push(Change::QueueMove { id: *id, after }, out);
            }
        }
        // Whatever the run did not settle (it settles everything, this is the proof by effect).
        for j in 0..order.len() {
            if self.model.queue.get(j).map(|q| q.id) != Some(order[j]) {
                let after = j.checked_sub(1).map(|k| order[k]);
                self.push(Change::QueueMove { id: order[j], after }, out);
            }
        }
    }
}

/// Which elements of `seq` are in one longest strictly increasing run.
fn longest_increasing(seq: &[usize]) -> Vec<bool> {
    let mut tails: Vec<usize> = Vec::new(); // index into seq of the smallest tail of each length
    let mut prev: Vec<Option<usize>> = vec![None; seq.len()];
    for (i, v) in seq.iter().enumerate() {
        let pos = tails.partition_point(|t| seq[*t] < *v);
        prev[i] = pos.checked_sub(1).map(|k| tails[k]);
        if pos == tails.len() {
            tails.push(i);
        } else {
            tails[pos] = i;
        }
    }
    let mut keep = vec![false; seq.len()];
    let mut at = tails.last().copied();
    while let Some(i) = at {
        keep[i] = true;
        at = prev[i];
    }
    keep
}

fn cut_sound(s: &Sound) -> Sound {
    Sound {
        muted: s.muted,
        locked: cut(&s.locked),
        source: cut(&s.source),
        output: cut(&s.output),
        route: cut(&s.route),
        status: cut(&s.status),
        summary: cut(&s.summary),
        processing: cut(&s.processing),
        trouble: cut(&s.trouble),
        output_id: cut(&s.output_id),
        live: s.live,
        station: cut(&s.station).into(),
        station_name: cut(&s.station_name).into(),
        station_public: s.station_public,
        station_title: cut(&s.station_title).into(),
        station_said: cut(&s.station_said).into(),
        cast: Box::new(cut_cast(&s.cast)),
        dj: Box::new(cut_dj(&s.dj)),
    }
}

fn cut_dj(d: &crate::state::DjState) -> crate::state::DjState {
    let cut = |s: &str| cut_to(s, crate::state::MAX_DJ_TEXT);
    crate::state::DjState { on: d.on, preparing: d.preparing, title: cut(&d.title), artist: cut(&d.artist), how: cut(&d.how), why: cut(&d.why), at_ms: d.at_ms }
}

fn cut_cast(c: &crate::state::CastState) -> crate::state::CastState {
    let mut left = crate::message::MAX_CAST_SPEAKERS;
    let mut groups = Vec::with_capacity(c.groups.len().min(crate::message::MAX_CAST_GROUPS));
    for g in c.groups.iter().take(crate::message::MAX_CAST_GROUPS) {
        let take = g.speakers.len().min(left);
        left -= take;
        groups.push(crate::state::CastGroup {
            label: cut(&g.label),
            caveat: cut(&g.caveat),
            speakers: g.speakers[..take]
                .iter()
                .map(|sp| crate::state::CastSpeaker {
                    protocol: cut(&sp.protocol),
                    id: cut(&sp.id),
                    name: cut(&sp.name),
                    detail: cut(&sp.detail),
                })
                .collect(),
        });
    }
    crate::state::CastState {
        active: c.active,
        searching: c.searching,
        offline: c.offline,
        name: cut(&c.name),
        protocol: cut(&c.protocol),
        state: cut(&c.state),
        error: cut(&c.error),
        chosen_id: cut(&c.chosen_id),
        groups,
    }
}

fn cut_server_setup(s: &ServerSetup) -> ServerSetup {
    let mut choices = Vec::new();
    let mut weight = 0usize;
    for (a, b, c) in &s.choices {
        if choices.len() >= MAX_SETUP_CHOICES {
            break;
        }
        // Leave out a choice whose id exceeds the limit instead of cutting the id.
        if a.len() > MAX_TEXT {
            continue;
        }
        let b = cut(b);
        let c = cut(c);
        let w = setup_choice_weight(a, &b, &c);
        if weight + w > MAX_SETUP_CHOICES_WEIGHT {
            break;
        }
        weight += w;
        choices.push((a.clone(), b, c));
    }
    ServerSetup {
        step: cut(&s.step),
        error: cut(&s.error),
        busy: s.busy,
        product: cut(&s.product),
        code: cut(&s.code),
        link: cut(&s.link),
        api_key: s.api_key,
        choices,
    }
}

fn cut_servers(list: &[ServerState]) -> Vec<ServerState> {
    let mut out = Vec::new();
    let mut weight = 0usize;
    for s in list.iter().take(MAX_SERVER_STATES) {
        let state = cut_to(&s.state, MAX_SERVER_STATE_TEXT);
        let w = server_state_weight(&state);
        if weight + w > MAX_SERVER_STATES_WEIGHT {
            break;
        }
        weight += w;
        out.push(ServerState { id: s.id, syncing: s.syncing, reachable: s.reachable, state });
    }
    out
}

/// A text within the limit, cut at a character.
fn cut_text(t: &ObservedText) -> ObservedText {
    ObservedText { title: cut(&t.title), artist: cut(&t.artist), album: cut(&t.album), duration_ms: t.duration_ms.min(MAX_POSITION_MS) }
}

fn cut(s: &str) -> String {
    cut_to(s, MAX_TEXT)
}

fn cut_to(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn longest_run_is_marked() {
        assert_eq!(longest_increasing(&[]), Vec::<bool>::new());
        assert_eq!(longest_increasing(&[1, 2, 3]), vec![true; 3]);
        // The first moved to the end: only it is out of the run.
        assert_eq!(longest_increasing(&[1, 2, 3, 0]).iter().filter(|b| **b).count(), 3);
        assert_eq!(longest_increasing(&[3, 2, 1, 0]).iter().filter(|b| **b).count(), 1);
    }

    #[test]
    fn text_is_cut_at_a_character() {
        let s = "é".repeat(MAX_TEXT);
        assert!(cut(&s).len() <= MAX_TEXT);
        assert!(cut(&s).chars().all(|c| c == 'é'));
    }

    #[test]
    fn a_clock_that_goes_back_does_not_panic() {
        let t0 = Instant::now();
        let mut s = State::new(1);
        let o = Observed {
            queue: vec![ObservedItem { track: 1, key: None }],
            current: Some(0),
            mode: Mode::Playing,
            position_ms: 0,
            rate_milli: 1000,
            volume: 50,
            shuffle: false,
            stop_after: false,
            repeat: Repeat::Off,
            now_playing: None,
            texts: Default::default(),
            sound: Sound::default(),
            server_setup: ServerSetup::default(),
            servers: Vec::new(),
        };
        s.observe(&o, t0 + Duration::from_secs(5));
        s.observe(&o, t0);
    }
}
