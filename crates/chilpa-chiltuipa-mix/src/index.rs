//! The library, read once: names as numbers, and for every artist which genres its songs carry.
use crate::key::{
    album_artist, artist_key, clip, credit, credited, credits, genre_key, genre_words, is_edition, is_no_genre, is_nobody, is_seasonal, is_umbrella, leaders, norm, plain, song_key,
    MAX_NAMES,
};
use crate::{Alike, Kind, Track};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// How much of a song's genre vector is its own tags; the rest is its artist's.
/// Tags of one song are coarse ("Rock"), those of an artist's songs together less so.
const OWN: f32 = 0.4;
/// More similar artists than this are not read from a plug-in.
const MAX_SIMILAR: usize = 1000;
/// An album with more artists than this says nothing about who fits whom.
const MAX_ALBUM_ARTISTS: usize = 30;

/// An artist said to sound like the seed's.
#[derive(Clone)]
pub struct Near {
    /// 0 when it is named beside the seed's artist itself, else the artist between them.
    pub via: u32,
    /// The place in the answer, 0 for the nearest.
    pub place: usize,
    pub source: String,
}

/// Names as numbers. Zero is "not known".
pub struct Names {
    map: HashMap<String, u32>,
    pub shown: Vec<String>,
}

impl Names {
    fn new() -> Self {
        Names {
            map: HashMap::from([(String::new(), 0)]),
            shown: vec![String::new()],
        }
    }

    fn add(&mut self, key: String, shown: &str) -> u32 {
        let next = self.shown.len() as u32;
        let n = *self.map.entry(key).or_insert(next);
        if n == next {
            self.shown.push(plain(shown));
        }
        n
    }

    /// Another spelling of a name that is already there.
    fn also(&mut self, key: String, n: u32) {
        self.map.entry(key).or_insert(n);
    }

    pub fn find(&self, key: &str) -> Option<u32> {
        self.map.get(key).copied().filter(|&n| n != 0)
    }

    /// Takes in the names of another list. What comes back says, for each number there, the number here.
    /// `also` gives the other keys a shown name may stand under here.
    fn take_in(&mut self, other: &Names, also: fn(&str) -> Vec<String>) -> Vec<u32> {
        let mut keys: Vec<Vec<&String>> = vec![Vec::new(); other.shown.len()];
        for (key, &n) in &other.map {
            keys[n as usize].push(key);
        }
        let mut here = vec![0; other.shown.len()];
        for (n, (keys, shown)) in keys.iter_mut().zip(&other.shown).enumerate().skip(1) {
            keys.sort_unstable();
            let known = keys.iter().find_map(|k| self.find(k)).or_else(|| also(shown).iter().find_map(|k| self.find(k)));
            here[n] = known.unwrap_or_else(|| self.add(keys[0].clone(), shown));
            for key in keys {
                self.also(key.clone(), here[n]);
            }
        }
        here
    }
}

pub struct Row {
    pub id: i64,
    /// The first is the main one. Empty when the file names nobody.
    pub artists: Vec<u32>,
    /// The artist of its album. 0 when that is nobody or many (a sampler).
    pub owner: u32,
    /// Which of those who share the name of its main artist it is by, and the same for `owner`: a number of its own
    /// ([`split_names`]), or the name's when nobody shares it or the tags do not tell.
    pub act: u32,
    pub owner_act: u32,
    pub album: u32,
    pub song: u32,
    pub group: u32,
    pub composers: Vec<u32>,
    pub label: u32,
    pub kind: Kind,
    pub seasonal: bool,
    /// A live recording, a demo, a remix: the song as it is known comes first.
    pub edition: bool,
    pub liked: bool,
    pub rating: u8,
    pub plays: u32,
    pub hours_since_played: Option<u32>,
    pub year: Option<i32>,
}

impl Row {
    pub fn artist(&self) -> u32 {
        self.artists.first().copied().unwrap_or(0)
    }

    /// The names it counts under for the limits: its main artist and the artist of its album. The songs of one
    /// album often name the musicians, in an order of their own on each. Nothing when both are not known.
    pub fn counted(&self) -> impl Iterator<Item = u32> {
        let (artist, owner) = (self.artist(), self.owner);
        [artist, if owner == artist { 0 } else { owner }].into_iter().filter(|&n| n != 0)
    }

    /// Whether both count under one name.
    pub fn counts_with(&self, other: &Row) -> bool {
        self.counted().any(|a| other.counted().any(|b| a == b))
    }

    /// Whether an artist of the one, or of its album, is one of the other.
    pub fn same_artist(&self, other: &Row) -> bool {
        self.artists.iter().any(|a| other.artists.contains(a) || *a == other.owner)
            || self.owner != 0 && (self.owner == other.owner || other.artists.contains(&self.owner))
    }

    pub fn decade(&self) -> Option<i32> {
        self.year.map(|y| y.div_euclid(10) * 10)
    }
}

