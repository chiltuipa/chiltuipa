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
pub use key::{album_artist, credited, genre_key, genre_words, is_no_genre, is_umbrella, kind_of, main_artist, same_name, spellings};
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

/// What the whole library holds, for a [`Library`] of a part of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Census {
    /// All songs.
    pub songs: usize,
    /// How many songs have a genre, by its name as it is tagged. One that is missing counts as rare.
    pub genres: BTreeMap<String, usize>,
    /// How many songs somebody wrote, for the composers of the song a list starts from.
    pub composers: BTreeMap<String, usize>,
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
    /// Songs that sound like the seed, the nearest first.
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
    /// At most this many songs of one artist, the seed's included. 0 is no cap. A song counts for its main artist
    /// and for the artist of its album, when that is one ("Various Artists" is not).
    pub max_per_artist: usize,
    /// At most this many songs of one album, the seed's included. 0 is no cap.
    pub max_per_album: usize,
    /// Too few fitting songs for the length: allow one more song for each artist
    /// and album before the list ends short. False keeps to the limits whatever comes.
    /// With [`Options::widen`] only after the other steps gave all they have within the limits.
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
    /// When too few fit under the strict rules, widen step by step (genre, neighbouring genres, what the listener put
    /// together, artist) until `len` is reached or nothing more fits: a song comes for a reason, never to fill a place.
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
    /// Put together by the listener, or alike to somebody, however little that says (a long playlist, played together once).
    Together,
    /// More songs by the seed's artist (artist and album limits lifted).
    Artist,
}

