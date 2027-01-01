//! The points. Measured by `tests/fits.rs`, see `docs/more-like-this.md`.
use crate::index::{log2, Library, Near, Row};
use crate::key::is_umbrella;
use crate::{Context, Why};
use std::collections::{HashMap, HashSet};

/// The least points of fit a song needs to be in a list.
pub const MIN_SCORE: u32 = 150;
/// An artist somebody calls similar to the seed's comes before all that only tags say.
const ALIKE: f32 = 2000.0;
/// One similar to a similar one.
const NEAR_ALIKE: f32 = 900.0;
/// What a place further down in the answer costs, and at most.
const PLACE: f32 = 25.0;
const PLACES: usize = 20;
/// Taken from an artist two steps away whose genres are known and are others.
const DISAGREES: f32 = 400.0;
const GENRE: f32 = 1000.0;
/// Genres less near than this disagree.
const NEAR: f32 = 0.1;
/// A genre with fewer points is not worth naming.
const GENRE_NAMED: f32 = 30.0;
/// This share of a song's own and its artist's tags is enough to be sure of a genre (a song's own tag is 0.4).
const SURE: f32 = 0.4;
const SAME_ARTIST: f32 = 300.0;
const SOUNDS: f32 = 600.0;
/// The most a nearness from outside says, and the points of the nearest.
const NEARNESS_MOST: u32 = 1000;
const NEARNESS: f32 = 600.0;
const PLAYLIST: f32 = 500.0;
/// A longer playlist says nothing about who fits whom.
const PLAYLIST_SONGS: usize = 300;
const SHARED_ALBUM: f32 = 500.0;
/// So much shared album says everything there is to say.
const SHARED_ALBUM_FULL: f32 = 1.0;
const COMPOSER: f32 = 200.0;
const LABEL: f32 = 100.0;
const TOGETHER_EACH: f32 = 120.0;
const TOGETHER_MAX_TIMES: u32 = 3;
/// For an artist of whom the listener has many albums.
const MANY_ALBUMS: f32 = 80.0;
const ALBUMS_FULL: f32 = 3.46;
/// For a song played 31 times or more, less for fewer.
pub const PLAYED: f32 = 150.0;
const PLAYED_FULL: f32 = 5.0;
const LIKED: f32 = 150.0;
const RATED_HIGH: f32 = 100.0;
const RATED_LOW: f32 = 300.0;
/// A live recording or a remix, where the song itself would do.
const EDITION: f32 = 120.0;
/// More reasons than this are not read.
const MAX_WHY: usize = 2;

/// What of the seed the scoring needs, worked out once.
pub struct Seed<'a> {
    lib: &'a Library,
    ctx: &'a Context,
    row: &'a Row,
    pub(crate) genres: Vec<f32>,
    /// For each group of the library how near its genres are and how much that says, 0 to 1.
    pub(crate) near: Vec<f32>,
    /// Whether each group has a genre that says something.
    known: Vec<bool>,
    mates: HashMap<u32, (f32, u32)>,
    pub(crate) alike: HashMap<u32, Near>,
    /// The genres taken from the similar artists or from guests, because the seed has none that says anything.
    learned: Vec<u32>,
    /// The artists on playlists with the seed's: how much that says, and which list.
    listed: HashMap<u32, (f32, usize)>,
    /// The songs of these lists.
    listed_songs: HashSet<i64>,
    sounds: HashMap<i64, usize>,
    /// Nearness from outside, by song.
    near_by: HashMap<i64, u32>,
}

