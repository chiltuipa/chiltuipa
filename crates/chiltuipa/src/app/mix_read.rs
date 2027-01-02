//! What a Song Swarm reads of the library: the songs that can fit the one it starts from, asked from Chilpa's database
//! for this list and dropped after it (#466). There is no copy of the library and no file of our own.
//!
//! `first` and `second` run on the query thread and only choose ids; the rows of these are read on the window's thread,
//! a few at a time (`mix.rs`). A library of up to `WHOLE` songs is read whole. Of a larger one come: the artists of the
//! song with all their records, who is on these records, artists said to be alike, those on playlists with the artist,
//! what the same composer wrote, and of each genre of the song a part, another one for each list. Then `second` brings
//! the other songs of the artists found that way: what an artist plays is known only from all of them.
//! Invariants: every id comes from `Reader::snapshot`, which hides what the blacklist hides, so no list needs a rule of
//! its own for that; the counts (`Census`) are of the whole library, so that a genre does not look common because it was
//! looked for.

use chilpa_api::{Filter, Reader, Snapshot, TrackOrder};
use chilpa_chiltuipa_mix::{genre_key, genre_words, is_no_genre, is_umbrella, spellings, Census};
use std::collections::{HashMap, HashSet};

/// A library with no more songs than this is read whole.
pub(super) const WHOLE: usize = 3_000;
/// The most songs of the artists, of their records, of alike artists, of those on playlists and of one composer.
const OWN: usize = 1_500;
const RECORDS: usize = 1_000;
const ALIKE: usize = 1_500;
const LISTED: usize = 1_000;
const WRITTEN: usize = 300;
/// So many genres of the song and its artist are looked for; the songs of all of them together, and of one at least.
const GENRES: usize = 8;
const OF_GENRES: usize = 1_200;
const OF_GENRE: usize = 200;
/// Of these so many are the most played ones.
const MOST_PLAYED: usize = 50;
/// With fewer songs of its genres those of a genre with a word in common are looked for too.
const FEW: usize = 500;
/// The most other songs of the artists that were found, and the most names of them that are asked for.
const MORE: usize = 4_000;
const NAMES: usize = 1_500;
/// The genres of the songs read are counted in the whole library, the most common ones first.
const COUNTED: usize = 30;
/// So many songs that sound like the one a list starts from are asked for, as many as Chilpa shows on its own page.
const SOUNDS: usize = 50;
/// Longer than any genre that `chilpa-chiltuipa-mix` reads.
const GENRE_CHARS: usize = 256;

/// The genres of songs, by id.
pub(super) type Genres = HashMap<i64, Vec<String>>;

/// What is known of the song a list starts from before the library is asked.
#[derive(Clone, Default)]
pub(super) struct Ask {
    pub(super) seed: i64,
    /// Everybody on the song and the artist of its album.
    pub(super) artists: Vec<String>,
    pub(super) composers: Vec<String>,
    /// Those said to be alike, the nearest first.
    pub(super) alike: Vec<String>,
    /// Who is on a playlist with the artist.
    pub(super) listed: Vec<String>,
    /// The songs of the playlists.
    pub(super) songs: Vec<i64>,
    /// What an endless Song Swarm gave already, as paths.
    pub(super) played: Vec<String>,
    /// The number of the draw: each one looks at another part of a large genre.
    pub(super) roll: u64,
}

/// What the query thread found.
#[derive(Default)]
pub(super) struct Found {
    pub(super) ids: Vec<i64>,
    pub(super) genres: Genres,
    /// What the whole library holds. `None` when all of it is in `ids`.
    pub(super) census: Option<Census>,
    /// The songs whose artists are read whole by `second`.
    pub(super) near: HashSet<i64>,
    /// The ids of `Ask::played`.
    pub(super) played: Vec<i64>,
    /// The songs that sound like the seed, the nearest first.
    pub(super) sounds: Vec<i64>,
}

/// Which of these artists the library has, the first `most` of them.
pub(super) fn known(reader: &Reader, names: &[String], most: usize) -> HashSet<String> {
    names.iter().filter(|name| !by_artists(reader, spellings(name)).is_empty()).take(most).cloned().collect()
}