/// Why a list ended shorter than asked for even after widening.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shortage {
    /// Distinct playable music recordings in the library (same season, excluding the seed), and all songs that a part
    /// of a library leaves out.
    pub recordings: usize,
    /// Extra copies of recordings that already counted once.
    pub copies: usize,
    /// Recordings left out by the caller (`Allow`, e.g. blocked artists).
    pub blocked: usize,
    /// Tracks left out as spoken, silent, fragments, unknown artist or another season.
    pub other: usize,
    /// Of `recordings`, those that fit and that only the limits on artists and albums kept out.
    pub held: usize,
    /// Of `recordings`, those that nothing ties to the seed (and those that [`Options::skip`] or the hours since they
    /// were played left out): more than 0 says that the list is short because the rest does not fit, not because the
    /// library is small.
    pub unfit: usize,
    /// No genre is known of the seed, not even through its artist or similar ones. A tag would bring in more.
    pub untagged: bool,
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
    /// The furthest widening step that brought a song, or `None` when the strict rules sufficed.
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
        let mut order: Vec<&Row> = scored.iter().map(|s| s.2).collect();
        // A list that may widen looks for other artists first, and is loosened there.
        let more = usize::from(opts.loosen && !opts.widen);
        let mut chosen = choose(start, opts, room, &[], &order, more);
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
            // The pot is small: what it left out comes after it, best first, before a limit is lifted.
            let in_draw: HashSet<i64> = drawn.order.iter().map(|r| r.id).collect();
            let left_out = pointed.iter().filter(|p| p.0 >= floor && !in_draw.contains(&p.1.id)).map(|p| p.1);
            order = drawn.order.iter().copied().chain(left_out).collect();
            let rank: HashMap<i64, usize> = order.iter().enumerate().map(|(at, r)| (r.id, at)).collect();
            chosen = choose(start, opts, room, &drawn.fresh, &order, more);
            never = drawn.fresh.iter().filter(|r| chosen.iter().any(|c| c.id == r.id)).map(|r| r.id).collect();
            // The first is a close one: the most points; the others as they were drawn.
            // (One of the seed's artist would be moved away again by the rule on artists in a row.)
            let other = |i: &usize| !chosen[*i].counts_with(start);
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
        let mut matched: Vec<&Row> = Vec::new();
        if opts.widen && chosen.len() < room {
            // All that fits by the strict rules, in the order of the draw, then what is below its bar.
            let in_order: HashSet<i64> = order.iter().map(|r| r.id).collect();
            order.extend(scored.iter().map(|s| s.2).filter(|r| !in_order.contains(&r.id)));
            (widened, matched) = self.widen(start, opts, &scoring, &fits, &allowed, &expanded_recent, shuffle, room, &order, &mut chosen, &mut reasons);
        }
        // What fits and is not in a short list: only the limits kept it out. Each recording once.
        let held = if chosen.len() < room {
            let mut ids: HashSet<i64> = chosen.iter().map(|r| r.id).collect();
            let mut songs: HashSet<u32> = chosen.iter().map(|r| r.song).chain([start.song]).collect();
            scored.iter().map(|s| s.2).chain(matched).filter(|r| ids.insert(r.id) && (r.song == 0 || songs.insert(r.song))).count()
        } else {
            0
        };
        let mut picks = Vec::with_capacity(chosen.len() + with_seed);
        if with_seed == 1 {
            picks.push(pick(seed, u32::MAX, vec![Why::Seed]));
        }
        // The points without what the variation added.
        let points = |r: &Row| scoring.score(r, opts.min_score).or_else(|| scoring.score(r, 1)).unwrap_or(1);
        picks.extend(
            spread(start, chosen)
                .into_iter()
                .map(|r| {
                    let why = reasons.remove(&r.id).unwrap_or_else(|| scoring.why(r));
                    pick(r.id, points(r), why)
                }),
        );
        let shortage = if picks.len() < len {
            let shortage = self.shortage(start, allow);
            Shortage {
                held,
                unfit: shortage.recordings.saturating_sub(picks.len() - with_seed + held),
                untagged: self.groups[start.group as usize].base.is_empty() && scoring.learned().is_empty(),
                ..shortage
            }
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
        // The songs that were not read are there, and nothing ties them to the seed.
        let mut s = Shortage { recordings: self.whole - self.rows.len(), ..Shortage::default() };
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

    /// Widens the rules step by step: genre, neighbouring genres, what the listener put together, artist. No step takes a
    /// song for its decade or for being there: the list ends short when nothing more fits.
    /// The limits on artists and albums hold in the first three, and only when these have nobody else left is one
    /// more song of each let in. `strict` is what fits without widening. Returns the furthest step that brought a song,
    /// and all songs that the steps with limits matched, also those that the limits kept out.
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
        strict: &[&'a Row],
        chosen: &mut Vec<&'a Row>,
        reasons: &mut HashMap<i64, Vec<Why>>,
    ) -> (Option<Widened>, Vec<&'a Row>) {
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
        let near_genres = self.neighbouring_genres(start, &seed_genres, scoring);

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
            step_back: &step_back,
            shuffle,
            room,
        };
        let mut furthest = None;
        let mut stages: Vec<(Widened, Vec<Candidate<'a>>)> = Vec::new();
        step.take_strict(strict, 0);

        // 1. Genre: shared genre (including umbrella or weak tags).
        if step.chosen.len() < room && !seed_genres.is_empty() {
            let candidates: Vec<_> = eligible
                .iter()
                .filter_map(|&r| {
                    let (score, why) = self.match_genre(r, &seed_genres)?;
                    Some(of_genre(start, r, score, why))
                })
                .collect();
            if step.take(&candidates, Some(0)) {
                furthest = Some(Widened::Genre);
            }
            stages.push((Widened::Genre, candidates));
        }

        // 2. Neighbouring genres: related or word-family genres.
        if step.chosen.len() < room && !near_genres.is_empty() {
            let candidates: Vec<_> = eligible
                .iter()
                .filter_map(|&r| {
                    let why = self.match_near_genre(r, &near_genres)?;
                    Some(of_genre(start, r, 200, why))
                })
                .collect();
            if step.take(&candidates, Some(0)) {
                furthest = Some(Widened::NearGenre);
            }
            stages.push((Widened::NearGenre, candidates));
        }

        // 3. What the listener put together, and who is alike: also where it says too little to stand before a genre.
        if step.chosen.len() < room {
            let candidates: Vec<_> = eligible
                .iter()
                .filter_map(|&r| Some((r, Some(scoring.tie(r)).filter(|&tie| tie > 0)?, scoring.why(r))))
                .collect();
            if step.take(&candidates, Some(0)) {
                furthest = Some(Widened::Together);
            }
            stages.push((Widened::Together, candidates));
        }

        // Nobody else fits: one more song of each artist and album, in the same order.
        if opts.loosen {
            step.take_strict(strict, 1);
            for (stage, candidates) in &stages {
                if step.take(candidates, Some(1)) {
                    furthest = furthest.max(Some(*stage));
                }
            }
        }

        // 4. Artist: more recordings by the seed's artist (artist and album limits lifted).
        if step.chosen.len() < room {
            let candidates: Vec<_> = eligible
                .iter()
                .filter(|&&r| self.same_artist(r, start))
                .map(|&r| (r, 400, with_marks(r, Why::SameArtist)))
                .collect();
            if step.take(&candidates, None) {
                furthest = Some(Widened::Artist);
            }
        }

        let matched = stages.iter().flat_map(|(_, candidates)| candidates.iter().map(|c| c.0)).collect();
        (furthest, matched)
    }

    fn genres_of_row(&self, r: &Row) -> HashSet<u32> {
        // Its own, those of its artist, or those lent by the artist of its album.
        self.groups[r.group as usize].base.iter().map(|b| b.0).collect()
    }

    /// Whether one of a song's own genres is no broad one: then it says what the song is, and not what else its artist plays.
    fn has_exact(&self, own: &[u32]) -> bool {
        own.iter().any(|&g| !key::is_umbrella(&self.genre_names.shown[g as usize]))
    }

    fn match_genre(&self, r: &Row, seed_genres: &HashSet<u32>) -> Option<(u32, Why)> {
        let own = &self.groups[r.group as usize].genres;
        if let Some(&g) = own.iter().filter(|g| seed_genres.contains(g)).max_by_key(|&&g| (self.says[g as usize] > 0.0, g)) {
            let score = if self.says[g as usize] > 0.0 { 400 } else { 250 };
            return Some((score, Why::SameGenre(self.genre_names.shown[g as usize].clone())));
        }
        if self.has_exact(own) {
            return None;
        }
        self.groups[r.group as usize]
            .base
            .iter()
            .filter(|(g, _)| seed_genres.contains(g))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|&(g, _)| {
                let score = if self.says[g as usize] > 0.0 { 300 } else { 180 };
                (score, Why::ArtistGenre(self.genre_names.shown[g as usize].clone()))
            })
    }

    fn neighbouring_genres(&self, start: &Row, seed_genres: &HashSet<u32>, scoring: &score::Seed<'_>) -> HashSet<u32> {
        let mut near: HashSet<u32> = scoring.learned().iter().copied().collect();
        let seed_words: HashSet<&str> = seed_genres.iter().flat_map(|&g| self.genre_words[g as usize].iter().map(String::as_str)).collect();
        if !seed_words.is_empty() {
            for (id, words) in self.genre_words.iter().enumerate().skip(1) {
                if words.iter().any(|w| seed_words.contains(w.as_str())) {
                    near.insert(id as u32);
                }
            }
        }
        // Genres that several artists play beside one of the seed's. One artist who plays both ties nothing.
        let exact = |g: &u32| !key::is_umbrella(&self.genre_names.shown[*g as usize]);
        near.extend(self.beside(&seed_genres.iter().copied().filter(exact).collect(), start).into_iter().filter(exact));
        near.retain(|g| !seed_genres.contains(g));
        near
    }

    fn match_near_genre(&self, r: &Row, near_genres: &HashSet<u32>) -> Option<Why> {
        let own = &self.groups[r.group as usize].genres;
        if let Some(&g) = own.iter().find(|g| near_genres.contains(g)) {
            return Some(Why::NearGenre(self.genre_names.shown[g as usize].clone()));
        }
        if self.has_exact(own) {
            return None;
        }
        self.groups[r.group as usize]
            .base
            .iter()
            .find(|(g, _)| near_genres.contains(g))
            .map(|&(g, _)| Why::NearGenre(self.genre_names.shown[g as usize].clone()))
    }
}