impl<'a> Seed<'a> {
    pub fn new(lib: &'a Library, row: &'a Row, ctx: &'a Context) -> Self {
        let artist = row.artist();
        let alike = lib.alike(artist, &ctx.alike);
        let own = &lib.groups[row.group as usize];
        // Nothing but "Rock" on the seed and its artist: then what the similar artists play says more.
        let mut learned = if own.norm > 0.0 { None } else { lib.genres_of(alike.iter().filter(|a| a.1.via == 0).map(|a| *a.0)) };
        // No genre at all, on no record of the artist: then who sings with the artist says something.
        let guests = if own.base.is_empty() { lib.guests(row) } else { Default::default() };
        if learned.is_none() {
            learned = lib.genres_of_guests(guests.keys().copied());
        }
        let own = learned.as_ref().unwrap_or(own);
        let genres = lib.related(own, row);
        // How sure a genre is: one tag on one of ten records says little about the other nine.
        let sure = |base: &[(u32, f32)]| {
            let w: f32 = base.iter().filter(|b| lib.says[b.0 as usize] > 0.0).map(|b| b.1).sum();
            (w / SURE).min(1.0)
        };
        let seed_sure = sure(&own.base);
        let near = lib
            .groups
            .iter()
            .map(|g| {
                // As near as the genres are, and as much as they say in this library.
                let says: f32 = g.base.iter().map(|&(x, w)| w * lib.rarity[x as usize] * genres[x as usize] * lib.says[x as usize]).sum();
                if g.norm > 0.0 {
                    says / g.norm * sure(&g.base).min(seed_sure)
                } else {
                    0.0
                }
            })
            .collect();
        let mut mates = if artist == 0 { HashMap::new() } else { lib.album_mates(row.act, artist) };
        // One who plays something else is a guest, and says nothing about the song.
        let plays = |a: u32| learned.as_ref().is_some_and(|l| lib.artists[a as usize].genres.iter().any(|g| l.genres.contains(&g.0)));
        for (guest, on) in guests.into_iter().filter(|g| plays(g.0)) {
            mates.entry(guest).or_insert(on);
        }
        let (listed, listed_songs) = listed(lib, row, ctx);
        Seed {
            lib,
            ctx,
            row,
            genres,
            near,
            known: lib.groups.iter().map(|g| g.norm > 0.0).collect(),
            mates,
            alike,
            learned: learned.map(|g| g.genres).unwrap_or_default(),
            listed,
            listed_songs,
            sounds: ctx.sounds_like.iter().enumerate().map(|(at, &id)| (id, at)).collect(),
            near_by: ctx.nearness.iter().map(|(&id, &n)| (id, n.min(NEARNESS_MOST))).collect(),
        }
    }

    /// Points of fit without likes, ratings, plays and albums, or `None` under the bar; then the points in all.
    pub fn score(&self, r: &Row, min: u32) -> Option<u32> {
        let mut fit = 0.0;
        self.parts(r, &mut |points, _| fit += points);
        // A song that fits by nothing is never chosen, whatever the bar: it would have no reason.
        if fit < min.max(1) as f32 {
            return None;
        }
        let albums = self.lib.artists[r.artist() as usize].albums.len();
        fit += MANY_ALBUMS * (log2(1.0 + albums as f32) / ALBUMS_FULL).min(1.0);
        fit += PLAYED * (log2(1.0 + r.plays as f32) / PLAYED_FULL).min(1.0);
        if r.liked {
            fit += LIKED;
        }
        match r.rating {
            4..=5 => fit += RATED_HIGH,
            1..=2 => fit -= RATED_LOW,
            _ => {}
        }
        if r.edition && !self.row.edition {
            fit -= EDITION;
        }
        Some(fit.max(1.0) as u32)
    }

    /// The reasons of a song that was chosen, the strongest first.
    pub fn why(&self, r: &Row) -> Vec<Why> {
        let mut parts: Vec<(f32, Part)> = Vec::new();
        self.parts(r, &mut |points, part| parts.push((points, part)));
        parts.sort_by(|a, b| b.0.total_cmp(&a.0));
        let alone = parts.len() == 1;
        let worth = |p: &(f32, Part)| alone || !matches!(p.1, Part::Genre) || p.0 >= GENRE_NAMED;
        let mut why: Vec<Why> = parts.into_iter().filter(worth).filter_map(|p| self.name(r, p.1)).take(MAX_WHY).collect();
        if r.liked {
            why.push(Why::Liked);
        }
        if (4..=5).contains(&r.rating) {
            why.push(Why::Rated(r.rating));
        }
        why
    }

