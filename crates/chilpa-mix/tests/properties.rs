//! Properties on generated libraries full of ties and copies.
use chilpa_mix::{mix, Alike, Context, Kind, Options, Playlist, Track, MAX_LEN};
use proptest::prelude::*;
use std::collections::HashSet;

fn track() -> impl Strategy<Value = Track> {
    (
        0i64..40,
        0usize..4,
        0usize..3,
        0usize..3,
        prop::collection::vec(0usize..4, 0..3),
        0u8..3,
        any::<bool>(),
        0u8..6,
        prop::option::of(0u32..20),
    )
        .prop_map(
            |(id, artist, album, title, genres, kind, liked, rating, hours)| Track {
                id,
                title: ["", "One", "two"][title].into(),
                artist: ["", "A", "B", "c"][artist].into(),
                album: ["", "X", "Y"][album].into(),
                genres: genres
                    .into_iter()
                    .map(|g| ["Jazz", "rock", "", "Pop"][g].to_string())
                    .collect(),
                kind: [Kind::Music, Kind::Music, Kind::Spoken][kind as usize],
                liked,
                rating,
                hours_since_played: hours,
                ..Track::default()
            },
        )
}

fn opts() -> impl Strategy<Value = Options> {
    (
        0usize..60,
        0u64..4,
        any::<bool>(),
        0usize..4,
        0usize..4,
        0u32..10,
        0u32..400,
    )
        .prop_map(
            |(len, variation, include_seed, max_per_artist, max_per_album, h, min_score)| Options {
                len,
                variation,
                include_seed,
                max_per_artist: if max_per_artist == 3 {
                    usize::MAX
                } else {
                    max_per_artist
                },
                max_per_album: if max_per_album == 3 {
                    usize::MAX
                } else {
                    max_per_album
                },
                loosen: variation % 2 == 0,
                min_hours_since_played: h,
                min_score,
                skip: vec![3, 4],
                draw: (variation % 2 == 1).then_some(variation * 7),
                recent: vec![chilpa_mix::Recent {
                    id: 6,
                    days: variation as u32,
                    same_song: true,
                }],
                fresh: variation as usize,
            },
        )
}

proptest! {
    #[test]
    fn holds_for_any_library(lib in prop::collection::vec(track(), 0..60), seed in 0i64..45, o in opts(), co in prop::collection::btree_map(0i64..40, 0u32..5, 0..5)) {
        let ctx = Context { played_together: co, alike: vec![Alike { artist: "a".into(), names: vec!["b".into(), "C".into()], source: "x".into() }], playlists: vec![Playlist { name: "l".into(), songs: vec![1, 2, 99] }], sounds_like: vec![2, 5], nearness: [(7, 900), (8, 5000)].into() };
        let r = mix(seed, &lib, &ctx, &o);
        let Ok(m) = r else {
            prop_assert!(!lib.iter().any(|t| t.id == seed));
            return Ok(());
        };
        // length limit
        prop_assert!(m.picks.len() <= o.len.min(MAX_LEN));
        // no duplicate ids
        let ids: HashSet<i64> = m.picks.iter().map(|p| p.id).collect();
        prop_assert_eq!(ids.len(), m.picks.len());
        // the seed is first when included (and room exists), and nowhere else
        let seed_at: Vec<usize> = m.picks.iter().enumerate().filter(|(_, p)| p.id == seed).map(|(i, _)| i).collect();
        if o.include_seed && o.len > 0 { prop_assert_eq!(&seed_at, &vec![0]); } else { prop_assert!(seed_at.is_empty()); }
        // reasons never empty
        prop_assert!(m.picks.iter().all(|p| !p.reason.is_empty() && !p.why.is_empty()));
        // skipped and spoken songs never chosen
        prop_assert!(!ids.contains(&3) || seed == 3);
        for p in m.picks.iter().filter(|p| p.id != seed) {
            let t = lib.iter().find(|t| t.id == p.id).unwrap();
            prop_assert_eq!(t.kind, Kind::Music);
            if let Some(h) = t.hours_since_played { prop_assert!(h >= o.min_hours_since_played); }
        }
        // no artist twice in a row while another one was left: only at the end
        let artist = |id: i64| lib.iter().find(|t| t.id == id).unwrap().artist.to_lowercase();
        let rest: Vec<String> = m.picks.iter().filter(|p| p.id != seed).map(|p| artist(p.id)).collect();
        if let Some(i) = rest.windows(2).position(|w| !w[0].is_empty() && w[0] == w[1]) {
            prop_assert!(rest[i..].iter().all(|a| *a == rest[i]));
        }
        // no reason is a number without words or an empty name
        prop_assert!(m.picks.iter().all(|p| !p.reason.contains("()")));
        // deterministic, and independent of copies of the rows
        prop_assert_eq!(&mix(seed, &lib, &ctx, &o).unwrap(), &m);
        let mut doubled = lib.clone();
        doubled.extend(lib.iter().cloned());
        prop_assert_eq!(&mix(seed, &doubled, &ctx, &o).unwrap(), &m);
    }
}