/// Songs of one artist with the same genres; they share one vector.
pub struct Group {
    pub genres: Vec<u32>,
    /// Genre and weight, by genre, before rarity.
    pub base: Vec<(u32, f32)>,
    /// Length of the vector with rarity.
    pub norm: f32,
}

#[derive(Default)]
pub struct Artist {
    /// Genre and the share of the artist's songs that carry it, by genre.
    pub genres: Vec<(u32, f32)>,
    pub albums: BTreeSet<u32>,
}

/// A library made ready for [`Library::mix`]. Build it once and keep it: a list
/// from it takes milliseconds. Build it again when the library changed.
pub struct Library {
    pub(crate) rows: Vec<Row>,
    pub(crate) by_id: HashMap<i64, usize>,
    pub(crate) groups: Vec<Group>,
    /// By name, and after the names those that [`split_names`] found under one name.
    pub(crate) artists: Vec<Artist>,
    /// The places in `artists` of those who share a name.
    pub(crate) namesakes: HashMap<u32, Range<u32>>,
    pub(crate) artist_names: Names,
    pub(crate) genre_names: Names,
    pub(crate) composer_names: Names,
    pub(crate) label_names: Names,
    pub(crate) album_names: Names,
    pub(crate) song_names: Names,
    /// The artists on each album, empty when it is not a shared one.
    pub(crate) album_artists: Vec<Vec<u32>>,
    /// What a genre says, by how few artists have it. Zero for one that much of the library carries.
    pub(crate) rarity: Vec<f32>,
    /// From 0 (as good as every song has it) to 1 (few have it).
    pub(crate) says: Vec<f32>,
    /// For each genre the sum of the squared shares over all artists.
    pub(crate) weight: Vec<f32>,
    pub(crate) composer_songs: Vec<u32>,
    pub(crate) genre_words: Vec<Vec<String>>,
}

/// The logarithm to base 2 from plain multiplications, so that every machine
/// gives the same bits. For 1 and above; below that zero.
pub fn log2(x: f32) -> f32 {
    let mut x = x;
    let mut r = 0.0;
    if !x.is_finite() || x <= 1.0 {
        return 0.0;
    }
    while x >= 2.0 {
        x /= 2.0;
        r += 1.0;
    }
    let mut bit = 0.5;
    for _ in 0..16 {
        x *= x;
        if x >= 2.0 {
            x /= 2.0;
            r += bit;
        }
        bit /= 2.0;
    }
    r
}

