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
    /// Release year, when known (`None` or `<= 0` means unknown).
    pub year: Option<i32>,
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
    /// When too few fit under the strict rules, widen step by step (genre, neighbouring genres, decade,
    /// artist, then the rest of the library) until `len` is reached.
    pub widen: bool,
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
            widen: false,
        }
    }
}

/// The furthest step the rules were widened to when filling a short list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Widened {
    /// Shared a genre (for example a broad one or a low-weight tag).
    Genre,
    /// Shared a neighbouring or related genre.
    NearGenre,
    /// From the same decade.
    Decade,
    /// More songs by artists already in the list (artist and album limits lifted).
    Artist,
    /// Filled from the rest of the library.
    Rest,
}

/// Why a list ended shorter than asked for even after widening.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shortage {
    /// Distinct playable music recordings in the library (same season, excluding the seed).
    pub recordings: usize,
    /// Extra copies of recordings that already counted once.
    pub copies: usize,
    /// Recordings left out by the caller (`Allow`, e.g. blocked artists).
    pub blocked: usize,
    /// Tracks left out as spoken, silent, fragments, unknown artist or another season.
    pub other: usize,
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
    /// The furthest widening step used to fill the list, or `None` when the strict rules sufficed.
    pub widened: Option<Widened>,
    /// Counts explaining a short list when the library really had too little.
    pub shortage: Shortage,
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
        let expanded_recent = if opts.draw.is_some() {
            self.expand_recent(&opts.recent)
        } else {
            Vec::new()
        };
        if let Some(roll) = opts.draw {
            // The least worth of the best list is the floor of the draw.
            let points_of = |r: &Row| scoring.score(r, opts.min_score).unwrap_or(0);
            let floor = chosen.iter().map(|r| points_of(r)).min().unwrap_or(0);
            let pointed: Vec<(u32, &Row)> = order.iter().map(|&r| (points_of(r), r)).collect();
            let drawn = draw::draw(&pointed, draw::Bar { floor, credit: score::PLAYED as u32, caps: (opts.max_per_artist, opts.max_per_album) }, len, roll, &expanded_recent, opts.fresh.min(room));
            let rank: HashMap<i64, usize> = drawn.order.iter().enumerate().map(|(at, r)| (r.id, at)).collect();
            chosen = choose(start, opts, room, &drawn.fresh, &drawn.order);
            never = drawn.fresh.iter().filter(|r| chosen.iter().any(|c| c.id == r.id)).map(|r| r.id).collect();
            // The first is a close one: the most points; the others as they were drawn.
            // (One of the seed's artist would be moved away again by the rule on artists in a row.)
            let other = |i: &usize| chosen[*i].artist() != start.artist();
            let pool: Vec<usize> = if (0..chosen.len()).any(|i| other(&i)) { (0..chosen.len()).filter(other).collect() } else { (0..chosen.len()).collect() };
            let at = pool.into_iter().max_by_key(|&i| (points_of(chosen[i]), std::cmp::Reverse(rank[&chosen[i].id])));
            if let Some(at) = at {
                let first = chosen.remove(at);
                chosen.sort_by_key(|r| rank[&r.id]);
                chosen.insert(0, first);
            }
        }
        let mut reasons: HashMap<i64, Vec<Why>> = chosen
            .iter()
            .map(|r| {
                let mut why = scoring.why(r);
                if never.contains(&r.id) {
                    why.push(Why::NeverPlayed);
                }
                (r.id, why)
            })
            .collect();
        let mut widened = None;
        if opts.widen && chosen.len() < room {
            widened = self.widen(start, opts, &scoring, &fits, &allowed, &expanded_recent, shuffle, room, &mut chosen, &mut reasons);
        }
        let mut picks = Vec::with_capacity(chosen.len() + with_seed);
        if with_seed == 1 {
            picks.push(pick(seed, u32::MAX, vec![Why::Seed]));
        }
        // The points without what the variation added.
        let points = |r: &Row| scoring.score(r, opts.min_score).or_else(|| scoring.score(r, 1)).unwrap_or(1);
        picks.extend(
            spread(start.artist(), chosen)
                .into_iter()
                .map(|r| {
                    let why = reasons.remove(&r.id).unwrap_or_else(|| scoring.why(r));
                    pick(r.id, points(r), why)
                }),
        );
        let shortage = if picks.len() < len {
            self.shortage(start, allow)
        } else {
            Shortage::default()
        };
        Ok(Mix {
            picks,
            considered: self.rows.len() - 1,
            widened,
            shortage,
        })
    }
}

impl Library {
    fn allowed(&self, r: &Row, allow: &dyn Allow) -> bool {
        let names: Vec<&str> = r.artists.iter().map(|&a| self.artist_names.shown[a as usize].as_str()).collect();
        allow.may_be_chosen(r.id, &names)
    }

