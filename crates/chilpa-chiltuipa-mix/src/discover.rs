//! Discover: records of the own library that are like what was played lately,
//! but not played long or not at all, each with the reason as data.
//!
//! Plain data in, plain data out: no terminal words, no network, no database,
//! no clock (the day is an input number, days since the epoch). The text of a
//! reason is made by the caller, like [`crate::Why`]. The same input gives the
//! same list, so a list is stable for a whole day; another day moves only
//! records whose points are equal, by a fixed hash of (id, day).

use crate::{mixing, Allow};
use std::collections::{HashMap, HashSet};

/// Played this often or more: not a discovery any longer.
pub const MANY_PLAYS: u32 = 5;
/// Played within this many days: too fresh to be a discovery.
pub const FRESH_DAYS: i64 = 14;
/// The most records of one artist in a list.
pub const PER_ARTIST: usize = 2;

const NEVER_PLAYED: u32 = 40;
const PLAYED_FEW: u32 = 10;
const SAME_DECADE: u32 = 20;
const SAME_ARTIST: u32 = 25;
const PER_GENRE_WEIGHT: u32 = 3;

/// One record of the own library as plain data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub genres: Vec<String>,
    pub year: Option<i32>,
    pub plays: u32,
    /// Days since the epoch.
    pub last_played_day: Option<i64>,
}

/// Why a record is in the list, as data. The caller words it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Like this record that was played lately (it shares a genre with it).
    LikeRecord { title: String },
    SameGenre { genre: String },
    /// From the same decade as what was played lately (1990 for 1990 to 1999).
    SameDecade { decade: i32 },
    /// Another record of an artist that was played lately, not played yet or little.
    SameArtistNew { artist: String },
    /// Never played, of a genre that is common in the library.
    NotPlayedYet,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub id: i64,
    pub reason: Reason,
}

fn name(s: &str) -> String {
    s.trim().to_lowercase()
}

fn decade(year: i32) -> i32 {
    year.div_euclid(10) * 10
}

/// Not a discovery: played often, or played a short while ago.
fn worn(r: &Record, day: i64) -> bool {
    r.plays >= MANY_PLAYS || r.last_played_day.is_some_and(|d| day - d < FRESH_DAYS)
}

/// Without a title and an artist ("Unknown album" / "Unknown artist"): left out of Discover (#301).
fn unnamed(r: &Record) -> bool {
    r.title.trim().is_empty() && r.artist.trim().is_empty()
}

/// Up to `limit` records, best first, at most `PER_ARTIST` (two) of one artist.
/// `taste` are the ids of the records played lately, newest first; they never
/// come back. Banned records never come, nor do they shape the taste.
pub fn discover(
    records: &[Record],
    taste: &[i64],
    day: i64,
    limit: usize,
    banned: &dyn Allow,
) -> Vec<Pick> {
    if limit == 0 || records.is_empty() {
        return Vec::new();
    }
    let played: HashSet<i64> = taste.iter().copied().collect();
    let sources = sources(records, taste, banned);
    let mut ranked: Vec<(u32, u64, usize, Reason)> = Vec::new();
    if sources.is_empty() {
        ranked = fallback(records, &played, day);
    } else {
        let t = Taste::new(&sources);
        for (i, r) in records.iter().enumerate() {
            if played.contains(&r.id) || worn(r, day) || unnamed(r) {
                continue;
            }
            if let Some((points, reason)) = t.score(r) {
                ranked.push((points, mixing(day as u64, r.id), i, reason));
            }
        }
        // Records with no genre, year or artist in common with the taste would leave the list empty: what was
        // never played makes the list.
        if ranked.is_empty() {
            let filler = fallback(records, &played, day).into_iter().filter(|r| !worn(&records[r.2], day));
            ranked.extend(filler.map(|(_, mix, i, reason)| (0, mix, i, reason)));
        }
    }
    ranked.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut out = Vec::new();
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut seen: HashSet<i64> = HashSet::new();
    for (_, _, i, reason) in ranked {
        if out.len() >= limit {
            break;
        }
        let r = &records[i];
        if !seen.insert(r.id) || !banned.may_be_chosen(r.id, &[r.artist.as_str()]) {
            continue;
        }
        let key = name(&r.artist);
        if !key.is_empty() {
            let n = per_artist.entry(key).or_default();
            if *n >= PER_ARTIST {
                continue;
            }
            *n += 1;
        }
        out.push(Pick { id: r.id, reason });
    }
    out
}

