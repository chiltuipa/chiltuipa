//! A playlist from one song.
//!
//! Give it the songs of a library with what is known of each, and one song to
//! start from (the seed). It returns the songs that fit the seed best, the seed
//! first, each with the reason it is in the list in plain words. The score
//! comes from tags (genre, year, artist, album, composer, label) and from the listener's own
//! history (what was played together, likes, ratings, what was played a short
//! while ago). The rules are written in `docs/more-like-this.md`.
//!
//! No terminal code, no I/O, no clock, no network, no database, no Chilpa
//! crate, and no music server is asked: songs that live on a server take part
//! with their tags and history like all others. The same input gives the same
//! list; another list ("again") comes from another
//! [`Options::variation`].

mod discover;
mod draw;
mod index;
mod key;
mod score;
mod why;

pub use discover::{discover, Pick as Discovery, Reason as DiscoverReason, Record};
pub use index::Library;
pub use key::{kind_of, main_artist};
pub use why::Why;

use index::Row;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// The most songs one list can hold, whatever `len` asks for.
pub const MAX_LEN: usize = 1000;

/// What a track is, for the rule that keeps talk and silence out of a mix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Music,
    /// A spoken track (a podcast, an audiobook, an announcement).
    Spoken,
    /// A silent track (a hidden-track gap, a pause).
    Silent,
    /// Too short to be a song (a jingle, a skit).
    Fragment,
}

/// What the mix reads of one track. Ids must be unique; the first row with an
/// id is the one used. Text is tag text as the files wrote it; what comes back
/// in a reason is without control and direction characters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub genres: Vec<String>,
    pub composers: Vec<String>,
    pub label: String,
    pub kind: Kind,
    /// The listener liked it.
    pub liked: bool,
    /// 0 for none, otherwise 1 to 5.
    pub rating: u8,
    /// How often the listener played it.
    pub plays: u32,
    /// Hours since it was last played; `None` when never.
    pub hours_since_played: Option<u32>,
}

/// Who sounds like one artist, as somebody outside this library says (a music server, Last.fm).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alike {
    /// The artist asked about.
    pub artist: String,
    /// Those said to sound like it, the nearest first.
    pub names: Vec<String>,
    /// Who says so, for the reason ("Last.fm").
    pub source: String,
}

/// One of the listener's own playlists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Playlist {
    pub name: String,
    pub songs: Vec<i64>,
}

/// What the caller knows beyond tags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// Track id to how many times it was played in the same session as the
    /// seed (from the play history).
    pub played_together: BTreeMap<i64, u32>,
    /// What is known of similar artists, for the seed's artist and for as many others as there
    /// are: those similar to the similar ones come after them.
    pub alike: Vec<Alike>,
    /// The listener's own playlists.
    pub playlists: Vec<Playlist>,
    /// Songs that sound like the seed, the nearest first. Nobody fills it yet: it is the place for
    /// an answer from Chilpa's analysis, when its interface gives one.
    pub sounds_like: Vec<i64>,
    /// One more source of nearness, given from outside (an analysis of the sound, for example): song id to how
    /// near it is to the seed, 1 to 1000. Absent, empty or without the song: the points are as without it.
    pub nearness: BTreeMap<i64, u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// How many songs, the seed included when it is. Cut to [`MAX_LEN`].
    pub len: usize,
    /// Zero gives the best list. Another number moves every song a little and
    /// gives another list that fits as well ("again"); the same number the same list.
    pub variation: u64,
    /// The seed is the first song of the list.
    pub include_seed: bool,
    /// At most this many songs of one artist, the seed's included. 0 is no cap.
    pub max_per_artist: usize,
    /// At most this many songs of one album, the seed's included. 0 is no cap.
    pub max_per_album: usize,
    /// Too few fitting songs for the length: allow one more song for each artist
    /// and album before the list ends short. False keeps to the limits whatever comes.
    pub loosen: bool,
    /// Songs played less than this many hours ago stay out. 0 keeps all.
    pub min_hours_since_played: u32,
    /// A song needs at least this many points of fit (before likes and ratings); never less than 1.
    pub min_score: u32,
    /// Songs to leave out, for example those of the list the listener just saw.
    pub skip: Vec<i64>,
    /// A seed for a draw: the list is drawn by weight from the songs that fit best, see [`Options::recent`]. `None`
    /// is the best list (and `variation` another one). The same seed gives the same list; the program owns the
    /// clock and the dice, this crate has none.
    pub draw: Option<u64>,
    /// What the last swarms had, for a draw: those songs step back, for some days.
    pub recent: Vec<Recent>,
    /// A draw puts in this many songs the listener never played (with that as the reason), when it has the
    /// play history at all and some fit.
    pub fresh: usize,
}