/// Which songs of the library to read for a list. `None` when the library gives none at all.
pub(super) fn first(reader: &Reader, ask: &Ask) -> Option<Found> {
    let mut all = songs(reader, Filter::default());
    if all.is_empty() {
        return None;
    }
    let played: Vec<i64> = if ask.played.is_empty() { Vec::new() } else { reader.catalog_facts(&ask.played).unwrap_or_default().into_keys().collect() };
    let sounds = sounds_like(reader, ask.seed);
    if all.len() <= WHOLE {
        // A copy behind a preferred one is not in it, and a list can start from it.
        if !all.contains(&ask.seed) {
            all.push(ask.seed);
        }
        return Some(Found { genres: genres_of(reader, &all), ids: all, played, sounds, ..Found::default() });
    }
    all.sort_unstable();
    let given: HashSet<i64> = played.iter().copied().collect();
    let mut census = Census { songs: all.len(), ..Census::default() };

    // Without a name the filter would let everybody in.
    let own = if ask.artists.is_empty() { Snapshot::default() } else { reader.snapshot(&Filter { artists: spelled(&ask.artists), ..Filter::default() }, TrackOrder::Title) };
    let records: Vec<i64> = own.album_ids.iter().copied().filter(|id| *id > 0).take(OWN).collect();
    let on_records = if records.is_empty() { Vec::new() } else { thin(songs(reader, Filter { albums: records, ..Filter::default() }), RECORDS, ask.roll) };
    let own = thin(own.ids, OWN, ask.roll);
    let alike = thin(by_artists(reader, spelled(&ask.alike)), ALIKE, ask.roll);
    let mut near: HashSet<i64> = own.iter().chain(&on_records).copied().collect();
    let mut ids: Vec<i64> = [ask.seed].into_iter().chain(own.iter().copied()).chain(on_records).chain(alike.iter().copied()).collect();
    let mut genres = genres_of(reader, &ids);

    // The genres of the song, then those of its artist.
    let mut wanted = genres.get(&ask.seed).cloned().unwrap_or_default();
    wanted.retain(|genre| is_genre(genre));
    wanted.extend(ranked(&genres, own.iter()));
    once(&mut wanted);
    wanted.truncate(GENRES);
    let mut fitting = of_genres(reader, &wanted, &given, ask.roll, &mut census);
    if !wanted.iter().any(|genre| !is_umbrella(genre) && census.tells(genre)) {
        // None, or nothing but "Rock": then the list goes by what the artists alike play. Their broad genres come last.
        let mut learned = ranked(&genres, alike.iter());
        learned.retain(|genre| !wanted.contains(genre));
        learned.sort_by_key(|genre| is_umbrella(genre));
        learned.truncate(GENRES);
        if !learned.is_empty() {
            near.extend(&fitting);
            ids.extend(fitting);
            fitting = of_genres(reader, &learned, &given, ask.roll, &mut census);
            wanted = learned;
        }
    }
    near.extend(&fitting);
    let few = fitting.len() < FEW;
    ids.extend(fitting);
    if few {
        let mut words: Vec<String> = wanted.iter().flat_map(|genre| genre_words(genre)).collect();
        once(&mut words);
        for word in words.into_iter().take(GENRES) {
            let mut queries: [String; 10] = Default::default();
            queries[1] = word;
            let related = thin(songs(reader, Filter { queries, ..Filter::default() }), OF_GENRE, ask.roll);
            near.extend(&related);
            ids.extend(related);
        }
    }
    for composer in ask.composers.iter().take(4) {
        let wrote = songs(reader, Filter { composers: vec![composer.clone()], ..Filter::default() });
        census.composers.insert(composer.clone(), wrote.len());
        // One who wrote a good part of the library ties nothing.
        if wrote.len() * 50 <= all.len() {
            ids.extend(thin(wrote, WRITTEN, ask.roll));
        }
    }
    ids.extend(thin(by_artists(reader, ask.listed.clone()), LISTED, ask.roll));
    ids.extend(sounds.iter().chain(ask.songs.iter().take(MORE)).filter(|id| all.binary_search(id).is_ok()));

    once(&mut ids);
    let left: Vec<i64> = ids.iter().copied().filter(|id| !genres.contains_key(id)).collect();
    genres.extend(genres_of(reader, &left));
    Some(Found { ids, genres, census: Some(census), near, played, sounds })
}