    /// Expands recent picks to all copies of the same recording so a copy does not step ahead of the original.
    fn expand_recent(&self, recent: &[Recent]) -> Vec<Recent> {
        let mut by_song: HashMap<u32, (u32, bool)> = HashMap::new();
        for rec in recent {
            if let Some(&idx) = self.by_id.get(&rec.id) {
                let song = self.rows[idx].song;
                if song != 0 {
                    by_song
                        .entry(song)
                        .and_modify(|(days, same)| {
                            *days = (*days).min(rec.days);
                            *same |= rec.same_song;
                        })
                        .or_insert((rec.days, rec.same_song));
                }
            }
        }
        let mut out = recent.to_vec();
        if by_song.is_empty() {
            return out;
        }
        let seen: HashSet<i64> = recent.iter().map(|r| r.id).collect();
        for r in &self.rows {
            if r.song != 0 && !seen.contains(&r.id) {
                if let Some(&(days, same_song)) = by_song.get(&r.song) {
                    out.push(Recent { id: r.id, days, same_song });
                }
            }
        }
        out
    }

    /// Counts distinct recordings, duplicate copies, blocked tracks and non-music tracks for a short list.
    fn shortage(&self, start: &Row, allow: &dyn Allow) -> Shortage {
        let mut s = Shortage::default();
        let mut seen_songs: HashSet<u32> = HashSet::from([start.song]);
        for r in &self.rows {
            if r.id == start.id {
                continue;
            }
            if r.kind != Kind::Music || r.seasonal != start.seasonal || r.artist() == 0 {
                s.other += 1;
                continue;
            }
            if !self.allowed(r, allow) {
                s.blocked += 1;
                continue;
            }
            if r.song != 0 && !seen_songs.insert(r.song) {
                s.copies += 1;
            } else {
                s.recordings += 1;
            }
        }
        s
    }

