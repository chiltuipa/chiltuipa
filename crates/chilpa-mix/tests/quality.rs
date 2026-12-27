//! Lists measured, not judged by feeling. A made-up library with the faults of
//! real ones: two thirds of the songs carry only "Rock" or "Pop", a fifth no
//! genre at all, a tenth no year; the scenes overlap in time. The truth is the scene, which
//! no tag names. What was measured once on a real library
//! is in `docs/more-like-this.md`.
use chilpa_mix::{Context, Library, Options, Track};
use std::collections::HashSet;

const SCENES: i64 = 12;
const ARTISTS: i64 = 12;
const ALBUMS: i64 = 4;
const SONGS: i64 = 8;
const LEN: usize = 25;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

fn scene(id: i64) -> i64 {
    id / 10_000
}

fn library() -> Vec<Track> {
    let mut rng = Rng(1);
    let mut lib = Vec::new();
    for s in 0..SCENES {
        for a in 0..ARTISTS {
            for b in 0..ALBUMS {
                // The last album of each artist is a sampler of the scene, three artists on each.
                let sampler = b == ALBUMS - 1;
                for n in 0..if sampler { 2 } else { SONGS } {
                    let genre = match rng.below(15) {
                        0..=2 => None,
                        3..=4 => Some(format!("Scene {s}")),
                        _ => Some(if s % 2 == 0 { "Rock" } else { "Pop" }.to_string()),
                    };
                    lib.push(Track {
                        id: s * 10_000 + a * 100 + b * 10 + n,
                        title: format!("song {a} {b} {n}"),
                        artist: format!("artist {s} {a}"),
                        album_artist: if sampler {
                            "Various".into()
                        } else {
                            String::new()
                        },
                        album: if sampler {
                            format!("sampler {s} {}", a / 3)
                        } else {
                            format!("album {s} {a} {b}")
                        },
                        genres: genre.into_iter().collect(),
                        ..Track::default()
                    });
                }
            }
        }
    }
    lib
}

/// Songs of the seed's scene by another artist: their share of all places, and of the songs by others that are there.
fn hits(lib: &[Track], list: &mut dyn FnMut(&Track) -> Vec<i64>) -> (f64, f64) {
    let mut others = 0;
    let (mut hit, mut places) = (0, 0);
    for seed in lib.iter().step_by(23) {
        let artist = |id: i64| id / 100;
        let list = list(seed);
        others += list
            .iter()
            .filter(|&&id| artist(id) != artist(seed.id))
            .count();
        hit += list
            .iter()
            .filter(|&&id| scene(id) == scene(seed.id) && artist(id) != artist(seed.id))
            .count();
        places += LEN - 1;
    }
    (
        hit as f64 / places as f64,
        hit as f64 / others.max(1) as f64,
    )
}

#[test]
fn clearly_better_than_the_same_genre_shuffled_and_than_chance() {
    let lib = library();
    let ready = Library::new(&lib);
    let mut rng = Rng(9);
    let mut pick = |from: Vec<i64>| -> Vec<i64> {
        (0..(LEN - 1).min(from.len()))
            .map(|_| from[rng.below(from.len() as u64) as usize])
            .collect()
    };
    let (chance, _) = hits(&lib, &mut |_| pick(lib.iter().map(|t| t.id).collect()));
    let (genre, _) = hits(&lib, &mut |s| {
        pick(
            lib.iter()
                .filter(|t| t.genres.iter().any(|g| s.genres.contains(g)))
                .map(|t| t.id)
                .collect(),
        )
    });
    let lists = |variation| {
        hits(&lib, &mut |s| {
            ready
                .mix(
                    s.id,
                    &Context::default(),
                    &Options {
                        variation,
                        ..Options::default()
                    },
                )
                .unwrap()
                .picks
                .iter()
                .map(|p| p.id)
                .collect()
        })
    };
    let ((best, right), (again, right_again)) = (lists(0), lists(5));
    eprintln!("of the songs in the list: {right:.3}, again {right_again:.3}");
    // Where nothing exact is known the list ends early: places may stay empty, wrong songs may not come.
    assert!(
        right >= RIGHT && right_again >= RIGHT,
        "{right:.3}, again {right_again:.3}"
    );
    eprintln!("chance {chance:.3}, same genre {genre:.3}, the list {best:.3}, again {again:.3}");
    assert!(
        best > 2.0 * genre && again > 2.0 * genre,
        "chance {chance:.3}, same genre {genre:.3}, list {best:.3}, again {again:.3}"
    );
    assert!(
        best >= LIMIT && again >= LIMIT,
        "list {best:.3}, again {again:.3}"
    );
}

/// What the score reached when it was measured, less a little. Raise it with a better score.
const LIMIT: f64 = 0.68;
const RIGHT: f64 = 0.95;

#[test]
fn again_gives_mostly_other_songs() {
    let lib = library();
    let ready = Library::new(&lib);
    let list = |variation| {
        ready
            .mix(
                5,
                &Context::default(),
                &Options {
                    variation,
                    include_seed: false,
                    ..Options::default()
                },
            )
            .unwrap()
    };
    let ids = |v| list(v).picks.iter().map(|p| p.id).collect::<HashSet<i64>>();
    let same = ids(0).intersection(&ids(1)).count();
    assert!(same <= LEN / 2, "{same} of {LEN} songs are the same");
}