/// The records of the taste that exist and may be chosen, newest first.
fn sources<'a>(records: &'a [Record], taste: &[i64], banned: &dyn Allow) -> Vec<&'a Record> {
    let wanted: HashSet<i64> = taste.iter().copied().collect();
    let mut found: HashMap<i64, &Record> = HashMap::new();
    for r in records.iter().filter(|r| wanted.contains(&r.id)) {
        found.entry(r.id).or_insert(r);
    }
    let mut seen = HashSet::new();
    taste
        .iter()
        .filter(|id| seen.insert(**id))
        .filter_map(|id| found.get(id).copied())
        .filter(|r| banned.may_be_chosen(r.id, &[r.artist.as_str()]))
        .collect()
}

struct GenreWeight {
    shown: String,
    total: u32,
    /// Weight and title of the heaviest record with this genre, and whether it is among the newest.
    best: (u32, String, bool),
}

struct Taste {
    genres: HashMap<String, GenreWeight>,
    decades: HashMap<i32, u32>,
    artists: HashMap<String, String>,
}

impl Taste {
    fn new(sources: &[&Record]) -> Self {
        let mut genres: HashMap<String, GenreWeight> = HashMap::new();
        let mut decades = HashMap::new();
        let mut artists = HashMap::new();
        for (i, r) in sources.iter().enumerate() {
            // The newest weighs most; the oldest of many still counts.
            let w = 32 - i.min(28) as u32;
            for g in &r.genres {
                let key = name(g);
                if key.is_empty() {
                    continue;
                }
                let e = genres.entry(key).or_insert_with(|| GenreWeight {
                    shown: g.trim().to_string(),
                    total: 0,
                    best: (0, String::new(), false),
                });
                e.total += w;
                if w > e.best.0 {
                    e.best = (w, r.title.clone(), i < 3);
                }
            }
            if let Some(y) = r.year {
                *decades.entry(decade(y)).or_insert(0) += w;
            }
            let a = name(&r.artist);
            if !a.is_empty() {
                artists.entry(a).or_insert_with(|| r.artist.trim().to_string());
            }
        }
        Taste {
            genres,
            decades,
            artists,
        }
    }

    /// Points and the strongest reason, or None when the record has nothing in
    /// common with the taste.
    fn score(&self, r: &Record) -> Option<(u32, Reason)> {
        let mut affinity = 0u32;
        let mut top: Option<&GenreWeight> = None;
        for g in &r.genres {
            if let Some(w) = self.genres.get(&name(g)) {
                affinity += PER_GENRE_WEIGHT * w.total;
                if top.is_none_or(|t| w.total > t.total || (w.total == t.total && w.shown < t.shown)) {
                    top = Some(w);
                }
            }
        }
        let same_decade = r
            .year
            .map(decade)
            .filter(|d| self.decades.contains_key(d));
        if same_decade.is_some() {
            affinity += SAME_DECADE;
        }
        let same_artist = self.artists.get(&name(&r.artist));
        if same_artist.is_some() {
            affinity += SAME_ARTIST;
        }
        if affinity == 0 {
            return None;
        }
        let bonus = match r.plays {
            0 => NEVER_PLAYED,
            1 | 2 => PLAYED_FEW,
            _ => 0,
        };
        let reason = if let Some(a) = same_artist {
            Reason::SameArtistNew { artist: a.clone() }
        } else if let Some(w) = top {
            if w.best.2 {
                Reason::LikeRecord {
                    title: w.best.1.clone(),
                }
            } else {
                Reason::SameGenre {
                    genre: w.shown.clone(),
                }
            }
        } else {
            Reason::SameDecade {
                decade: same_decade.unwrap_or_default(),
            }
        };
        Some((affinity + bonus, reason))
    }
}