impl Library {
    pub fn new(tracks: &[Track]) -> Self {
        let (mut artist_names, mut genre_names, mut composer_names) =
            (Names::new(), Names::new(), Names::new());
        let (mut label_names, mut album_names, mut song_names) =
            (Names::new(), Names::new(), Names::new());
        let mut rows: Vec<Row> = Vec::with_capacity(tracks.len());
        let mut by_id = HashMap::with_capacity(tracks.len());
        let mut group_of: HashMap<(u32, Vec<u32>), u32> = HashMap::new();
        let mut group_keys: Vec<(u32, Vec<u32>)> = Vec::new();
        let credit = |t: &Track| credit(&t.artist, &t.album_artist).to_string();
        let credited: HashMap<String, Vec<String>> = tracks
            .iter()
            .map(credit)
            .collect::<HashSet<_>>()
            .into_iter()
            .map(|c| (c.clone(), credits(&c).into_iter().filter(|a| !is_nobody(a)).collect()))
            .collect();
        let owners: HashMap<&str, Option<String>> = tracks
            .iter()
            .map(|t| clip(&t.album_artist))
            .collect::<HashSet<_>>()
            .into_iter()
            .map(|o| (o, album_artist(o)))
            .collect();
        let known: HashSet<String> = credited.values().flatten().chain(owners.values().flatten()).map(|a| artist_key(a)).collect();
        for t in tracks {
            if by_id.contains_key(&t.id) {
                continue;
            }
            by_id.insert(t.id, rows.len());
            // The album's artist only where the song names nobody: "Various Artists" is no artist.
            let credit = credit(t);
            let mut artists: Vec<u32> = Vec::new();
            for name in &credited[&credit] {
                let n = number_artist(&mut artist_names, name, &known);
                if !artists.contains(&n) {
                    artists.push(n);
                }
            }
            let artist = artists.first().copied().unwrap_or(0);
            let tagged: Vec<String> = t
                .genres
                .iter()
                .take(MAX_NAMES)
                .map(|g| clip(g).to_string())
                .collect();
            let mut genres: Vec<u32> = tagged
                .iter()
                .map(|g| (genre_key(g), g))
                .filter(|(k, _)| !is_no_genre(k))
                .map(|(k, g)| genre_names.add(k, g))
                .collect();
            genres.sort_unstable();
            genres.dedup();
            let title = song_key(clip(&t.title));
            let album = norm(clip(&t.album));
            let owner = clip(&t.album_artist);
            // Without one the first artist of the song: a guest on one song does not make another album.
            let owner = if norm(owner).is_empty() {
                credited[&credit].first().map_or(credit.as_str(), String::as_str)
            } else {
                owner
            };
            let group = *group_of.entry((artist, genres)).or_insert_with_key(|k| {
                group_keys.push(k.clone());
                group_keys.len() as u32 - 1
            });
            rows.push(Row {
                id: t.id,
                album: if album.is_empty() {
                    0
                } else {
                    album_names.add(format!("{}/{album}", artist_key(owner)), clip(&t.album))
                },
                song: if title.is_empty() {
                    0
                } else {
                    song_names.add(format!("{artist}/{title}"), "")
                },
                group,
                composers: t
                    .composers
                    .iter()
                    .take(MAX_NAMES)
                    .map(|c| clip(c))
                    .map(|c| composer_names.add(norm(c), c))
                    .filter(|&c| c != 0)
                    .collect(),
                label: label_names.add(norm(clip(&t.label)), clip(&t.label)),
                kind: t.kind,
                seasonal: is_seasonal(clip(&t.title), &tagged),
                edition: is_edition(clip(&t.title)),
                plays: t.plays,
                liked: t.liked,
                rating: t.rating,
                hours_since_played: t.hours_since_played,
                year: t.year.filter(|&y| y > 0),
                act: artist,
                artists,
                owner: 0,
                owner_act: 0,
            });
        }
        // After all songs, so that a name is shown as the songs spell it where they do.
        let mut at = 0;
        for t in tracks {
            // Not the later rows with an id that was there.
            if by_id[&t.id] != at {
                continue;
            }
            if let Some(name) = &owners[clip(&t.album_artist)] {
                rows[at].owner = number_artist(&mut artist_names, name, &known);
                rows[at].owner_act = rows[at].owner;
            }
            at += 1;
        }
        let names = artist_names.shown.len();
        let genre_words: Vec<Vec<String>> = genre_names.shown.iter().map(|g| genre_words(g)).collect();
        let mut artists = read_artists(&rows, &group_keys, names, Row::artist);
        let namesakes = split_names(&mut rows, &group_keys, &artists, &genre_names, &genre_words);
        let all = namesakes.values().map(|r| r.end as usize).max().unwrap_or(names);
        // Of those who share a name each has the genres of its own records.
        let part = |act: u32| if act as usize >= names { act } else { 0 };
        artists.extend(read_artists(&rows, &group_keys, all, |r| part(r.act)).drain(names..));
        for r in rows.iter_mut().filter(|r| r.act as usize >= names) {
            r.group = *group_of.entry((r.act, group_keys[r.group as usize].1.clone())).or_insert_with_key(|k| {
                group_keys.push(k.clone());
                group_keys.len() as u32 - 1
            });
        }
        // A song without a genre whose artist has none either (a list of musicians that no other song has)
        // takes what the other songs on the albums of its album artist carry.
        let mut by_owner = read_artists(&rows, &group_keys, names, |r| r.owner);
        by_owner.extend(read_artists(&rows, &group_keys, all, |r| part(r.owner_act)).drain(names..));
        let own_groups = group_keys.len();
        let mut lent: HashMap<u32, u32> = HashMap::new();
        for r in &mut rows {
            let bare = group_keys[r.group as usize].1.is_empty() && artists[r.act as usize].genres.is_empty();
            if bare && !by_owner[r.owner_act as usize].genres.is_empty() {
                let owner = r.owner_act;
                r.group = *lent.entry(owner).or_insert_with(|| {
                    group_keys.push((owner, Vec::new()));
                    group_keys.len() as u32 - 1
                });
            }
        }
        let says = coverage(&rows, &group_keys, &genre_names);
        let (rarity, weight) = read_genres(&artists[..names], &says);
        let groups = group_keys
            .into_iter()
            .enumerate()
            .map(|(at, (artist, genres))| group(artist, genres, if at < own_groups { &artists } else { &by_owner }, &rarity))
            .collect();
        let mut on_album = vec![BTreeSet::new(); album_names.shown.len()];
        let mut composer_songs = vec![0; composer_names.shown.len()];
        for r in &rows {
            on_album[r.album as usize].extend(r.artists.first());
            r.composers
                .iter()
                .for_each(|&c| composer_songs[c as usize] += 1);
        }
        on_album[0].clear();
        let album_artists = on_album
            .into_iter()
            .map(|a| {
                if (2..=MAX_ALBUM_ARTISTS).contains(&a.len()) {
                    a.into_iter().collect()
                } else {
                    Vec::new()
                }
            })
            .collect();
        Library {
            rows,
            by_id,
            groups,
            artists,
            namesakes,
            artist_names,
            genre_names,
            composer_names,
            label_names,
            album_names,
            song_names,
            album_artists,
            rarity,
            says,
            weight,
            composer_songs,
            genre_words,
        }
    }