/// A song of an earlier swarm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub id: i64,
    /// How long ago it was in a list, in days.
    pub days: u32,
    /// The list was one from the same song as this one: it steps back more.
    pub same_song: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            len: 25,
            variation: 0,
            include_seed: true,
            max_per_artist: 2,
            max_per_album: 1,
            loosen: true,
            min_hours_since_played: 6,
            min_score: score::MIN_SCORE,
            skip: Vec::new(),
            draw: None,
            recent: Vec::new(),
            fresh: 2,
        }
    }
}

/// One song of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub id: i64,
    /// Points of fit; `u32::MAX` for the seed.
    pub score: u32,
    /// Why, as data, never empty. The terminal part words it in the
    /// listener's language from this.
    pub why: Vec<Why>,
    /// Why, in plain English, never empty ("Same genre (Jazz), same year (1977)").
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mix {
    /// The seed first when included, then best first, but no artist twice in a row
    /// while another is left.
    pub picks: Vec<Pick>,
    /// Fewer than asked for means that no more fit; it is never filled up.
    /// How many songs were scored (the library without the seed and the
    /// duplicate ids).
    pub considered: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixError {
    /// The seed id is not among the tracks (an empty library included).
    SeedNotFound(i64),
}

impl std::fmt::Display for MixError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MixError::SeedNotFound(id) => write!(f, "the song {id} is not in the library"),
        }
    }
}

impl std::error::Error for MixError {}

/// Asks whether a song may be in a list at all, for whoever keeps such a rule (a list of artists
/// the listener never wants to hear, for example). This crate keeps none.
pub trait Allow {
    /// `artists` are the names credited on the song, each in one of the spellings the library has.
    fn may_be_chosen(&self, id: i64, artists: &[&str]) -> bool;
}

/// Every song may be chosen.
pub struct Everything;

impl Allow for Everything {
    fn may_be_chosen(&self, _: i64, _: &[&str]) -> bool {
        true
    }
}