/// Nothing played lately: never played records of the genres most common in the library.
fn fallback(records: &[Record], played: &HashSet<i64>, day: i64) -> Vec<(u32, u64, usize, Reason)> {
    let mut count: HashMap<String, u32> = HashMap::new();
    for r in records {
        let mut mine: Vec<String> = r.genres.iter().map(|g| name(g)).filter(|g| !g.is_empty()).collect();
        mine.sort();
        mine.dedup();
        for g in mine {
            *count.entry(g).or_default() += 1;
        }
    }
    records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.plays == 0 && r.last_played_day.is_none() && !played.contains(&r.id) && !unnamed(r))
        .map(|(i, r)| {
            let common = r.genres.iter().filter_map(|g| count.get(&name(g))).max().copied().unwrap_or(0);
            (common, mixing(day as u64, r.id), i, Reason::NotPlayedYet)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Everything;

    const DAY: i64 = 20_000;

    fn rec(id: i64, artist: &str, genres: &[&str], year: i32, plays: u32) -> Record {
        Record {
            id,
            title: format!("T{id}"),
            artist: artist.into(),
            genres: genres.iter().map(|g| g.to_string()).collect(),
            year: Some(year),
            plays,
            last_played_day: (plays > 0).then_some(DAY - 400),
        }
    }

    struct Not(&'static str);
    impl Allow for Not {
        fn may_be_chosen(&self, _: i64, artists: &[&str]) -> bool {
            !artists.iter().any(|a| a.eq_ignore_ascii_case(self.0))
        }
    }

    fn ids(p: &[Pick]) -> Vec<i64> {
        p.iter().map(|p| p.id).collect()
    }

    fn base() -> Vec<Record> {
        vec![
            rec(1, "Stripes", &["Garage"], 2003, 3), // played lately
            rec(2, "Stripes", &["Garage"], 2001, 0),
            rec(3, "Kinks", &["Garage"], 1966, 0),
            rec(4, "Miles", &["Jazz"], 1959, 0),
            rec(5, "Strokes", &["Garage"], 2001, 1),
        ]
    }

    #[test]
    fn banned_never_appear_nor_shape_the_taste() {
        let r = base();
        let out = discover(&r, &[1], DAY, 10, &Not("kinks"));
        assert!(!ids(&out).contains(&3), "{out:?}");
        assert!(ids(&out).contains(&5));
        // a banned taste record gives no taste: the library falls back
        let out = discover(&r, &[1], DAY, 10, &Not("stripes"));
        assert!(!ids(&out).contains(&2));
        assert!(out.iter().all(|p| p.reason == Reason::NotPlayedYet), "{out:?}");
    }

    #[test]
    fn played_lately_never_appear() {
        let r = base();
        let out = discover(&r, &[2, 5], DAY, 10, &Everything);
        assert!(!ids(&out).contains(&2) && !ids(&out).contains(&5), "{out:?}");
    }

    #[test]
    fn records_without_tags_still_make_a_list_after_a_play() {
        let untagged = |id: i64, artist: &str, plays: u32| Record { id, title: format!("T{id}"), artist: artist.into(), genres: Vec::new(), year: None, plays, last_played_day: None };
        let records: Vec<Record> = (1..=30).map(|i| untagged(i, &format!("Artist {i}"), u32::from(i == 1))).collect();
        let picks = discover(&records, &[1], DAY, 20, &Everything);
        assert_eq!(picks.len(), 20, "{picks:?}");
        assert!(picks.iter().all(|p| p.id != 1 && p.reason == Reason::NotPlayedYet));
    }

    #[test]
    fn records_without_title_and_artist_are_left_out() {
        let mut r = vec![rec(1, "Stripes", &["Garage"], 2003, 3)];
        let blank = |id: i64, title: &str, artist: &str| Record {
            id,
            title: title.into(),
            artist: artist.into(),
            genres: vec!["Garage".into()],
            year: Some(2003),
            plays: 0,
            last_played_day: None,
        };
        r.push(blank(2, "", ""));
        r.push(blank(3, "   ", "\t"));
        r.push(blank(4, "Only Title", ""));
        r.push(blank(5, "", "Only Artist"));
        let out = ids(&discover(&r, &[1], DAY, 10, &Everything));
        assert!(!out.contains(&2) && !out.contains(&3), "unnamed records dropped: {out:?}");
        assert!(out.contains(&4) && out.contains(&5), "partially named records kept: {out:?}");
        // Same in fallback when nothing was played yet.
        let out = ids(&discover(&r[1..], &[], DAY, 10, &Everything));
        assert!(!out.contains(&2) && !out.contains(&3), "unnamed records dropped in fallback: {out:?}");
        assert!(out.contains(&4) && out.contains(&5), "partially named records kept in fallback: {out:?}");
    }

    #[test]
    fn worn_records_drop_out() {
        let mut r = base();
        r.push(rec(6, "Many", &["Garage"], 2001, 5));
        let mut fresh = rec(7, "Fresh", &["Garage"], 2001, 1);
        fresh.last_played_day = Some(DAY - 13);
        r.push(fresh);
        let mut old = rec(8, "Old", &["Garage"], 2001, 1);
        old.last_played_day = Some(DAY - 14);
        r.push(old);
        let out = ids(&discover(&r, &[1], DAY, 10, &Everything));
        assert!(!out.contains(&6) && !out.contains(&7), "{out:?}");
        assert!(out.contains(&8));
    }

    #[test]
    fn never_played_beats_played_once_beats_played_thrice() {
        let r = vec![
            rec(1, "T", &["Garage"], 2003, 3),
            rec(2, "A", &["Garage"], 2003, 3),
            rec(3, "B", &["Garage"], 2003, 1),
            rec(4, "C", &["Garage"], 2003, 0),
        ];
        assert_eq!(ids(&discover(&r, &[1], DAY, 10, &Everything)), vec![4, 3, 2]);
    }

    #[test]
    fn more_shared_genres_and_newer_taste_score_higher() {
        let r = vec![
            rec(1, "T1", &["Garage"], 1980, 3),
            rec(2, "T2", &["Jazz"], 1980, 3),
            rec(3, "A", &["Jazz"], 1950, 0),
            rec(4, "B", &["Garage"], 1950, 0),
            rec(5, "C", &["Jazz", "Garage"], 1950, 0),
        ];
        // 1 is newer in the taste than 2: Garage weighs more than Jazz
        assert_eq!(ids(&discover(&r, &[1, 2], DAY, 10, &Everything)), vec![5, 4, 3]);
    }

    #[test]
    fn same_decade_counts() {
        let r = vec![
            rec(1, "T", &["Garage"], 1994, 3),
            rec(2, "A", &["Other"], 1999, 0),
            rec(3, "B", &["Other"], 2005, 0),
        ];
        let out = discover(&r, &[1], DAY, 10, &Everything);
        assert_eq!(out, vec![Pick { id: 2, reason: Reason::SameDecade { decade: 1990 } }]);
    }

    #[test]
    fn at_most_two_per_artist() {
        let mut r = vec![rec(1, "T", &["Garage"], 2003, 3)];
        for i in 2..8 {
            r.push(rec(i, " The Band ", &["Garage"], 2003, 0));
        }
        r.push(rec(9, "the band", &["Garage"], 2003, 0));
        assert_eq!(discover(&r, &[1], DAY, 10, &Everything).len(), 2);
    }

    #[test]
    fn stable_for_the_day_and_moves_only_ties() {
        let mut r = vec![rec(1, "T", &["Garage"], 2003, 3)];
        for i in 2..60 {
            r.push(rec(i, &format!("A{i}"), &["Garage"], 2003, 0));
        }
        let a = discover(&r, &[1], DAY, 10, &Everything);
        assert_eq!(a, discover(&r, &[1], DAY, 10, &Everything));
        let other = (1..30).map(|d| discover(&r, &[1], DAY + d, 10, &Everything));
        assert!(other.into_iter().any(|o| o != a), "all equal: the day does not break ties");
        // distinct points: the same list on every day
        let r2 = vec![
            rec(1, "T", &["Garage"], 2003, 3),
            rec(2, "A", &["Garage"], 2003, 0),
            rec(3, "B", &["Garage"], 2003, 1),
            rec(4, "C", &["Garage"], 2003, 4),
        ];
        let first = discover(&r2, &[1], DAY, 10, &Everything);
        for d in 0..50 {
            assert_eq!(first, discover(&r2, &[1], DAY + d, 10, &Everything));
        }
    }

    #[test]
    fn empty_taste_falls_back_to_common_genres_never_played() {
        let r = vec![
            rec(1, "A", &["Rock"], 1980, 0),
            rec(2, "B", &["Rock"], 1981, 0),
            rec(3, "C", &["Rock"], 1982, 2),
            rec(4, "D", &["Folk"], 1983, 0),
        ];
        let out = discover(&r, &[], DAY, 10, &Everything);
        assert_eq!(out.len(), 3);
        assert_eq!(ids(&out)[2], 4, "the rare genre last: {out:?}");
        assert!(out.iter().all(|p| p.reason == Reason::NotPlayedYet));
        // a taste of unknown ids is no taste
        assert_eq!(out, discover(&r, &[99], DAY, 10, &Everything).into_iter().collect::<Vec<_>>().as_slice());
    }

    #[test]
    fn limit_and_edges_and_reasons() {
        let r = base();
        assert!(discover(&[], &[1], DAY, 5, &Everything).is_empty());
        assert!(discover(&r, &[1], DAY, 0, &Everything).is_empty());
        assert_eq!(discover(&r, &[1], DAY, 1, &Everything).len(), 1);
        let out = discover(&r, &[1], DAY, 10, &Everything);
        assert_eq!(
            out[0],
            Pick { id: 2, reason: Reason::SameArtistNew { artist: "Stripes".into() } }
        );
        let kinks = out.iter().find(|p| p.id == 3).unwrap();
        assert_eq!(kinks.reason, Reason::LikeRecord { title: "T1".into() });
    }

    fn big() -> Vec<Record> {
        (0..100_000i64)
            .map(|i| Record {
                id: i,
                title: format!("Title {i}"),
                artist: format!("Artist {}", i % 9_000),
                genres: vec![format!("g{}", i % 40), format!("g{}", (i * 7) % 55)],
                year: Some(1960 + (i % 60) as i32),
                plays: (i % 7) as u32,
                last_played_day: (i % 3 == 0).then_some(DAY - (i % 100)),
            })
            .collect()
    }

    #[test]
    fn hundred_thousand_records_are_fast_enough_even_in_debug() {
        let r = big();
        let taste: Vec<i64> = (0..30).map(|i| i * 3_331).collect();
        let t = std::time::Instant::now();
        let out = discover(&r, &taste, DAY, 20, &Everything);
        assert_eq!(out.len(), 20);
        assert!(t.elapsed().as_secs_f64() < 1.0, "{:?}", t.elapsed());
    }

    #[test]
    #[ignore = "bench: cargo test --release -p chilpa-chiltuipa-mix -- --ignored --nocapture"]
    fn bench_hundred_thousand_records() {
        let r = big();
        let taste: Vec<i64> = (0..30).map(|i| i * 3_331).collect();
        let t = std::time::Instant::now();
        let out = discover(&r, &taste, DAY, 20, &Everything);
        println!("discover 100000 records, 30 taste: {:?}", t.elapsed());
        assert_eq!(out.len(), 20);
        assert!(t.elapsed().as_millis() < 100, "{:?}", t.elapsed());
    }
}
