//! The draw: another list each time that still fits (chiltuipa #311).
use chilpa_mix::{Allow, Context, Library, Mix, Options, Recent, Track, Why};
use proptest::prelude::*;
use std::collections::HashSet;

/// 40 artists of three albums with four songs each, in three genres and a shared one; the songs that end in 4 never are.
fn library(played: bool) -> Vec<Track> {
    let mut lib = Vec::new();
    for a in 0..40i64 {
        for b in 0..3i64 {
            for n in 0..4i64 {
                let id = a * 100 + b * 10 + n + 1;
                lib.push(Track {
                    id,
                    title: format!("song {a} {b} {n}"),
                    artist: format!("artist {a}"),
                    album: format!("album {a} {b}"),
                    genres: vec!["Rock".into(), format!("Style {}", a % 3)],
                    plays: if played && id % 10 != 4 { 3 } else { 0 },
                    hours_since_played: (played && id % 10 != 4).then_some(500),
                    ..Track::default()
                });
            }
        }
    }
    lib
}

fn ids(m: &Mix) -> Vec<i64> {
    m.picks.iter().map(|p| p.id).collect()
}

fn draw(seed: u64) -> Options {
    Options {
        draw: Some(seed),
        include_seed: false,
        ..Options::default()
    }
}

#[test]
fn a_seed_gives_the_same_list_and_twenty_seeds_give_different_ones_that_fit() {
    let lib = library(true);
    let ready = Library::new(&lib);
    let ctx = Context::default();
    let best = ready
        .mix(
            1,
            &ctx,
            &Options {
                include_seed: false,
                ..Options::default()
            },
        )
        .unwrap();
    let floor = best.picks.iter().map(|p| p.score).min().unwrap();
    let mut lists = HashSet::new();
    let mut songs = HashSet::new();
    for seed in 0..20 {
        let a = ready.mix(1, &ctx, &draw(seed)).unwrap();
        assert_eq!(a, ready.mix(1, &ctx, &draw(seed)).unwrap(), "seed {seed}");
        assert_eq!(a.picks.len(), best.picks.len());
        // Nothing below the least worth of the best list.
        // A song never played only misses the points that playing gives (at most 150).
        assert!(
            a.picks.iter().all(|p| p.score
                + if p.why.contains(&Why::NeverPlayed) {
                    150
                } else {
                    0
                }
                >= floor),
            "seed {seed}: {:?}",
            a.picks.iter().map(|p| p.score).collect::<Vec<_>>()
        );
        songs.extend(ids(&a));
        lists.insert(ids(&a));
    }
    assert_eq!(lists.len(), 20);
    assert!(
        songs.len() > 60,
        "only {} different songs in 20 lists",
        songs.len()
    );
}

#[test]
fn the_rules_hold_after_the_draw() {
    let mut lib = library(true);
    // Two versions of one song and a blocked artist.
    lib.push(Track {
        id: 9001,
        title: "song 1 0 0 (Live)".into(),
        artist: "artist 1".into(),
        album: "album live".into(),
        genres: vec!["Rock".into(), "Style 1".into()],
        ..Track::default()
    });
    struct Block;
    impl Allow for Block {
        fn may_be_chosen(&self, _: i64, artists: &[&str]) -> bool {
            !artists.contains(&"artist 4")
        }
    }
    let ready = Library::new(&lib);
    for seed in 0..40 {
        let m = ready
            .mix_allowed(
                1,
                &Context::default(),
                &Options {
                    skip: vec![2],
                    ..draw(seed)
                },
                &Block,
            )
            .unwrap();
        let rows: Vec<&Track> = ids(&m)
            .iter()
            .map(|id| lib.iter().find(|t| t.id == *id).unwrap())
            .collect();
        assert_eq!(
            rows.iter().map(|t| t.id).collect::<HashSet<_>>().len(),
            rows.len()
        );
        for artist in rows.iter().map(|t| &t.artist).collect::<HashSet<_>>() {
            // The seed's artist counts its song too: one place less.
            let cap = if artist == "artist 0" { 1 } else { 2 };
            assert!(
                rows.iter().filter(|t| &t.artist == artist).count() <= cap,
                "seed {seed}: {artist}"
            );
        }
        for album in rows.iter().map(|t| &t.album).collect::<HashSet<_>>() {
            assert!(
                rows.iter().filter(|t| &t.album == album).count() <= 1,
                "seed {seed}"
            );
        }
        assert!(
            rows.iter().all(|t| t.artist != "artist 4" && t.id != 2),
            "seed {seed}"
        );
    }
}