    fn parts(&self, r: &Row, add: &mut dyn FnMut(f32, Part)) {
        let artist = r.artist();
        let near = self.near[r.group as usize];
        if self.lib.same_artist(r, self.row) {
            add(SAME_ARTIST, Part::Artist);
        } else {
            if let Some(n) = self.alike.get(&artist) {
                let place = PLACE * n.place.min(PLACES) as f32;
                let other = near < NEAR && self.known[r.group as usize] && self.known[self.row.group as usize];
                add(
                    match (n.via, other) {
                        (0, _) => ALIKE - place,
                        (_, true) => NEAR_ALIKE - DISAGREES - place / 2.0,
                        _ => NEAR_ALIKE - place / 2.0,
                    },
                    Part::Alike,
                );
            }
            if let Some(&(says, list)) = self.listed.get(&artist) {
                let itself = if self.listed_songs.contains(&r.id) { 1.0 } else { 0.5 };
                add(PLAYLIST * says.min(1.0) * itself, Part::Playlist(list));
            }
            if let Some(&(says, album)) = self.mates.get(&artist) {
                add(SHARED_ALBUM * (says / SHARED_ALBUM_FULL).min(1.0), Part::Album(album));
            }
            let common = (self.lib.whole / 50).max(20) as u32;
            let same = |c: &&u32| self.row.composers.contains(c) && self.lib.composer_songs[**c as usize] <= common;
            // Who wrote both says nothing against what the genres say: a reggae song is no jazz.
            if let Some(&c) = r.composers.iter().find(same).filter(|_| !self.strange(r)) {
                add(COMPOSER, Part::Composer(c));
            }
        }
        if near > 0.0 {
            add(GENRE * near, Part::Genre);
        }
        if let Some(&place) = self.sounds.get(&r.id) {
            add(SOUNDS / (1.0 + place as f32 / 50.0), Part::Sounds);
        }
        if let Some(&n) = self.near_by.get(&r.id).filter(|&&n| n > 0) {
            add(NEARNESS * n as f32 / NEARNESS_MOST as f32, Part::Sounds);
        }
        if let Some(&n) = self.ctx.played_together.get(&r.id).filter(|&&n| n > 0) {
            add(TOGETHER_EACH * n.min(TOGETHER_MAX_TIMES) as f32, Part::Together(n));
        }
        if r.label != 0 && r.label == self.row.label {
            add(LABEL, Part::Label(r.label));
        }
    }

    /// Whether both songs have a genre that is no broad one, and none in common or near.
    fn strange(&self, r: &Row) -> bool {
        let base = |r: &Row| &self.lib.groups[r.group as usize].base;
        let exact = |r: &Row| base(r).iter().any(|g| !is_umbrella(&self.lib.genre_names.shown[g.0 as usize]));
        self.near[r.group as usize] < NEAR && exact(r) && exact(self.row) && !base(r).iter().any(|g| base(self.row).iter().any(|s| s.0 == g.0))
    }

    /// What the listener or somebody outside the library says of the two songs, however little: played together, artists on
    /// one playlist, artists alike. 0 for a song of which only tags say something.
    pub fn tie(&self, r: &Row) -> u32 {
        let mut points = 0.0;
        self.parts(r, &mut |p, part| {
            if matches!(part, Part::Alike | Part::Playlist(_) | Part::Sounds | Part::Together(_)) {
                points += p;
            }
        });
        points as u32
    }

    /// The genres taken from the similar artists or from guests.
    pub fn learned(&self) -> &[u32] {
        &self.learned
    }