/// splitmix64: a fixed, well-spread function of both numbers.
fn mixing(a: u64, id: i64) -> u64 {
    let mut z = a ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// With a variation, a song's points move by up to this many: enough for
/// another list, too little to let in what does not fit.
const VARIATION: u64 = 150;

/// One list from one song. For more than one, keep a [`Library`].
pub fn mix(seed: i64, tracks: &[Track], ctx: &Context, opts: &Options) -> Result<Mix, MixError> {
    Library::new(tracks).mix(seed, ctx, opts)
}

impl Library {
    /// The songs that fit `seed` best, see the crate docs and `docs/more-like-this.md`.
    pub fn mix(&self, seed: i64, ctx: &Context, opts: &Options) -> Result<Mix, MixError> {
        self.mix_allowed(seed, ctx, opts, &Everything)
    }

    /// Like [`Library::mix`], with only the songs that `allow` lets in. A seed it refuses still
    /// says what fits, but is not in the list.
    pub fn mix_allowed(
        &self,
        seed: i64,
        ctx: &Context,
        opts: &Options,
        allow: &dyn Allow,
    ) -> Result<Mix, MixError> {
        let start = self
            .by_id
            .get(&seed)
            .map(|&i| &self.rows[i])
            .ok_or(MixError::SeedNotFound(seed))?;
        let len = opts.len.min(MAX_LEN);
        let scoring = score::Seed::new(self, start, ctx);
        let skip: HashSet<i64> = opts.skip.iter().copied().collect();
        let allowed = |r: &Row| self.allowed(r, allow);
        let fits = |r: &&Row| {
            r.id != seed
                && r.artist() != 0
                && r.kind == Kind::Music
                && r.seasonal == start.seasonal
                && !skip.contains(&r.id)
                && r.hours_since_played
                    .is_none_or(|h| h >= opts.min_hours_since_played)
        };
        // Equal points are the rule where tags are coarse. In order of id they
        // would come out by the alphabet, so a fixed mixing decides.
        let shuffle = mixing(opts.variation, seed);
        let mut scored: Vec<(u32, u64, &Row)> = Vec::new();
        for r in self.rows.iter().filter(fits) {
            let Some(points) = scoring.score(r, opts.min_score) else {
                continue;
            };
            if !allowed(r) {
                continue;
            }
            let chance = mixing(shuffle, r.id);
            let more = if opts.variation == 0 {
                0
            } else {
                (chance % (VARIATION + 1)) as u32
            };
            scored.push((points + more, chance, r));
        }
        let best = |a: &(u32, u64, &Row), b: &(u32, u64, &Row)| {
            b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.id.cmp(&b.2.id))
        };
        scored.sort_unstable_by(best);

        let with_seed = usize::from(opts.include_seed && len > 0 && allowed(start));
        let room = len - with_seed;
        let order: Vec<&Row> = scored.iter().map(|s| s.2).collect();
        let mut chosen = choose(start, opts, room, &[], &order);
        let mut never: HashSet<i64> = HashSet::new();
        if let Some(roll) = opts.draw {
            // The least worth of the best list is the floor of the draw.
            let points_of = |r: &Row| scoring.score(r, opts.min_score).unwrap_or(0);
            let floor = chosen.iter().map(|r| points_of(r)).min().unwrap_or(0);
            let pointed: Vec<(u32, &Row)> = order.iter().map(|&r| (points_of(r), r)).collect();
            let drawn = draw::draw(
                &pointed,
                draw::Bar {
                    floor,
                    credit: score::PLAYED as u32,
                    caps: (opts.max_per_artist, opts.max_per_album),
                },
                len,
                roll,
                &opts.recent,
                opts.fresh.min(room),
            );
            let rank: HashMap<i64, usize> = drawn
                .order
                .iter()
                .enumerate()
                .map(|(at, r)| (r.id, at))
                .collect();
            chosen = choose(start, opts, room, &drawn.fresh, &drawn.order);
            never = drawn
                .fresh
                .iter()
                .filter(|r| chosen.iter().any(|c| c.id == r.id))
                .map(|r| r.id)
                .collect();
            // The first is a close one: the most points; the others as they were drawn.
            // (One of the seed's artist would be moved away again by the rule on artists in a row.)
            let other = |i: &usize| chosen[*i].artist() != start.artist();
            let pool: Vec<usize> = if (0..chosen.len()).any(|i| other(&i)) {
                (0..chosen.len()).filter(other).collect()
            } else {
                (0..chosen.len()).collect()
            };
            let at = pool
                .into_iter()
                .max_by_key(|&i| (points_of(chosen[i]), std::cmp::Reverse(rank[&chosen[i].id])));
            if let Some(at) = at {
                let first = chosen.remove(at);
                chosen.sort_by_key(|r| rank[&r.id]);
                chosen.insert(0, first);
            }
        }
        let mut picks = Vec::with_capacity(chosen.len() + with_seed);
        if with_seed == 1 {
            picks.push(pick(seed, u32::MAX, vec![Why::Seed]));
        }
        // The points without what the variation added.
        let points = |r: &Row| scoring.score(r, opts.min_score).unwrap_or(0);
        picks.extend(spread(start.artist(), chosen).into_iter().map(|r| {
            let mut why = scoring.why(r);
            if never.contains(&r.id) {
                why.push(Why::NeverPlayed);
            }
            pick(r.id, points(r), why)
        }));
        Ok(Mix {
            picks,
            considered: self.rows.len() - 1,
        })
    }
}