    /// The id of a song of this library that is the same recording as one it does not hold: the same
    /// artist and the same title, whatever the edition says after it. For a copy that is kept out of
    /// the library behind a preferred one.
    pub fn same_song(&self, title: &str, artist: &str, album_artist: &str) -> Option<i64> {
        let first = credited(artist, album_artist).into_iter().next()?;
        let (artist, title) = (self.number(&first), song_key(clip(title)));
        if artist == 0 || title.is_empty() {
            return None;
        }
        let song = self.song_names.find(&format!("{artist}/{title}"))?;
        self.rows.iter().find(|r| r.song == song).map(|r| r.id)
    }

    /// Whether the song with this id is in it.
    pub fn contains(&self, id: i64) -> bool {
        self.by_id.contains_key(&id)
    }

    /// Whether an artist of that name is in it, in any spelling.
    pub fn has_artist(&self, name: &str) -> bool {
        self.number(name) != 0
    }

    /// How many songs it holds.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// The number of an artist. "A & The Band" is A where the library has A alone.
fn number_artist(names: &mut Names, name: &str, known: &HashSet<String>) -> u32 {
    let key = artist_key(name);
    let leader = leaders(name).into_iter().find(|k| known.contains(k)).unwrap_or_else(|| key.clone());
    let n = names.add(leader, name);
    names.also(key, n);
    n
}

/// What the songs of each artist carry; `who` says whose a song is.
fn read_artists(rows: &[Row], groups: &[(u32, Vec<u32>)], n: usize, who: impl Fn(&Row) -> u32) -> Vec<Artist> {
    let mut artists: Vec<Artist> = (0..n).map(|_| Artist::default()).collect();
    let mut tagged = vec![0u32; n];
    let mut counts: Vec<BTreeMap<u32, u32>> = vec![BTreeMap::new(); n];
    // Copies of the same recording count once per artist, taking the union of their genres.
    let mut by_song: HashMap<(usize, u32), BTreeSet<u32>> = HashMap::new();
    for r in rows.iter().filter(|r| who(r) != 0) {
        let a = who(r) as usize;
        if r.album != 0 {
            artists[a].albums.insert(r.album);
        }
        let genres = &groups[r.group as usize].1;
        if r.song == 0 {
            tagged[a] += u32::from(!genres.is_empty());
            genres.iter().for_each(|&g| *counts[a].entry(g).or_default() += 1);
        } else {
            by_song.entry((a, r.song)).or_default().extend(genres.iter().copied());
        }
    }
    for ((a, _), genres) in by_song {
        tagged[a] += u32::from(!genres.is_empty());
        genres.into_iter().for_each(|g| *counts[a].entry(g).or_default() += 1);
    }
    for (a, artist) in artists.iter_mut().enumerate() {
        artist.genres = counts[a]
            .iter()
            .map(|(&g, &c)| (g, c as f32 / tagged[a] as f32))
            .collect();
        // The genres most of its songs carry; hundreds at one artist say nothing.
        artist
            .genres
            .sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        artist.genres.truncate(MAX_NAMES);
        artist.genres.sort_unstable_by_key(|g| g.0);
    }
    artists
}

/// Whether artists other than `but` tie two genres together: two at least carry both, and a fifth of those who carry the
/// rarer one. `held` is who carries each genre, in order. `counted` keeps how many carry both of a pair that many
/// carry, so that a large library counts it once and not again for each name.
fn tied(held: &[Vec<u32>], counted: &mut HashMap<(u32, u32), usize>, x: u32, y: u32, but: u32) -> bool {
    const MANY: usize = 16;
    let pair = (x.min(y), x.max(y));
    let (x, y) = (&held[x as usize], &held[y as usize]);
    let (few, many) = if x.len() <= y.len() { (x, y) } else { (y, x) };
    let count = || few.iter().filter(|a| many.binary_search(a).is_ok()).count();
    let both = if few.len() < MANY { count() } else { *counted.entry(pair).or_insert_with(count) };
    let has = |of: &[u32]| of.binary_search(&but).is_ok();
    enough(both - usize::from(has(few) && has(many)), few.len() - usize::from(has(few)))
}

fn enough(both: usize, of: usize) -> bool {
    both >= 2 && both * 5 >= of
}

/// Two artists can have one name, and only their genres tell them apart. The records of a name are by one artist when
/// they share a genre, when one genre is a kind of the other ("Hard Rock" is "Rock"), or when most genres of the one are
/// tied to a genre of the other by the rest of the library: "Rock" and "Metal" are, "Rock" and "Rap" are not. So a song
/// tagged "Rock" keeps the "Metal" of its artist's other records, and does not take the "Rap" of a namesake.
/// Sets `act` and `owner_act` of the rows, and returns the numbers given out for each name that was split.
fn split_names(rows: &mut [Row], groups: &[(u32, Vec<u32>)], artists: &[Artist], names: &Names, words: &[Vec<String>]) -> HashMap<u32, Range<u32>> {
    let mut held: Vec<Vec<u32>> = vec![Vec::new(); names.shown.len()];
    for (a, artist) in artists.iter().enumerate() {
        artist.genres.iter().for_each(|g| held[g.0 as usize].push(a as u32));
    }
    let mut songs: Vec<Vec<usize>> = vec![Vec::new(); artists.len()];
    for (at, r) in rows.iter().enumerate() {
        r.counted().for_each(|n| songs[n as usize].push(at));
    }
    let keys: Vec<String> = names.shown.iter().map(|g| genre_key(g)).collect();
    let kind_of = |x: u32, y: u32| {
        let (x, y) = (x as usize, y as usize);
        let (short, long) = if keys[x].len() <= keys[y].len() { (&keys[x], &keys[y]) } else { (&keys[y], &keys[x]) };
        short.chars().count() >= 3 && long.ends_with(short.as_str()) || words[x].iter().any(|w| words[y].contains(w))
    };
    let mut counted = HashMap::new();
    let mut next = artists.len() as u32;
    let mut split = HashMap::new();
    for (name, songs) in songs.iter().enumerate().skip(1) {
        // A record is an album; a song that names none stands alone.
        let record = |at: usize| (rows[at].album, if rows[at].album == 0 { at } else { 0 });
        let mut records: BTreeMap<(u32, usize), BTreeSet<u32>> = BTreeMap::new();
        for &at in songs {
            records.entry(record(at)).or_default().extend(&groups[rows[at].group as usize].1);
        }
        // Each genre with the number of the part it is in.
        let mut part: BTreeMap<u32, u32> = records.values().flatten().map(|&g| (g, g)).collect();
        // Hundreds of genres at one name say nothing.
        if part.len() < 2 || part.len() > MAX_NAMES {
            continue;
        }
        let join = |part: &mut BTreeMap<u32, u32>, x: u32, y: u32| {
            let (x, y) = (part[&x], part[&y]);
            part.values_mut().filter(|p| **p == x.max(y)).for_each(|p| *p = x.min(y));
        };
        for genres in records.values() {
            if let Some(&first) = genres.first() {
                genres.iter().for_each(|&g| join(&mut part, first, g));
            }
        }
        let genres: Vec<u32> = part.keys().copied().collect();
        for (i, &x) in genres.iter().enumerate() {
            for &y in &genres[i + 1..] {
                if part[&x] != part[&y] && kind_of(x, y) {
                    join(&mut part, x, y);
                }
            }
        }
        let mut parts: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        part.iter().for_each(|(&g, &p)| parts.entry(p).or_default().push(g));
        let parts: Vec<Vec<u32>> = parts.into_values().collect();
        let mut most = |of: &[u32], with: &[u32]| of.iter().filter(|&&x| with.iter().any(|&y| tied(&held, &mut counted, x, y, name as u32))).count() * 2 > of.len();
        for (i, one) in parts.iter().enumerate() {
            for other in &parts[i + 1..] {
                if most(one, other) && most(other, one) {
                    join(&mut part, one[0], other[0]);
                }
            }
        }
        let found: BTreeSet<u32> = part.values().copied().collect();
        if found.len() < 2 {
            continue;
        }
        let number: HashMap<u32, u32> = found.into_iter().zip(next..).collect();
        // A song without a genre is with the others of its album. When none of these has one, nobody can tell.
        let acts: Vec<Option<u32>> = songs.iter().map(|&at| records[&record(at)].first().map(|g| number[&part[g]])).collect();
        for (&at, act) in songs.iter().zip(acts) {
            let (r, Some(act)) = (&mut rows[at], act) else { continue };
            if r.artist() == name as u32 {
                r.act = act;
            }
            if r.owner == name as u32 {
                r.owner_act = act;
            }
        }
        split.insert(name as u32, next..next + number.len() as u32);
        next += number.len() as u32;
    }
    split
}

/// What each genre says about a song, by the share of the library's songs that carry it: all where it is
/// a hundredth, nothing from a fifth on. "Rock" and its like count as six times as many songs, whatever
/// this library has of them. Of a genre with fewer than 200 songs a list can hold a good part.
fn coverage(rows: &[Row], groups: &[(u32, Vec<u32>)], names: &Names) -> Vec<f32> {
    const FEW_SONGS: f32 = 200.0;
    let mut songs = vec![0f32; names.shown.len()];
    let mut by_song: HashMap<u32, BTreeSet<u32>> = HashMap::new();
    let mut untitled = 0usize;
    for r in rows {
        let genres = &groups[r.group as usize].1;
        if r.song == 0 {
            untitled += 1;
            genres.iter().for_each(|&g| songs[g as usize] += 1.0);
        } else {
            by_song.entry(r.song).or_default().extend(genres.iter().copied());
        }
    }
    let distinct = by_song.len() + untitled;
    for genres in by_song.into_values() {
        genres.into_iter().for_each(|g| songs[g as usize] += 1.0);
    }
    let all = distinct.max(1) as f32;
    songs
        .iter()
        .zip(&names.shown)
        .map(|(&n, name)| {
            let share = (n - FEW_SONGS).max(0.0) / all * if is_umbrella(name) { 6.0 } else { 1.0 };
            if share <= 0.01 {
                1.0
            } else {
                log2((0.2 / share).max(1.0)) / log2(20.0)
            }
        })
        .collect()
}

/// How rare each genre is among the artists, and its weight for [`Library::related`].
fn read_genres(artists: &[Artist], says: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let n = says.len();
    let (mut held, mut weight) = (vec![0f32; n], vec![0f32; n]);
    for &(g, share) in artists.iter().flat_map(|a| &a.genres) {
        held[g as usize] += share;
        weight[g as usize] += share * share;
    }
    let known = artists.iter().filter(|a| !a.genres.is_empty()).count() as f32;
    (
        held.iter()
            .zip(says)
            .map(|(h, says)| if *says > 0.0 { log2(1.0 + (known + 1.0) / (h + 1.0)) } else { 0.0 })
            .collect(),
        weight,
    )
}

fn group(artist: u32, genres: Vec<u32>, artists: &[Artist], rarity: &[f32]) -> Group {
    let own = match (genres.is_empty(), artist) {
        (true, _) => 0.0,
        (_, 0) => 1.0,
        _ => OWN,
    };
    let mut base: BTreeMap<u32, f32> = genres.iter().map(|&g| (g, own)).collect();
    for &(g, share) in &artists[artist as usize].genres {
        *base.entry(g).or_default() += (1.0 - own) * share;
    }
    let base: Vec<(u32, f32)> = base.into_iter().collect();
    let norm = base
        .iter()
        .map(|&(g, w)| (w * rarity[g as usize]) * (w * rarity[g as usize]))
        .sum::<f32>()
        .sqrt();
    Group { genres, base, norm }
}

impl Library {
    /// The seed's genres with those that the same artists play added: who has
    /// Punk also finds Ska, if this library's artists mix them. Weighted by
    /// rarity, length one, one number for each genre. `seed` is the song they are of: its namesakes tie nothing.
    pub(crate) fn related(&self, group: &Group, seed: &Row) -> Vec<f32> {
        const RELATED: f32 = 0.4;
        /// Keeps a pair seen at one artist only from counting as much as one seen at many.
        const FEW: f32 = 2.0;
        let n = self.rarity.len();
        let mut v = vec![0f32; n];
        for &(x, w) in group.base.iter().filter(|b| self.says[b.0 as usize] > 0.0) {
            let mut both = vec![0f32; n];
            for a in self.players(seed) {
                if let Ok(i) = a.genres.binary_search_by_key(&x, |g| g.0) {
                    a.genres
                        .iter()
                        .for_each(|&(y, share)| both[y as usize] += share * a.genres[i].1);
                }
            }
            for y in 0..n {
                let near =
                    both[y] / ((self.weight[x as usize] + FEW) * (self.weight[y] + FEW)).sqrt();
                v[y] = v[y].max(RELATED * w * near);
            }
        }
        for &(x, w) in &group.base {
            v[x as usize] = v[x as usize].max(w);
        }
        v.iter_mut().zip(&self.rarity).for_each(|(v, r)| *v *= r);
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            v.iter_mut().for_each(|x| *x /= norm);
        }
        v
    }