/// The other songs of the artists that `first` found, and how much of the library has the genres of all these songs.
/// `have` is what was read, with its genres.
pub(super) fn second(reader: &Reader, names: Vec<String>, have: &Genres, mut census: Census, played: &[i64], roll: u64) -> Found {
    let mut ids = by_artists(reader, names);
    ids.retain(|id| !have.contains_key(id));
    let mut ids = thin(ids, MORE, roll);
    let mut genres = genres_of(reader, &ids);
    if census.genres.is_empty() {
        // Nothing is known of the song: then it may go on with what those on its record play, if that is no broad genre.
        let wanted: Vec<String> = ranked(&genres, ids.iter()).into_iter().filter(|genre| !is_umbrella(genre)).take(3).collect();
        let mut more = of_genres(reader, &wanted, &played.iter().copied().collect(), roll, &mut census);
        more.retain(|id| !have.contains_key(id) && !genres.contains_key(id));
        genres.extend(genres_of(reader, &more));
        ids.extend(more);
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for genre in have.values().chain(genres.values()).flatten() {
        *counts.entry(genre.as_str()).or_default() += 1;
    }
    // One that few of these songs have says little about any of them.
    let least = (have.len() + genres.len()) / 100;
    let mut common: Vec<(&str, usize)> = counts.into_iter().filter(|(genre, n)| *n > least && is_genre(genre) && !census.genres.contains_key(*genre)).collect();
    common.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    for (genre, _) in common.into_iter().take(COUNTED) {
        let songs = songs(reader, Filter { genres: vec![genre.to_string()], ..Filter::default() }).len();
        census.genres.insert(genre.to_string(), songs);
    }
    Found { ids, genres, census: Some(census), ..Found::default() }
}

/// What Chilpa's Moods found to sound like this song. None when it did not hear the song, or so few others that the
/// nearest of them may be nothing alike.
fn sounds_like(reader: &Reader, seed: i64) -> Vec<i64> {
    reader.sounds_like(seed, SOUNDS).ok().flatten().unwrap_or_default().into_iter().filter(|alike| alike.near).map(|alike| alike.track).collect()
}

fn songs(reader: &Reader, filter: Filter) -> Vec<i64> {
    reader.snapshot(&filter, TrackOrder::Title).ids
}

/// The names as tags may write them.
fn spelled(names: &[String]) -> Vec<String> {
    let mut all: Vec<String> = names.iter().chain(&names.iter().flat_map(|name| spellings(name)).collect::<Vec<_>>()).cloned().collect();
    once(&mut all);
    all
}

fn by_artists(reader: &Reader, mut names: Vec<String>) -> Vec<i64> {
    names.retain(|name| !name.trim().is_empty());
    names.truncate(NAMES);
    if names.is_empty() { Vec::new() } else { songs(reader, Filter { artists: names, ..Filter::default() }) }
}

/// Songs of these genres that were not given yet: the most played ones and by chance some of the others. Each genre is
/// counted for the census.
fn of_genres(reader: &Reader, wanted: &[String], given: &HashSet<i64>, roll: u64, census: &mut Census) -> Vec<i64> {
    let each = (OF_GENRES / wanted.len().max(1)).max(OF_GENRE);
    let mut all = Vec::new();
    for genre in wanted {
        let mut found = reader.snapshot(&Filter { genres: vec![genre.clone()], ..Filter::default() }, TrackOrder::Plays).ids;
        census.genres.insert(genre.clone(), found.len());
        found.retain(|id| !given.contains(id));
        let others = found.split_off(found.len().min(MOST_PLAYED));
        all.extend(found);
        all.extend(thin(others, each - MOST_PLAYED, roll));
    }
    once(&mut all);
    all
}

fn genres_of(reader: &Reader, ids: &[i64]) -> Genres {
    let facts = reader.catalog_facts(&reader.paths(ids)).unwrap_or_default();
    facts.into_iter().map(|(id, facts)| (id, split(&facts.genre))).collect()
}

/// Chilpa gives the genres of a song in one line. One name that every tagger knows has commas of its own.
fn split(line: &str) -> Vec<String> {
    const WITH_COMMAS: &str = "Folk, World, & Country";
    let (before, after) = line.split_once(WITH_COMMAS).unwrap_or((line, ""));
    let mut genres: Vec<String> = before.split(", ").chain(after.split(", ")).map(|genre| genre.trim_matches([',', ' '])).filter(|genre| !genre.is_empty()).map(|genre| genre.chars().take(GENRE_CHARS).collect()).collect();
    if line.contains(WITH_COMMAS) {
        genres.push(WITH_COMMAS.to_string());
    }
    genres
}

/// Whether the tag names a genre: "Other" and "Unknown" do not.
fn is_genre(tag: &str) -> bool {
    !is_no_genre(&genre_key(tag))
}

/// The genres of these songs, the most common one first.
fn ranked<'a>(genres: &Genres, ids: impl Iterator<Item = &'a i64>) -> Vec<String> {
    let mut counts: HashMap<&String, usize> = HashMap::new();
    for genre in ids.filter_map(|id| genres.get(id)).flatten().filter(|genre| is_genre(genre)) {
        *counts.entry(genre).or_default() += 1;
    }
    let mut ranked: Vec<(&String, usize)> = counts.into_iter().collect();
    ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    ranked.into_iter().map(|(genre, _)| genre.clone()).collect()
}