impl Library {
    fn allowed(&self, r: &Row, allow: &dyn Allow) -> bool {
        let names: Vec<&str> = r
            .artists
            .iter()
            .map(|&a| self.artist_names.shown[a as usize].as_str())
            .collect();
        allow.may_be_chosen(r.id, &names)
    }
}

/// The songs of `order`, best first, that the limits let in: first `first` (as many as there are), then the rest, and when too few
/// come, the limits are one more.
fn choose<'a>(
    start: &Row,
    opts: &Options,
    room: usize,
    first: &[&'a Row],
    order: &[&'a Row],
) -> Vec<&'a Row> {
    let mut limits = Limits::new(start, opts);
    let mut chosen: Vec<&Row> = Vec::new();
    let mut have: HashSet<i64> = HashSet::new();
    for r in first {
        if chosen.len() < room && limits.take(r) {
            have.insert(r.id);
            chosen.push(r);
        }
    }
    for more in 0..=usize::from(opts.loosen) {
        limits.more = more;
        for &r in order {
            if chosen.len() < room && !have.contains(&r.id) && limits.take(r) {
                have.insert(r.id);
                chosen.push(r);
            }
        }
    }
    chosen
}

/// How often an artist, an album and a song may still come.
struct Limits<'a> {
    opts: &'a Options,
    /// How many more than the limits just now.
    more: usize,
    artists: HashMap<u32, usize>,
    albums: HashMap<u32, usize>,
    songs: HashSet<u32>,
}

impl<'a> Limits<'a> {
    fn new(seed: &Row, opts: &'a Options) -> Self {
        Limits {
            opts,
            more: 0,
            artists: HashMap::from([(seed.artist(), 1)]),
            albums: HashMap::from([(seed.album, 1)]),
            songs: HashSet::from([seed.song]),
        }
    }

    /// Whether the song may come; then it counts. What is not known (0) has no limit.
    fn take(&mut self, r: &Row) -> bool {
        let full = |n: u32, cap: usize, seen: &HashMap<u32, usize>| {
            n != 0
                && cap > 0
                && seen
                    .get(&n)
                    .is_some_and(|&c| c >= cap.saturating_add(self.more))
        };
        if (r.song != 0 && self.songs.contains(&r.song))
            || full(r.artist(), self.opts.max_per_artist, &self.artists)
            || full(r.album, self.opts.max_per_album, &self.albums)
        {
            return false;
        }
        self.songs.insert(r.song);
        *self.artists.entry(r.artist()).or_default() += 1;
        *self.albums.entry(r.album).or_default() += 1;
        true
    }
}

/// Best first, but no artist twice in a row while another one is left.
fn spread(seed_artist: u32, chosen: Vec<&Row>) -> Vec<&Row> {
    let mut left: VecDeque<&Row> = chosen.into();
    let mut out: Vec<&Row> = Vec::with_capacity(left.len());
    let mut last = seed_artist;
    while !left.is_empty() {
        let at = left
            .iter()
            .position(|r| r.artist() == 0 || r.artist() != last)
            .unwrap_or(0);
        if let Some(next) = left.remove(at) {
            last = next.artist();
            out.push(next);
        }
    }
    out
}

fn pick(id: i64, score: u32, why: Vec<Why>) -> Pick {
    let reason = why::sentence(&why);
    Pick {
        id,
        score,
        why,
        reason,
    }
}
