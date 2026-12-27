//! A made-up library whose tags are as poor as real ones, and 25 seeds with who fits and who does not.
//!
//! Of all songs a third is tagged "Rock" or "Rock Music", one in seven has no genre, one in three carries
//! the year of a reissue. There are live and bonus songs, intros, speeches by nobody, samplers, classical
//! music under its performers, two in five artists without any exact genre, one exact genre in ten that is wrong, and artists in three spellings. `artists.txt` and `seeds.txt` say where the
//! names come from.
use chilpa_mix::{kind_of, Track};
use std::collections::HashMap;

pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

/// What is true of a song, whatever its tags say.
pub struct Truth {
    pub artist: String,
    pub style: String,
    /// The years when it came out first.
    pub year: u16,
    pub early: bool,
}

pub struct Seed {
    pub artist: String,
    pub id: i64,
    pub fits: Vec<String>,
    pub misfits: Vec<String>,
}

#[derive(Default)]
pub struct Made {
    pub tracks: Vec<Track>,
    pub truth: HashMap<i64, Truth>,
}

fn list(s: &str, at: char) -> Vec<String> {
    s.split(at)
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

/// Three ways real files write one artist.
fn spelling(artist: &str, rng: &mut Rng) -> String {
    match (rng.below(6), artist.strip_prefix("The ")) {
        (0, Some(rest)) => rest.to_string(),
        (1, Some(rest)) => format!("{rest}, The"),
        (0, None) => artist.to_uppercase(),
        (1, None) if artist.contains(" & ") => artist.replace(" & ", " and "),
        _ => artist.to_string(),
    }
}

impl Made {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        artist: &str,
        shown: String,
        album: &str,
        title: String,
        genre: &str,
        year: u16,
        _tagged: u16,
        ms: u64,
        style: &str,
        early: bool,
    ) -> i64 {
        let id = self.tracks.len() as i64 + 1;
        let genres: Vec<String> = if genre.is_empty() {
            Vec::new()
        } else {
            vec![genre.to_string()]
        };
        self.tracks.push(Track {
            id,
            kind: kind_of(&title, &genres, ms),
            title,
            artist: shown,
            album: album.to_string(),
            genres,
            ..Track::default()
        });
        self.truth.insert(
            id,
            Truth {
                artist: artist.to_string(),
                style: style.to_string(),
                year,
                early,
            },
        );
        id
    }
}