    /// Widens the rules step by step: genre, neighbouring genres, decade, artist, then the rest of the library.
    #[allow(clippy::too_many_arguments)]
    fn widen<'a>(
        &'a self,
        start: &Row,
        opts: &Options,
        scoring: &score::Seed<'a>,
        fits: &dyn Fn(&&Row) -> bool,
        allowed: &dyn Fn(&Row) -> bool,
        recent: &[Recent],
        shuffle: u64,
        room: usize,
        chosen: &mut Vec<&'a Row>,
        reasons: &mut HashMap<i64, Vec<Why>>,
    ) -> Option<Widened> {
        let mut limits = Limits::new(start, opts);
        let mut have: HashSet<i64> = HashSet::from([start.id]);
        for r in chosen.iter() {
            have.insert(r.id);
            limits.count_existing(r);
        }
        let mut step_back: HashMap<i64, f64> = HashMap::new();
        for rec in recent {
            let k = draw::keeps(rec.days, rec.same_song);
            step_back.entry(rec.id).and_modify(|h| *h = h.min(k)).or_insert(k);
        }
        let seed_genres = self.genres_of_row(start);
        let near_genres = self.neighbouring_genres(&seed_genres, scoring);
        let seed_decade = start.decade();
        let seed_artists: HashSet<u32> = start.artists.iter().copied().collect();
        let mut seen_artists: HashSet<u32> = chosen.iter().map(|r| r.artist()).filter(|&a| a != 0).collect();
        seen_artists.extend(seed_artists.iter().copied());
        seen_artists.extend(scoring.alike.keys().copied());

        let eligible: Vec<&'a Row> = self
            .rows
            .iter()
            .filter(fits)
            .filter(|r| !have.contains(&r.id) && (r.song == 0 || !limits.songs.contains(&r.song)) && allowed(r))
            .collect();

        let mut step = WidenState {
            opts,
            limits: &mut limits,
            have: &mut have,
            chosen,
            reasons,
            seen_artists: &mut seen_artists,
            step_back: &step_back,
            shuffle,
            room,
        };
        let mut furthest = None;

        // 1. Genre: shared genre (including umbrella or weak tags).
        if step.chosen.len() < room && !seed_genres.is_empty() {
            let candidates: Vec<_> = eligible
                .iter()
                .filter_map(|&r| {
                    let (score, why) = self.match_genre(r, &seed_genres)?;
                    Some((r, score, with_marks(r, why)))
                })
                .collect();
            if step.take(candidates, false) {
                furthest = Some(Widened::Genre);
            }
        }

        // 2. Neighbouring genres: related or word-family genres.
        if step.chosen.len() < room && !near_genres.is_empty() {
            let candidates: Vec<_> = eligible
                .iter()
                .filter_map(|&r| {
                    let why = self.match_near_genre(r, &near_genres)?;
                    Some((r, 200, with_marks(r, why)))
                })
                .collect();
            if step.take(candidates, false) {
                furthest = Some(Widened::NearGenre);
            }
        }

        // 3. Decade: same decade as the seed.
        if step.chosen.len() < room {
            if let Some(decade) = seed_decade {
                let candidates: Vec<_> = eligible
                    .iter()
                    .filter(|&&r| r.decade() == Some(decade))
                    .map(|&r| (r, 150, with_marks(r, Why::SameDecade(decade))))
                    .collect();
                if step.take(candidates, false) {
                    furthest = Some(Widened::Decade);
                }
            }
        }

        // 4. Artist: more recordings by the seed's artist and matched/similar artists (caps lifted).
        if step.chosen.len() < room {
            let candidates: Vec<_> = eligible
                .iter()
                .filter(|&&r| r.artists.iter().any(|a| seed_artists.contains(a)) || step.seen_artists.contains(&r.artist()))
                .map(|&r| {
                    let same_seed = r.artists.iter().any(|a| seed_artists.contains(a));
                    let bonus = if same_seed { 400 } else { 100 };
                    let why = if same_seed {
                        with_marks(r, Why::SameArtist)
                    } else {
                        let w = scoring.why(r);
                        if !w.is_empty() {
                            w
                        } else if let Some((_, gw)) = self.match_genre(r, &seed_genres) {
                            with_marks(r, gw)
                        } else if let Some(nw) = self.match_near_genre(r, &near_genres) {
                            with_marks(r, nw)
                        } else if seed_decade.is_some() && r.decade() == seed_decade {
                            with_marks(r, Why::SameDecade(seed_decade.unwrap_or(0)))
                        } else {
                            with_marks(r, Why::FromLibrary)
                        }
                    };
                    (r, bonus, why)
                })
                .collect();
            if step.take(candidates, true) {
                furthest = Some(Widened::Artist);
            }
        }

        // 5. The rest of the library: variety pass under caps first, then uncapped if still short.
        if step.chosen.len() < room {
            let rest: Vec<(&'a Row, u32, Vec<Why>)> = eligible
                .iter()
                .filter(|&&r| !step.have.contains(&r.id) && (r.song == 0 || !step.limits.songs.contains(&r.song)))
                .map(|&r| (r, 0, with_marks(r, Why::FromLibrary)))
                .collect();
            let added_capped = step.take(rest.clone(), false);
            let added_uncapped = if step.chosen.len() < room { step.take(rest, true) } else { false };
            if added_capped || added_uncapped {
                furthest = Some(Widened::Rest);
            }
        }

        furthest
    }

    fn genres_of_row(&self, r: &Row) -> HashSet<u32> {
        let mut set: HashSet<u32> = self.groups[r.group as usize].genres.iter().copied().collect();
        for &(g, _) in &self.artists[r.artist() as usize].genres {
            set.insert(g);
        }
        set
    }

    fn match_genre(&self, r: &Row, seed_genres: &HashSet<u32>) -> Option<(u32, Why)> {
        let own = &self.groups[r.group as usize].genres;
        if let Some(&g) = own.iter().filter(|g| seed_genres.contains(g)).max_by_key(|&&g| (self.says[g as usize] > 0.0, g)) {
            let score = if self.says[g as usize] > 0.0 { 400 } else { 250 };
            return Some((score, Why::SameGenre(self.genre_names.shown[g as usize].clone())));
        }
        let artist = &self.artists[r.artist() as usize].genres;
        artist
            .iter()
            .filter(|(g, _)| seed_genres.contains(g))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|&(g, _)| {
                let score = if self.says[g as usize] > 0.0 { 300 } else { 180 };
                (score, Why::ArtistGenre(self.genre_names.shown[g as usize].clone()))
            })
    }

    fn neighbouring_genres(&self, seed_genres: &HashSet<u32>, scoring: &score::Seed<'_>) -> HashSet<u32> {
        let mut near = HashSet::new();
        for (g, &w) in scoring.genres.iter().enumerate() {
            let id = g as u32;
            if w > 0.0 && !seed_genres.contains(&id) {
                near.insert(id);
            }
        }
        let seed_words: HashSet<&str> = seed_genres.iter().flat_map(|&g| self.genre_words[g as usize].iter().map(String::as_str)).collect();
        if !seed_words.is_empty() {
            for (id, words) in self.genre_words.iter().enumerate().skip(1) {
                let g = id as u32;
                if !seed_genres.contains(&g) && words.iter().any(|w| seed_words.contains(w.as_str())) {
                    near.insert(g);
                }
            }
        }
        // Genres co-occurring on the same artists with a non-umbrella genre of the seed.
        let specific: HashSet<u32> = seed_genres.iter().copied().filter(|&g| !key::is_umbrella(&self.genre_names.shown[g as usize])).collect();
        if !specific.is_empty() {
            for a in &self.artists {
                if a.genres.iter().any(|(g, _)| specific.contains(g)) {
                    for &(g, _) in &a.genres {
                        if !seed_genres.contains(&g) && !key::is_umbrella(&self.genre_names.shown[g as usize]) {
                            near.insert(g);
                        }
                    }
                }
            }
        }
        near
    }

    fn match_near_genre(&self, r: &Row, near_genres: &HashSet<u32>) -> Option<Why> {
        let own = &self.groups[r.group as usize].genres;
        if let Some(&g) = own.iter().find(|g| near_genres.contains(g)) {
            return Some(Why::NearGenre(self.genre_names.shown[g as usize].clone()));
        }
        self.artists[r.artist() as usize]
            .genres
            .iter()
            .find(|(g, _)| near_genres.contains(g))
            .map(|&(g, _)| Why::NearGenre(self.genre_names.shown[g as usize].clone()))
    }
}