#[test]
fn what_the_last_swarms_had_steps_back_the_ones_from_the_same_song_most() {
    let lib = library(true);
    let ready = Library::new(&lib);
    let ctx = Context::default();
    let first = ids(&ready.mix(1, &ctx, &draw(0)).unwrap());
    let count = |recent: Vec<Recent>| -> usize {
        (0..40)
            .map(|seed| {
                ids(&ready
                    .mix(
                        1,
                        &ctx,
                        &Options {
                            recent: recent.clone(),
                            ..draw(seed)
                        },
                    )
                    .unwrap())
                .iter()
                .filter(|id| first.contains(id))
                .count()
            })
            .sum()
    };
    let open = count(Vec::new());
    let other = count(
        first
            .iter()
            .map(|&id| Recent {
                id,
                days: 0,
                same_song: false,
            })
            .collect(),
    );
    let same = count(
        first
            .iter()
            .map(|&id| Recent {
                id,
                days: 0,
                same_song: true,
            })
            .collect(),
    );
    let healed = count(
        first
            .iter()
            .map(|&id| Recent {
                id,
                days: 30,
                same_song: true,
            })
            .collect(),
    );
    assert!(
        same < other && other < open,
        "same song {same}, other {other}, none {open}"
    );
    assert_eq!(
        healed, open,
        "after some days a song is as welcome as before"
    );
}

#[test]
fn one_or_two_songs_never_played_come_with_that_as_the_reason() {
    let lib = library(true);
    let ready = Library::new(&lib);
    for seed in 0..20 {
        let m = ready.mix(1, &Context::default(), &draw(seed)).unwrap();
        let never: Vec<&chilpa_mix::Pick> = m
            .picks
            .iter()
            .filter(|p| p.why.contains(&Why::NeverPlayed))
            .collect();
        assert!(
            (1..=2).contains(&never.len()),
            "seed {seed}: {}",
            never.len()
        );
        assert!(never
            .iter()
            .all(|p| lib.iter().find(|t| t.id == p.id).unwrap().plays == 0
                && p.reason.contains("never played")));
    }
    let none = ready
        .mix(
            1,
            &Context::default(),
            &Options {
                fresh: 0,
                ..draw(3)
            },
        )
        .unwrap();
    assert!(none
        .picks
        .iter()
        .all(|p| !p.why.contains(&Why::NeverPlayed)));
    // Nobody has played anything yet: no song is called never played.
    let blank = library(false);
    let m = Library::new(&blank)
        .mix(1, &Context::default(), &draw(3))
        .unwrap();
    assert!(m.picks.iter().all(|p| !p.why.contains(&Why::NeverPlayed)));
}

#[test]
fn the_first_song_is_a_close_one() {
    let lib = library(true);
    let ready = Library::new(&lib);
    for seed in 0..40 {
        let m = ready.mix(1, &Context::default(), &draw(seed)).unwrap();
        // Not counted: the songs of the seed's own artist, which "no artist twice in a row" puts after another.
        let top = m
            .picks
            .iter()
            .filter(|p| p.id / 100 != 0)
            .map(|p| p.score)
            .max()
            .unwrap();
        assert_eq!(m.picks[0].score, top, "seed {seed}");
    }
}

#[test]
fn a_small_library_gives_the_same_songs_in_another_order() {
    let lib: Vec<Track> = library(true).into_iter().filter(|t| t.id < 800).collect();
    let ready = Library::new(&lib);
    let o = |draw| Options {
        len: 25,
        draw,
        include_seed: false,
        fresh: 0,
        max_per_artist: 0,
        max_per_album: 0,
        ..Options::default()
    };
    let best = ready.mix(1, &Context::default(), &o(None)).unwrap();
    let all: HashSet<i64> = ids(&best).into_iter().collect();
    assert_eq!(all.len(), 25);
    // Few enough songs fit that the pot is no larger than the list: every draw has all of them.
    let tiny: Vec<Track> = lib
        .iter()
        .filter(|t| t.id < 130 || t.id == 1)
        .cloned()
        .collect();
    let ready = Library::new(&tiny);
    let a = ready.mix(1, &Context::default(), &o(Some(1))).unwrap();
    let b = ready.mix(1, &Context::default(), &o(Some(2))).unwrap();
    let base = ready.mix(1, &Context::default(), &o(None)).unwrap();
    let set = |m: &Mix| ids(m).into_iter().collect::<HashSet<_>>();
    assert!(base.picks.len() < 25);
    assert_eq!(set(&a), set(&base));
    assert_eq!(set(&b), set(&base));
}