    fn name(&self, r: &Row, part: Part) -> Option<Why> {
        let lib = self.lib;
        let artist = |a: u32| lib.artist_names.shown[a as usize].clone();
        Some(match part {
            Part::Artist => Why::SameArtist,
            Part::Alike => {
                let n = self.alike.get(&r.artist())?;
                let (to, source) = (artist(self.row.artist()), n.source.clone());
                if n.via == 0 {
                    Why::SimilarArtist { to, source }
                } else {
                    Why::NearArtist { via: artist(n.via), to, source }
                }
            }
            Part::Playlist(at) => Why::Playlist(crate::key::plain(crate::key::clip(&self.ctx.playlists[at].name))),
            Part::Sounds => Why::SoundsLike,
            Part::Album(a) => Why::SharedAlbum(lib.album_names.shown[a as usize].clone()),
            Part::Composer(c) => Why::SameComposer(lib.composer_names.shown[c as usize].clone()),
            Part::Label(l) => Why::SameLabel(lib.label_names.shown[l as usize].clone()),
            Part::Together(n) => Why::PlayedTogether(n),
            Part::Genre => return self.genre(r),
        })
    }

    /// The genre that says most: one of the song that the seed or its artist has, else one of the song's
    /// own that is near, else one its artist plays.
    fn genre(&self, r: &Row) -> Option<Why> {
        let g = &self.lib.groups[r.group as usize];
        let own = &self.lib.groups[self.row.group as usize].base;
        let points = |x: u32| self.genres[x as usize] * self.lib.rarity[x as usize];
        let best = |it: &mut dyn Iterator<Item = (u32, f32)>| {
            it.filter(|p| p.1 > 0.0)
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
                .map(|p| p.0)
        };
        let shown = |x: u32| self.lib.genre_names.shown[x as usize].clone();
        if let Some(x) = best(&mut g.base.iter().filter(|b| self.learned.contains(&b.0)).map(|&(x, w)| (x, w * points(x)))) {
            return Some(Why::AlikeGenre(shown(x)));
        }
        if let Some(x) = best(&mut g.genres.iter().filter(|x| own.iter().any(|o| o.0 == **x)).map(|&x| (x, points(x)))) {
            return Some(Why::SameGenre(shown(x)));
        }
        if let Some(x) = best(&mut g.genres.iter().map(|&x| (x, points(x)))) {
            return Some(Why::NearGenre(shown(x)));
        }
        best(&mut g.base.iter().map(|&(x, w)| (x, w * points(x)))).map(|x| Why::ArtistGenre(shown(x)))
    }
}

type Listed = (HashMap<u32, (f32, usize)>, HashSet<i64>);

/// Who is on the listener's playlists together with the seed's artist. A short list says more.
fn listed(lib: &Library, seed: &Row, ctx: &Context) -> Listed {
    let (mut artists, mut songs): Listed = Default::default();
    if seed.artist() == 0 {
        return (artists, songs);
    }
    for (at, list) in ctx.playlists.iter().enumerate().filter(|(_, l)| l.songs.len() <= PLAYLIST_SONGS) {
        let rows: Vec<&Row> = list.songs.iter().filter_map(|id| lib.by_id.get(id)).map(|&i| &lib.rows[i]).collect();
        if !rows.iter().any(|r| r.artist() == seed.artist() && !lib.only_namesakes(r, seed)) {
            continue;
        }
        let on: HashSet<u32> = rows.iter().map(|r| r.artist()).filter(|&a| a != 0).collect();
        let says = (3.0 / log2(2.0 + on.len() as f32)).min(1.0);
        songs.extend(rows.iter().map(|r| r.id));
        for a in on.into_iter().filter(|&a| a != seed.artist()) {
            let m = artists.entry(a).or_insert((0.0, at));
            m.0 += says;
        }
    }
    (artists, songs)
}

/// One part of a score, before it is put into words.
#[derive(Clone, Copy)]
pub enum Part {
    Artist,
    Alike,
    Playlist(usize),
    Sounds,
    Album(u32),
    Composer(u32),
    Genre,
    Together(u32),
    Label(u32),
}