pub fn library() -> (Made, Vec<Seed>) {
    let mut made = Made::default();
    let mut rng = Rng(7);
    let mut names: Vec<(String, String, String)> = Vec::new();
    let exact: Vec<String> = include_str!("artists.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .flat_map(|l| list(l.split('|').nth(2).unwrap(), ','))
        .collect();
    for line in include_str!("artists.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let f: Vec<&str> = line.split('|').collect();
        let (style, broad, narrow) = (f[0].trim(), f[1].trim(), list(f[2], ','));
        let (from, to): (u16, u16) = (f[3].parse().unwrap(), f[4].parse().unwrap());
        let mut artists = list(f[6], ';');
        let real = artists.len();
        artists.extend((1..=f[5].parse::<usize>().unwrap()).map(|n| format!("{style} band {n}")));
        for (nth, artist) in artists.iter().enumerate() {
            names.push((artist.clone(), style.into(), broad.into()));
            // The White Stripes are the case this began with: nothing but "Rock Music".
            let coarse = artist == "The White Stripes" || rng.below(5) < 2;
            let first = from + rng.below(u64::from((to - from) / 2 + 1)) as u16;
            for album in 0..if nth < real {
                4 + rng.below(7)
            } else {
                2 + rng.below(3)
            } {
                let year = (first + album as u16 * 2).min(to);
                let tagged = if rng.below(3) == 0 {
                    2000 + rng.below(24) as u16
                } else {
                    year
                };
                let genre = match rng.below(100) {
                    0..=14 => "",
                    15..=16 if !coarse => exact[rng.below(exact.len() as u64) as usize].as_str(),
                    17..=37 if !coarse => narrow[rng.below(narrow.len() as u64) as usize].as_str(),
                    _ => broad,
                };
                let live = album == 3;
                let shown = spelling(artist, &mut rng);
                for n in 0..8 {
                    let (title, ms) = match (n, live) {
                        (0, true) => ("Intro".to_string(), 50_000),
                        (7, true) => ("Applause".to_string(), 70_000),
                        // Live and bonus songs are songs of the first record again.
                        (_, true) => (format!("{artist} song 0-{n} (Live)"), 260_000),
                        _ => (
                            format!("{artist} song {album}-{n}"),
                            180_000 + rng.below(90) * 1000,
                        ),
                    };
                    let name = if live {
                        format!("{artist} Live")
                    } else {
                        format!("{artist} album {album}")
                    };
                    made.add(
                        artist,
                        shown.clone(),
                        &name,
                        title,
                        genre,
                        year,
                        tagged,
                        ms,
                        style,
                        false,
                    );
                }
            }
        }
    }
    for (album, year, early) in [
        ("Led Zeppelin", 1969, true),
        ("Led Zeppelin II", 1969, true),
        ("Led Zeppelin III", 1970, true),
        ("Houses of the Holy", 1973, false),
        ("Presence", 1976, false),
        ("In Through the Out Door", 1979, false),
    ] {
        for n in 0..8 {
            let genre = match (early, n % 4) {
                (true, 0..=1) => "Blues Rock",
                (false, 0..=1) => "Hard Rock",
                _ => "Rock",
            };
            made.add(
                "Led Zeppelin",
                "Led Zeppelin".into(),
                album,
                format!("{album} song {n}"),
                genre,
                year,
                2014,
                250_000,
                "zeppelin",
                early,
            );
        }
    }
    let composers = [
        "Johann Sebastian Bach",
        "Gustav Mahler",
        "Ludwig van Beethoven",
        "Wolfgang Amadeus Mozart",
        "Johannes Brahms",
        "Franz Schubert",
    ];
    let mut classical = Vec::new();
    for performer in [
        "Glenn Gould",
        "Berliner Philharmoniker",
        "Wiener Philharmoniker",
        "András Schiff",
        "Alfred Brendel",
        "Concerto Köln",
        "Martha Argerich",
        "Mariss Jansons",
        "Eugene Ormandy",
        "Maurizio Pollini",
    ] {
        for album in 0..10u64 {
            let who = rng.below(6) as usize;
            for n in 0..10 {
                let id = made.add(
                    performer,
                    performer.into(),
                    &format!("{performer} plays {} {album}", composers[who]),
                    format!("{} work {album}: {n}", composers[who]),
                    if album % 4 == 0 { "" } else { "Classical" },
                    1960 + album as u16 * 4,
                    1990 + album as u16,
                    400_000,
                    "classical",
                    false,
                );
                made.tracks[id as usize - 1].composers = vec![composers[who].into()];
                classical.push(id);
            }
        }
    }
    // Samplers: twenty bands that share no more than a broad genre, and small ones of one style.
    for sampler in 0..60 {
        let small = sampler % 2 == 1;
        let (_, style, broad) = names[rng.below(names.len() as u64) as usize].clone();
        let from: Vec<_> = names
            .iter()
            .filter(|n| if small { n.1 == style } else { n.2 == broad })
            .cloned()
            .collect();
        for n in 0..if small { 6 } else { 20 } {
            let (artist, style, broad) = from[rng.below(from.len() as u64) as usize].clone();
            let id = made.add(
                &artist,
                artist.clone(),
                &format!("Sampler {sampler}"),
                format!("{artist} sampled {n}"),
                &broad,
                1980,
                2010,
                200_000,
                &style,
                false,
            );
            made.tracks[id as usize - 1].album_artist = "Various Artists".into();
        }
    }
    // Nobody: speeches, crowds, songs of "Various Artists".
    for n in 0..600 {
        let (shown, title, ms) = match n % 5 {
            0 => ("[Unknown Artist]", format!("Speech {n}"), 53_000),
            1 => ("Unknown Artist", format!("Track {n}"), 180_000),
            2 => ("Various Artists", format!("Song {n}"), 200_000),
            3 => ("<unknown>", format!("Introduction {n}"), 90_000),
            _ => ("", format!("Untitled {n}"), 120_000),
        };
        made.add(
            "",
            shown.into(),
            &format!("Box {}", n / 20),
            title,
            ["Rock Music", "Rock", "", "Pop"][n % 4],
            0,
            2023,
            ms,
            "nobody",
            false,
        );
    }
    let mut seeds = Vec::new();
    for line in include_str!("seeds.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let f: Vec<&str> = line.split('|').map(str::trim).collect();
        // The seed is the artist's most ordinary song: the broad genre, the year of a reissue.
        let style = made
            .truth
            .values()
            .find(|t| t.artist == f[0] && t.style != "nobody")
            .unwrap_or_else(|| panic!("{} has no songs", f[0]))
            .style
            .clone();
        let genre = names
            .iter()
            .find(|n| n.0 == f[0])
            .map_or(
                if style == "classical" {
                    "Classical"
                } else {
                    "Rock"
                },
                |n| n.2.as_str(),
            )
            .to_string();
        let id = made.add(
            f[0],
            f[0].into(),
            &format!("{} (reissue)", f[1]),
            f[1].into(),
            &genre,
            1,
            2023,
            240_000,
            &style,
            true,
        );
        if style == "classical" {
            made.tracks[id as usize - 1].composers =
                vec![composers[usize::from(f[0] != "Glenn Gould")].into()];
        }
        seeds.push(Seed {
            artist: f[0].into(),
            id,
            fits: list(f[2], ';'),
            misfits: list(f[3], ';'),
        });
    }
    (made, seeds)
}

impl Truth {
    pub fn is_in(&self, names: &[String]) -> bool {
        names.iter().any(|n| match n.strip_prefix('@') {
            Some(style) => style == self.style,
            None => match n.split_once('/') {
                Some((artist, era)) => artist == self.artist && self.early == (era == "early"),
                None => *n == self.artist,
            },
        })
    }
}

#[derive(Default, Clone, Copy)]
pub struct Figures {
    pub places: usize,
    pub fit: usize,
    pub misfit: usize,
    pub untrue: usize,
}

/// Judges a list by what is true. `picks` are ids with the reason in plain English, without the seed.
pub fn judge(made: &Made, seed: &Seed, picks: &[(i64, String)]) -> Figures {
    let mut f = Figures {
        places: picks.len(),
        ..Figures::default()
    };
    let start = &made.truth[&seed.id];
    for (id, reason) in picks {
        let t = &made.truth[id];
        let wrong = t.style == "nobody" || t.is_in(&seed.misfits);
        f.misfit += usize::from(wrong);
        f.fit += usize::from(!wrong && (t.artist == start.artist || t.is_in(&seed.fits)));
        let tags = &made.tracks[*id as usize - 1].genres;
        // A year said as a reason must be the song's own, a genre must be on the song.
        let untrue = reason.to_lowercase().split(", ").any(|r| {
            let inside = r.split_once('(').map(|(_, x)| x.trim_end_matches(')'));
            let year = r
                .strip_prefix("from around ")
                .or(r.strip_prefix("from "))
                .or(if r.starts_with("same year") {
                    inside
                } else {
                    None
                });
            // Said of the artist: a song of it must carry the genre.
            let plays = r.strip_prefix("artist plays ").or(r
                .strip_prefix("similar artists play ")
                .map(|x| x.trim_end_matches(" too")));
            let genre = if r.starts_with("same genre") || r.starts_with("related genre") {
                inside
            } else {
                None
            };
            year.is_some_and(|y| y.parse() != Ok(t.year))
                || (r.starts_with("same year") && t.year != start.year)
                || genre.is_some_and(|g| !tags.iter().any(|t| t.to_lowercase() == g))
                || plays.is_some_and(|g| {
                    !made.tracks.iter().any(|x| {
                        made.truth[&x.id].artist == t.artist
                            && x.genres.iter().any(|y| y.to_lowercase() == g)
                    })
                })
                || (r.starts_with("same artist") && t.artist != start.artist)
        });
        f.untrue += usize::from(untrue);
    }
    f
}