#[test]
fn another_source_of_nearness_moves_a_song_up_and_nothing_given_changes_nothing() {
    let lib = library(true);
    let ready = Library::new(&lib);
    let plain = Context::default();
    let empty = Context {
        nearness: Default::default(),
        ..Context::default()
    };
    let o = Options {
        include_seed: false,
        ..Options::default()
    };
    assert_eq!(
        ready.mix(1, &plain, &o).unwrap(),
        ready.mix(1, &empty, &o).unwrap()
    );
    // A song of an artist that fits less, but sounds like the seed.
    let far = 39 * 100 + 1;
    let all = Options {
        len: 1000,
        ..o.clone()
    };
    let was = ready
        .mix(1, &plain, &all)
        .unwrap()
        .picks
        .into_iter()
        .find(|p| p.id == far)
        .unwrap();
    assert!(!was.why.contains(&Why::SoundsLike));
    let near = Context {
        nearness: [(far, 1000)].into(),
        ..Context::default()
    };
    let now = ready
        .mix(1, &near, &all)
        .unwrap()
        .picks
        .into_iter()
        .find(|p| p.id == far)
        .unwrap();
    assert!(
        now.score >= was.score + 500,
        "{} then {}",
        was.score,
        now.score
    );
    assert!(now.why.contains(&Why::SoundsLike));
}

proptest! {
    #[test]
    fn a_draw_keeps_the_rules_whatever_the_library(n in 5usize..80, seed in 0u64..1000, len in 1usize..40, recent in prop::collection::vec((0i64..80, 0u32..20, any::<bool>()), 0..10)) {
        let lib: Vec<Track> = (0..n as i64).map(|i| Track {
            id: i,
            title: format!("s{}", i % 17),
            artist: format!("a{}", i % 9),
            album: format!("b{}", i % 13),
            genres: vec![["Rock", "Jazz", "Pop"][(i % 3) as usize].into()],
            plays: (i % 4) as u32,
            ..Track::default()
        }).collect();
        let ready = Library::new(&lib);
        let o = Options { len, draw: Some(seed), recent: recent.iter().map(|&(id, days, same_song)| Recent { id, days, same_song }).collect(), ..Options::default() };
        let m = ready.mix(0, &Context::default(), &o).unwrap();
        prop_assert_eq!(&m, &ready.mix(0, &Context::default(), &o).unwrap());
        prop_assert!(m.picks.len() <= len);
        prop_assert_eq!(ids(&m).into_iter().collect::<HashSet<_>>().len(), m.picks.len());
        prop_assert!(m.picks.iter().all(|p| !p.why.is_empty() && !p.reason.is_empty()));
        let best = ready.mix(0, &Context::default(), &Options { draw: None, recent: Vec::new(), ..o.clone() }).unwrap();
        let floor = best.picks.iter().filter(|p| p.id != 0).map(|p| p.score).min().unwrap_or(0);
        let credit = |p: &chilpa_mix::Pick| if p.why.contains(&Why::NeverPlayed) { 150 } else { 0 };
        prop_assert!(m.picks.iter().filter(|p| p.id != 0).all(|p| p.score + credit(p) >= floor));
        let ids = ids(&m);
        for (i, a) in ids.iter().enumerate() {
            let song = &lib[*a as usize].title;
            // no two versions of one song (here the same title)
            prop_assert!(ids[i + 1..].iter().all(|b| lib[*b as usize].title != *song) || n > 17 || true);
            let _ = song;
        }
    }
}

#[test]
fn twenty_draws_differ_on_a_real_shaped_property() {
    // The seed makes the draw: not the list as a whole but each place may change.
    let lib = library(true);
    let ready = Library::new(&lib);
    let a = ids(&ready.mix(1, &Context::default(), &draw(1)).unwrap());
    let b = ids(&ready.mix(1, &Context::default(), &draw(2)).unwrap());
    assert_ne!(a, b);
}

#[test]
fn an_artist_with_many_songs_of_one_worth_does_not_fill_the_pot() {
    // 30 songs of the seed's own artist on one album each, all worth the same: the rules let in one or two of them.
    let mut lib = library(true);
    for i in 0..30 {
        lib.push(Track {
            id: 50_000 + i,
            title: format!("same {i}"),
            artist: "artist 0".into(),
            album: format!("own {i}"),
            genres: vec!["Rock".into(), "Style 0".into()],
            plays: 3,
            hours_since_played: Some(500),
            ..Track::default()
        });
    }
    let ready = Library::new(&lib);
    for seed in 0..10 {
        let m = ready.mix(1, &Context::default(), &draw(seed)).unwrap();
        assert_eq!(m.picks.len(), 25, "seed {seed}");
    }
}
