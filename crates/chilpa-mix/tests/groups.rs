//! A small synthetic library with known groups. The groups overlap on purpose:
//! two share a genre, two share the years, so no single tag separates them.

use chilpa_mix::{mix, Alike, Context, Options, Track};

struct Group {
    name: &'static str,
    genres: &'static [&'static str],
}

const GROUPS: [Group; 5] = [
    Group {
        name: "bebop",
        genres: &["Jazz", "Bebop"],
    },
    Group {
        name: "fusion",
        genres: &["Jazz", "Fusion"],
    },
    Group {
        name: "hardrock",
        genres: &["Rock", "Hard Rock"],
    },
    Group {
        name: "ambient",
        genres: &["Electronic", "Ambient"],
    },
    Group {
        name: "baroque",
        genres: &["Classical", "Baroque"],
    },
];

const ARTISTS_PER_GROUP: i64 = 4;
const ALBUMS_PER_ARTIST: i64 = 3;
const TRACKS_PER_ALBUM: i64 = 3;

fn group_of(id: i64) -> usize {
    (id / 1000) as usize
}

fn library() -> Vec<Track> {
    let mut v = Vec::new();
    for (g, grp) in GROUPS.iter().enumerate() {
        let mut n = 0;
        for a in 0..ARTISTS_PER_GROUP {
            for b in 0..ALBUMS_PER_ARTIST {
                for _ in 0..TRACKS_PER_ALBUM {
                    v.push(Track {
                        id: g as i64 * 1000 + n,
                        title: format!("{} song {n}", grp.name),
                        artist: format!("{} artist {a}", grp.name),
                        album: format!("{} album {a}-{b}", grp.name),
                        genres: grp.genres.iter().map(|s| s.to_string()).collect(),
                        ..Track::default()
                    });
                    n += 1;
                }
            }
        }
    }
    v
}

fn precision(seed: i64, variation: u64, ctx: &Context) -> (usize, usize) {
    let lib = library();
    let opts = Options {
        len: 8,
        variation,
        loosen: false,
        ..Options::default()
    };
    let m = mix(seed, &lib, ctx, &opts).unwrap();
    let rest = &m.picks[1..];
    let hits = rest
        .iter()
        .filter(|p| group_of(p.id) == group_of(seed))
        .count();
    (hits, rest.len())
}

#[test]
fn every_group_keeps_together_from_tags_alone() {
    for g in 0..GROUPS.len() as i64 {
        for variation in [0, 7, 99] {
            let (hits, n) = precision(g * 1000 + 4, variation, &Context::default());
            assert_eq!(
                n, 7,
                "group {g}: a full list (the caps leave seven besides the seed)"
            );
            assert_eq!(
                hits, n,
                "group {g}, variation {variation}: every song is of the seed's group"
            );
        }
    }
}

#[test]
fn history_pulls_a_song_in_that_tags_do_not() {
    let lib = library();
    // A song of another genre and time that the listener often plays after the seed.
    let mut ctx = Context::default();
    ctx.played_together.insert(2004, 3);
    let m = mix(
        4,
        &lib,
        &Context::default(),
        &Options {
            len: 25,
            ..Options::default()
        },
    )
    .unwrap();
    assert!(!m.picks.iter().any(|p| p.id == 2004));
    let m = mix(
        4,
        &lib,
        &ctx,
        &Options {
            len: 25,
            ..Options::default()
        },
    )
    .unwrap();
    let p = m.picks.iter().find(|p| p.id == 2004).expect("in the list");
    assert!(
        p.reason.starts_with("Played together 3 times"),
        "{}",
        p.reason
    );
}

#[test]
fn a_similar_artist_from_a_plug_in_counts() {
    let lib = library();
    let ctx = Context {
        alike: vec![Alike {
            artist: lib.iter().find(|t| t.id == 4).unwrap().artist.clone(),
            names: vec!["Ambient Artist 1".into()],
            source: "Last.fm".into(),
        }],
        ..Context::default()
    };
    let m = mix(
        4,
        &lib,
        &ctx,
        &Options {
            len: 25,
            ..Options::default()
        },
    )
    .unwrap();
    let p = m
        .picks
        .iter()
        .find(|p| group_of(p.id) == 3)
        .expect("an ambient song");
    assert_eq!(p.reason, "Similar to bebop artist 0 (Last.fm)");
}

#[test]
fn every_pick_says_why() {
    let lib = library();
    let m = mix(
        4,
        &lib,
        &Context::default(),
        &Options {
            len: 50,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(m.picks[0].reason, "The song you started from");
    assert!(m
        .picks
        .iter()
        .all(|p| !p.reason.is_empty() && !p.why.is_empty()));
    assert!(
        m.picks[1].reason.starts_with("Same"),
        "{}",
        m.picks[1].reason
    );
}