/// Leaves the first of equals.
fn once<T: Clone + Eq + std::hash::Hash>(all: &mut Vec<T>) {
    let mut seen = HashSet::new();
    all.retain(|one| seen.insert(one.clone()));
}

/// At most so many of them, by the throw of `roll`: the same throw gives the same ones.
fn thin(mut ids: Vec<i64>, most: usize, roll: u64) -> Vec<i64> {
    if ids.len() > most {
        let throw = |id: i64| {
            let mixed = (roll ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            (mixed ^ (mixed >> 31)).wrapping_mul(0x94D0_49BB_1331_11EB) >> 16
        };
        ids.sort_unstable_by_key(|id| (throw(*id), *id));
        ids.truncate(most);
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_genres_is_split_and_the_name_with_commas_stays_whole() {
        assert_eq!(split("Jazz, Hard Bop"), ["Jazz", "Hard Bop"]);
        assert_eq!(split("Folk, World, & Country"), ["Folk, World, & Country"]);
        assert_eq!(split("Blues, Folk, World, & Country, Soul"), ["Blues", "Soul", "Folk, World, & Country"]);
        assert!(split("").is_empty());
    }

    #[test]
    fn a_part_is_as_large_as_asked_and_each_throw_gives_another_one() {
        let all: Vec<i64> = (0..10_000).collect();
        let (one, other) = (thin(all.clone(), 200, 1), thin(all.clone(), 200, 2));
        assert_eq!((one.len(), other.len()), (200, 200));
        assert_eq!(one, thin(all.clone(), 200, 1), "the same throw");
        let both = one.iter().filter(|id| other.contains(id)).count();
        assert!(both < 40, "{both} of 200 are in both");
        let low = one.iter().filter(|id| **id < 5_000).count();
        assert!((60..140).contains(&low), "{low} of 200 are of the first half");
        assert_eq!(thin(all.clone(), 10_000, 1), all, "nothing to leave out: the order stays");
    }

    #[test]
    fn the_most_common_genre_comes_first_and_a_tag_that_says_nothing_is_none() {
        let genres = Genres::from([(1, vec!["Rap".into(), "Other".into()]), (2, vec!["Pop".into(), "Rap".into(), "Other".into()]), (3, vec!["Jazz".into()])]);
        assert_eq!(ranked(&genres, [1, 2, 9].iter()), ["Rap", "Pop"]);
    }
}