/// A song a widening step brings, with its points for that and the reason.
type Candidate<'a> = (&'a Row, u32, Vec<Why>);

struct WidenState<'a, 'b> {
    opts: &'b Options,
    limits: &'b mut Limits<'b>,
    have: &'b mut HashSet<i64>,
    chosen: &'b mut Vec<&'a Row>,
    reasons: &'b mut HashMap<i64, Vec<Why>>,
    step_back: &'b HashMap<i64, f64>,
    shuffle: u64,
    room: usize,
}

impl<'a, 'b> WidenState<'a, 'b> {
    /// The songs that fit by the strict rules, in their order, with `more` than the limits. Their reasons are the
    /// ordinary ones, made later.
    fn take_strict(&mut self, order: &[&'a Row], more: usize) {
        self.limits.more = more;
        for &r in order {
            if self.chosen.len() >= self.room {
                break;
            }
            if !self.have.contains(&r.id) && self.limits.take(r) {
                self.have.insert(r.id);
                self.chosen.push(r);
            }
        }
    }

    /// Takes candidates until the list is full, with `more` than the limits on artists and albums (`None`: without
    /// these limits). True when one came.
    fn take(&mut self, candidates: &[Candidate<'a>], more: Option<usize>) -> bool {
        if self.chosen.len() >= self.room {
            return false;
        }
        let mut ranked: Vec<(f64, u64, &'a Row, &Vec<Why>)> = candidates
            .iter()
            .filter(|c| !self.have.contains(&c.0.id) && (c.0.song == 0 || !self.limits.songs.contains(&c.0.song)))
            .map(|c| {
                let (r, why) = (c.0, &c.2);
                let bonus = widen_bonus(r) + f64::from(c.1);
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
        self.limits.more = more.unwrap_or(0);
        for (_, _, r, why) in ranked {
            if self.chosen.len() >= self.room {
                break;
            }
            let ok = if more.is_none() { self.limits.take_song_only(r) } else { self.limits.take(r) };
            if ok {
                self.have.insert(r.id);
                self.chosen.push(r);
                self.reasons.insert(r.id, why.clone());
            }
        }
        self.chosen.len() > before
    }
}

/// A song that a genre brings: one of the seed's decade comes sooner. The decade alone brings nothing.
fn of_genre<'a>(start: &Row, r: &'a Row, score: u32, why: Why) -> Candidate<'a> {
    let mut why = with_marks(r, why);
    match r.decade() {
        Some(decade) if start.decade() == Some(decade) => {
            why.insert(1, Why::SameDecade(decade));
            (r, score + 150, why)
        }
        _ => (r, score, why),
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
/// come, the limits are up to `loosen` more.
fn choose<'a>(start: &Row, opts: &Options, room: usize, first: &[&'a Row], order: &[&'a Row], loosen: usize) -> Vec<&'a Row> {
    let mut limits = Limits::new(start, opts);
    let mut chosen: Vec<&Row> = Vec::new();
    let mut have: HashSet<i64> = HashSet::new();
    for r in first {
        if chosen.len() < room && limits.take(r) {
            have.insert(r.id);
            chosen.push(r);
        }
    }
    for more in 0..=loosen {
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
            artists: seed.counted().map(|n| (n, 1)).collect(),
            albums: HashMap::from([(seed.album, 1)]),
            songs: HashSet::from([seed.song]),
        }
    }

    fn count_existing(&mut self, r: &Row) {
        self.songs.insert(r.song);
        r.counted().for_each(|n| *self.artists.entry(n).or_default() += 1);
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
            || r.counted().any(|n| full(n, self.opts.max_per_artist, &self.artists))
            || full(r.album, self.opts.max_per_album, &self.albums)
        {
            return false;
        }
        self.count_existing(r);
        true
    }
}

/// Best first, but no artist twice in a row while another one is left.
fn spread<'a>(seed: &'a Row, chosen: Vec<&'a Row>) -> Vec<&'a Row> {
    let mut left: VecDeque<&Row> = chosen.into();
    let mut out: Vec<&Row> = Vec::with_capacity(left.len());
    let mut last = seed;
    while !left.is_empty() {
        let at = left
            .iter()
            .position(|r| !r.counts_with(last))
            .unwrap_or(0);
        if let Some(next) = left.remove(at) {
            last = next;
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