    /// Every name with what is played under it, and of the names of this song only what the same artist plays.
    fn players<'a>(&'a self, seed: &'a Row) -> impl Iterator<Item = &'a Artist> {
        let names = self.artist_names.shown.len();
        let own = move |n: usize| (n == seed.artist() as usize && seed.act as usize != n) || (n == seed.owner as usize && seed.owner_act as usize != n);
        let parts = [seed.act, if seed.owner_act == seed.act { 0 } else { seed.owner_act }];
        self.artists[..names]
            .iter()
            .enumerate()
            .filter(move |(n, _)| !own(*n))
            .map(|(_, a)| a)
            .chain(parts.into_iter().filter(move |&p| p as usize >= names).map(move |p| &self.artists[p as usize]))
    }

    /// The genres that several artists play beside one of these: a fifth of those who play the rarer one, and two at least.
    pub(crate) fn beside(&self, genres: &HashSet<u32>, seed: &Row) -> HashSet<u32> {
        let mut held: HashMap<u32, usize> = HashMap::new();
        let mut both: HashMap<(u32, u32), usize> = HashMap::new();
        for a in self.players(seed) {
            for &(g, _) in &a.genres {
                *held.entry(g).or_default() += 1;
                for &(x, _) in a.genres.iter().filter(|x| genres.contains(&x.0) && x.0 != g) {
                    *both.entry((x, g)).or_default() += 1;
                }
            }
        }
        both.into_iter().filter(|((x, g), n)| enough(*n, held[x].min(held[g]))).map(|((_, g), _)| g).collect()
    }