struct WidenState<'a, 'b> {
    opts: &'b Options,
    limits: &'b mut Limits<'b>,
    have: &'b mut HashSet<i64>,
    chosen: &'b mut Vec<&'a Row>,
    reasons: &'b mut HashMap<i64, Vec<Why>>,
    seen_artists: &'b mut HashSet<u32>,
    step_back: &'b HashMap<i64, f64>,
    shuffle: u64,
    room: usize,
}

impl<'a, 'b> WidenState<'a, 'b> {
    fn take(&mut self, candidates: Vec<(&'a Row, u32, Vec<Why>)>, lift_caps: bool) -> bool {
        let mut ranked: Vec<(f64, u64, &'a Row, Vec<Why>)> = candidates
            .into_iter()
            .filter(|(r, _, _)| !self.have.contains(&r.id) && (r.song == 0 || !self.limits.songs.contains(&r.song)))
            .map(|(r, base, why)| {
                let bonus = widen_bonus(r) + f64::from(base);
                let key = if let Some(roll) = self.opts.draw {
                    let k = self.step_back.get(&r.id).copied().unwrap_or(1.0);
                    let w = ((bonus / 1000.0).max(0.05) * k).max(1e-12);
                    draw::unit(roll, r.id).ln() / w
                } else {
                    bonus
                };
                (key, mixing(self.shuffle, r.id), r, why)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.id.cmp(&b.2.id)));
        let before = self.chosen.len();
        let passes = if lift_caps { 0..=0 } else { 0..=usize::from(self.opts.loosen) };
        for more in passes {
            self.limits.more = more;
            for (_, _, r, why) in &ranked {
                if self.chosen.len() >= self.room {
                    break;
                }
                if self.have.contains(&r.id) {
                    continue;
                }
                let ok = if lift_caps { self.limits.take_song_only(r) } else { self.limits.take(r) };
                if ok {
                    self.have.insert(r.id);
                    if r.artist() != 0 {
                        self.seen_artists.insert(r.artist());
                    }
                    self.chosen.push(r);
                    self.reasons.insert(r.id, why.clone());
                }
            }
        }
        self.chosen.len() > before
    }
}

fn with_marks(r: &Row, base: Why) -> Vec<Why> {
    let mut why = vec![base];
    if r.liked {
        why.push(Why::Liked);
    }
    if (4..=5).contains(&r.rating) {
        why.push(Why::Rated(r.rating));
    }
    why
}

fn widen_bonus(r: &Row) -> f64 {
    let mut b = 100.0 + f64::from(r.plays.min(50)) * 2.0;
    if r.liked {
        b += 150.0;
    }
    match r.rating {
        4..=5 => b += 100.0,
        1..=2 => b -= 200.0,
        _ => {}
    }
    if r.edition {
        b -= 80.0;
    }
    b.max(1.0)
}

/// The songs of `order`, best first, that the limits let in: first `first` (as many as there are), then the rest, and when too few
/// come, the limits are one more.
fn choose<'a>(start: &Row, opts: &Options, room: usize, first: &[&'a Row], order: &[&'a Row]) -> Vec<&'a Row> {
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

    fn count_existing(&mut self, r: &Row) {
        self.songs.insert(r.song);
        *self.artists.entry(r.artist()).or_default() += 1;
        *self.albums.entry(r.album).or_default() += 1;
    }

    fn take_song_only(&mut self, r: &Row) -> bool {
        if r.song != 0 && self.songs.contains(&r.song) {
            return false;
        }
        self.count_existing(r);
        true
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
        self.count_existing(r);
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