    /// Whether an artist of the one is one of the other: the same name, and not two who share it.
    pub(crate) fn same_artist(&self, a: &Row, b: &Row) -> bool {
        a.same_artist(b) && !self.only_namesakes(a, b)
    }

    /// Whether all that two songs have in common is a name that two artists share.
    pub(crate) fn only_namesakes(&self, a: &Row, b: &Row) -> bool {
        if self.namesakes.is_empty() {
            return false;
        }
        let names = |r: &Row| r.artists.iter().copied().chain([r.owner]).filter(|&n| n != 0).collect::<Vec<u32>>();
        let theirs = names(b);
        let mut shared = names(a).into_iter().filter(|n| theirs.contains(n)).peekable();
        shared.peek().is_some() && shared.all(|n| matches!((self.act(a, n), self.act(b, n)), (Some(x), Some(y)) if x != y))
    }

    /// Which of those who share the name is on the song; `None` when nobody shares it or nothing tells.
    fn act(&self, r: &Row, name: u32) -> Option<u32> {
        let parts = self.namesakes.get(&name)?.clone();
        if r.artist() == name || r.owner == name {
            let act = if r.artist() == name { r.act } else { r.owner_act };
            return parts.contains(&act).then_some(act);
        }
        // A guest: who plays a genre of the song.
        let genres = &self.groups[r.group as usize].genres;
        parts.into_iter().find(|&p| self.artists[p as usize].genres.iter().any(|g| genres.contains(&g.0)))
    }

    /// Whom the artist (by its place in `artists`) shares an album with: how much that says, and on which album.
    pub(crate) fn album_mates(&self, artist: u32, name: u32) -> HashMap<u32, (f32, u32)> {
        let mut mates: HashMap<u32, (f32, u32, usize)> = HashMap::new();
        for &album in &self.artists[artist as usize].albums {
            let on = &self.album_artists[album as usize];
            let says = 1.0 / log2(1.0 + on.len() as f32);
            for &a in on.iter().filter(|&&a| a != name) {
                let m = mates.entry(a).or_insert((0.0, album, on.len()));
                m.0 += says;
                if on.len() < m.2 {
                    (m.1, m.2) = (album, on.len());
                }
            }
        }
        mates
            .into_iter()
            .map(|(a, (s, album, _))| (a, (s, album)))
            .collect()
    }

    /// The genres that say something and that several of these artists play, as if they were one song's.
    /// Not as sure as tags of its own.
    pub(crate) fn genres_of(&self, artists: impl Iterator<Item = u32>) -> Option<Group> {
        const LEARNED: f32 = 0.3;
        let mut held: BTreeMap<u32, (f32, usize)> = BTreeMap::new();
        for &(g, share) in artists.flat_map(|a| &self.artists[a as usize].genres).filter(|g| self.says[g.0 as usize] > 0.0) {
            let h = held.entry(g).or_default();
            (h.0, h.1) = (h.0 + share, h.1 + 1);
        }
        held.retain(|_, h| h.1 > 1);
        let all: f32 = held.values().map(|h| h.0).sum();
        let base: Vec<(u32, f32)> = held.iter().map(|(&g, h)| (g, h.0 / all * LEARNED)).collect();
        (!base.is_empty()).then(|| Group { genres: held.into_keys().collect(), base, norm: 1.0 })
    }

    /// The artist of this library with that name, 0 when it has none.
    pub(crate) fn number(&self, name: &str) -> u32 {
        self.artist_names.find(&artist_key(clip(name))).unwrap_or(0)
    }

    /// Who is said to sound like the artist, with the place in the answer: first by the answers about
    /// it and those that name it, then by the answers about these.
    pub(crate) fn alike(&self, artist: u32, answers: &[Alike]) -> HashMap<u32, Near> {
        let answers: Vec<(u32, Vec<u32>, &Alike)> = answers
            .iter()
            .take(MAX_SIMILAR)
            .map(|a| (self.number(&a.artist), a.names.iter().take(MAX_SIMILAR).map(|n| self.number(n)).collect(), a))
            .filter(|a| a.0 != 0)
            .collect();
        let mut near: HashMap<u32, Near> = HashMap::new();
        if artist == 0 {
            return near;
        }
        let put = |near: &mut HashMap<u32, Near>, who: u32, n: Near| {
            if who == 0 || who == artist {
                return;
            }
            let old = near.entry(who).or_insert_with(|| n.clone());
            if n.place < old.place {
                *old = n;
            }
        };
        for (about, names, a) in &answers {
            for (place, &who) in names.iter().enumerate() {
                let n = Near { via: 0, place, source: plain(clip(&a.source)) };
                if *about == artist {
                    put(&mut near, who, n);
                } else if who == artist {
                    put(&mut near, *about, n);
                }
            }
        }
        let first: HashSet<u32> = near.keys().copied().collect();
        for (about, names, a) in answers.iter().filter(|a| first.contains(&a.0)) {
            for (place, &who) in names.iter().enumerate().filter(|n| !first.contains(n.1)) {
                let place = place + near[about].place;
                put(&mut near, who, Near { via: *about, place, source: plain(clip(&a.source)) });
            }
        }
        near
    }
}

impl Library {
    /// Puts one more song in, for one that came after the library was read: a list can start from it at once.
    /// What the songs say together (how rare a genre is, what an artist plays) stays as it was read, except for
    /// an artist or a genre that was not there. A song with an id that is there changes nothing.
    pub fn add(&mut self, track: &Track) {
        if self.contains(track.id) {
            return;
        }
        // Read as a library of its own, so that every rule for a song is in one place; then its numbers become ours.
        let mut one = Library::new(std::slice::from_ref(track));
        let Some(mut row) = one.rows.pop() else { return };
        // Every field by name: a new one does not build until it is said here what its numbers become.
        let Row { id: _, artists: _, owner: _, act: _, owner_act: _, album: _, song: _, group: _, composers: _, label: _, kind: _, seasonal: _, edition: _, plays: _, liked: _, rating: _, hours_since_played: _, year: _ } = &row;
        let was = self.artist_names.shown.len();
        let artists = self.artist_names.take_in(&one.artist_names, leaders);
        let none = |_: &str| Vec::new();
        let genres = self.genre_names.take_in(&one.genre_names, none);
        let composers = self.composer_names.take_in(&one.composer_names, none);
        let labels = self.label_names.take_in(&one.label_names, none);
        let albums = self.album_names.take_in(&one.album_names, none);
        self.more_names(was);
        self.composer_songs.resize(self.composer_names.shown.len(), 0);
        self.album_artists.resize(self.album_names.shown.len(), Vec::new());

        let mut own: Vec<u32> = one.groups[row.group as usize].genres.iter().map(|&g| genres[g as usize]).collect();
        own.sort_unstable();
        own.dedup();
        // A genre that nobody had: as one that a single artist plays.
        let known = self.artists.iter().filter(|a| !a.genres.is_empty()).count() as f32;
        for name in &self.genre_names.shown[self.genre_words.len()..] {
            self.says.push(1.0);
            self.rarity.push(log2(1.0 + (known + 1.0) / 2.0));
            self.weight.push(1.0);
            self.genre_words.push(genre_words(name));
        }

        for a in &mut row.artists {
            *a = artists[*a as usize];
        }
        let mut seen = HashSet::new();
        row.artists.retain(|a| seen.insert(*a));
        row.owner = artists[row.owner as usize];
        row.album = albums[row.album as usize];
        row.act = self.act_by_tags(row.artist(), row.album, &own);
        row.owner_act = self.act_by_tags(row.owner, row.album, &own);
        row.label = labels[row.label as usize];
        for c in &mut row.composers {
            *c = composers[*c as usize];
            self.composer_songs[*c as usize] += 1;
        }
        let artist = row.artist();
        let title = song_key(clip(&track.title));
        if !title.is_empty() {
            row.song = self.song_names.add(format!("{artist}/{title}"), "");
        }
        // Under its name, and for one who shares the name under the own number too.
        for a in BTreeSet::from([artist, row.act]).into_iter().filter(|&a| a != 0) {
            let of = &mut self.artists[a as usize];
            if of.genres.is_empty() {
                of.genres = own.iter().map(|&g| (g, 1.0)).collect();
            }
            if row.album != 0 {
                of.albums.insert(row.album);
            }
        }
        // As in `new`: without a genre of its own or of its artist, what the artist of its album plays.
        let bare = own.is_empty() && self.artists[row.act as usize].genres.is_empty();
        let whose = if bare { row.owner_act } else { row.act };
        row.group = self.groups.len() as u32;
        self.groups.push(group(whose, own, &self.artists, &self.rarity));
        self.by_id.insert(row.id, self.rows.len());
        self.rows.push(row);
    }

    /// Makes room in `artists` for the names after the first `was`. Those who share a name stand after all names, so
    /// their numbers move up.
    fn more_names(&mut self, was: usize) {
        let names = self.artist_names.shown.len();
        if names == was {
            return;
        }
        let parts = self.artists.split_off(was);
        self.artists.resize_with(names, Artist::default);
        self.artists.extend(parts);
        if self.namesakes.is_empty() {
            return;
        }
        let up = (names - was) as u32;
        let moved = |n: u32| if n as usize >= was { n + up } else { n };
        for r in &mut self.rows {
            (r.act, r.owner_act) = (moved(r.act), moved(r.owner_act));
        }
        self.namesakes.values_mut().for_each(|r| *r = moved(r.start)..r.end + up);
    }

    /// Which of those who share the name a song is by that is not in yet: whose album it is on, else who plays most of
    /// its genres. The name itself when nobody shares it or nothing tells: nobody new is split off before the next reading.
    fn act_by_tags(&self, name: u32, album: u32, genres: &[u32]) -> u32 {
        let Some(parts) = self.namesakes.get(&name) else { return name };
        let on_album = self.rows.iter().filter(|r| album != 0 && r.album == album).find_map(|r| {
            let act = if r.artist() == name { r.act } else if r.owner == name { r.owner_act } else { 0 };
            parts.contains(&act).then_some(act)
        });
        let shared = |p: u32| self.artists[p as usize].genres.iter().filter(|g| genres.contains(&g.0)).count();
        // The first of equals.
        on_album.or_else(|| parts.clone().rev().filter(|&p| shared(p) > 0).max_by_key(|&p| shared(p))).unwrap_or(name)
    }
}
