//! The measure of #266: 40 well-known songs typed the way people type them, against a library of a few of
//! them and the answers of a source shaped like a real service's (the cover bands' records of the same
//! name, karaoke, tributes, namesakes, the original with or without the source's own "top").
//! The right recording has to be among the first three rows of the page; the old page (the library, then
//! the source's records, songs and playlists as they came) is counted the same way, for the figures.

use chilpa_rank::{arrange, Candidate, Kind};

const SONGS: [(&str, &str); 40] = [
    ("Mississippi Queen", "Mountain"),
    ("Yesterday", "The Beatles"),
    ("Hotel California", "Eagles"),
    ("Bohemian Rhapsody", "Queen"),
    ("Stairway to Heaven", "Led Zeppelin"),
    ("Smells Like Teen Spirit", "Nirvana"),
    ("Imagine", "John Lennon"),
    ("Hey Jude", "The Beatles"),
    ("Purple Haze", "Jimi Hendrix"),
    ("Sweet Child o' Mine", "Guns N' Roses"),
    ("Comfortably Numb", "Pink Floyd"),
    ("Back in Black", "AC/DC"),
    ("Paranoid", "Black Sabbath"),
    ("Space Oddity", "David Bowie"),
    ("Wish You Were Here", "Pink Floyd"),
    ("Layla", "Derek and the Dominos"),
    ("Born to Run", "Bruce Springsteen"),
    ("Roxanne", "The Police"),
    ("Africa", "Toto"),
    ("Take on Me", "a-ha"),
    ("Superstition", "Stevie Wonder"),
    ("Let It Be", "The Beatles"),
    ("Heroes", "David Bowie"),
    ("Black Dog", "Led Zeppelin"),
    ("Riders on the Storm", "The Doors"),
    ("Fortunate Son", "Creedence Clearwater Revival"),
    ("Blue Monday", "New Order"),
    ("Heart of Glass", "Blondie"),
    ("Albatross", "Fleetwood Mac"),
    ("Hurt", "Johnny Cash"),
    ("Nantucket Sleighride", "Mountain"),
    ("Don't Stop Believin'", "Journey"),
    ("Karma Police", "Radiohead"),
    ("Wonderwall", "Oasis"),
    ("Losing My Religion", "R.E.M."),
    ("Under Pressure", "Queen"),
    ("Brown Sugar", "The Rolling Stones"),
    ("Whole Lotta Love", "Led Zeppelin"),
    ("Blackbird", "The Beatles"),
    ("Time", "Pink Floyd"),
];

fn row(kind: Kind, title: &str, by: &str, top: bool, library: bool) -> Candidate {
    Candidate {
        kind,
        title: title.into(),
        by: by.into(),
        album: String::new(),
        top,
        library,
        ..Default::default()
    }
}

/// How people type it: 14 the title, 17 artist and title in either order, 9 with one slip (two letters of
/// the longest word swapped).
fn typed(at: usize) -> String {
    let (title, artist) = SONGS[at];
    let slip = |text: &str| {
        let mut words: Vec<Vec<char>> = text.split(' ').map(|w| w.chars().collect()).collect();
        let longest = (0..words.len()).max_by_key(|&i| words[i].len()).unwrap();
        let w = &mut words[longest];
        let n = w.len();
        w.swap(n / 2, n / 2 + 1);
        words
            .iter()
            .map(|w| w.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join(" ")
    };
    match at {
        0..=13 => title.to_lowercase(),
        14..=30 => if at.is_multiple_of(2) {
            format!("{artist} {title}")
        } else {
            format!("{title} {artist}")
        }
        .to_lowercase(),
        31..=34 => slip(&title.to_lowercase()),
        _ => format!("{} {}", artist.to_lowercase(), slip(&title.to_lowercase())),
    }
}

/// What the library holds: one song in three, with the record and the artist, and one namesake.
fn library(at: usize) -> Vec<Candidate> {
    let (title, artist) = SONGS[at];
    if !at.is_multiple_of(3) {
        return Vec::new();
    }
    vec![
        row(Kind::Artist, artist, "", false, true),
        row(Kind::Album, &format!("{artist} Live"), artist, false, true),
        row(Kind::Song, title, artist, false, true),
    ]
}

/// What a source answers: records by cover bands first, as it did for the song that began this, the songs
/// with the original in the first or second place (after an unmarked cover for one in four), and for two
/// songs in three the source's own "top".
/// `mode` 0: the source names its best for two songs in three; 1: it names none; 2: it names a wrong one
/// (another song with the words in its title, or the live version), the way a service can be wrong.
fn answer(at: usize, mode: u8) -> Vec<Candidate> {
    let (title, artist) = SONGS[at];
    let mut out = vec![
        row(
            Kind::Artist,
            &format!("{artist} Tribute Band"),
            "",
            false,
            false,
        ),
        row(Kind::Artist, artist, "", false, false),
    ];
    for band in [
        "Karaoke Stars",
        "The Cover Kings",
        "Studio Players",
        "Lullaby Renditions",
        "Tribute Heroes",
        "Rock Revival",
        "Hit Factory",
    ] {
        out.push(row(Kind::Album, title, band, false, false));
        out.push(row(
            Kind::Album,
            &format!("{title}: The Tribute"),
            band,
            false,
            false,
        ));
    }
    let original = row(
        Kind::Song,
        title,
        artist,
        mode == 0 && !at.is_multiple_of(3),
        false,
    );
    let mut songs = vec![
        row(
            Kind::Song,
            &format!("{title} (Karaoke Version)"),
            "Karaoke Stars",
            false,
            false,
        ),
        row(Kind::Song, title, "Studio Players", false, false),
        row(
            Kind::Song,
            &format!("{title} (Live)"),
            artist,
            mode == 2 && at.is_multiple_of(2),
            false,
        ),
        row(
            Kind::Song,
            &format!("{title} (2009 Remaster)"),
            artist,
            false,
            false,
        ),
        row(Kind::Song, &format!("{title} (Live)"), artist, false, false),
        row(
            Kind::Song,
            &format!("Not {title}"),
            "Somebody",
            mode == 2,
            false,
        ),
    ];
    songs.insert(if at % 4 == 3 { 1 } else { at % 2 }, original);
    out.extend(songs);
    out.push(row(
        Kind::Album,
        &format!("Best of {artist}"),
        artist,
        false,
        false,
    ));
    out.push(row(
        Kind::Playlist,
        &format!("This is {artist}"),
        "",
        false,
        false,
    ));
    out
}

fn right(c: &Candidate, at: usize) -> bool {
    c.kind == Kind::Song && c.title == SONGS[at].0 && c.by == SONGS[at].1
}

/// The old page: the library's artists, records and songs, then the source's records, songs and playlists
/// (its artists were not shown).
fn before(at: usize, mode: u8) -> Vec<Candidate> {
    let (lib, src) = (library(at), answer(at, mode));
    let pick = |from: &[Candidate], kind| {
        from.iter()
            .filter(|c| c.kind == kind)
            .cloned()
            .collect::<Vec<_>>()
    };
    [Kind::Artist, Kind::Album, Kind::Song]
        .into_iter()
        .flat_map(|k| pick(&lib, k))
        .chain(
            [Kind::Album, Kind::Song, Kind::Playlist]
                .into_iter()
                .flat_map(|k| pick(&src, k)),
        )
        .collect()
}

fn after(at: usize, mode: u8) -> Vec<Candidate> {
    let all: Vec<Candidate> = library(at).into_iter().chain(answer(at, mode)).collect();
    let order = arrange(&typed(at), &all);
    order
        .best
        .into_iter()
        .chain(order.groups.iter().flat_map(|g| g.iter().take(5).copied()))
        .map(|i| all[i].clone())
        .collect()
}

fn count(mode: u8) -> (usize, usize, Vec<String>) {
    let first3 = |rows: Vec<Candidate>, at| rows.iter().take(3).any(|c| right(c, at));
    let old = (0..40).filter(|&at| first3(before(at, mode), at)).count();
    let new: Vec<usize> = (0..40).filter(|&at| first3(after(at, mode), at)).collect();
    // The studio recording is the very first row, before its live and remastered versions.
    let first = (0..40)
        .filter(|&at| after(at, mode).first().is_some_and(|c| right(c, at)))
        .count();
    let missed = (0..40)
        .filter(|at| !new.contains(at))
        .map(|at| format!("{} ({})", typed(at), SONGS[at].0))
        .collect();
    let _ = first;
    (old, new.len(), missed)
}

#[test]
fn the_right_recording_is_among_the_first_three_rows_for_at_least_36_of_40_with_a_best_a_wrong_best_or_none(
) {
    for (mode, name) in [
        (0, "the source names its best"),
        (1, "the source names none"),
        (2, "the source names a wrong one"),
    ] {
        let (old, new, missed) = count(mode);
        eprintln!("{name}: first three rows: before {old} of 40, after {new} of 40; missed after: {missed:?}");
        assert!(new >= 36, "{name}: after {new} of 40; missed {missed:?}");
        // A wrong "best" does not take the first row from the exact title, nor from the exact artist and title.
        let from = 0;
        let first = (from..40)
            .filter(|&at| after(at, mode).first().is_some_and(|c| right(c, at)))
            .count();
        assert!(
            first >= (40 - from) - 4,
            "{name}: the studio recording is the first row for {first} of {} only",
            40 - from
        );
    }
}

#[test]
fn live_typed_puts_the_live_recording_first_and_otherwise_the_studio_one_stays_ahead_of_it() {
    let all = answer(1, 1);
    let live = arrange("yesterday live", &all);
    assert!(
        all[live.best.unwrap()].title.contains("Live"),
        "typed, the live one is meant"
    );
    let studio = arrange("yesterday the beatles", &all);
    assert_eq!(all[studio.best.unwrap()].title, "Yesterday");
}

#[test]
fn a_wrong_best_does_not_beat_the_exact_artist_and_title() {
    let all = answer(1, 2);
    let order = arrange("yesterday the beatles", &all);
    let best = &all[order.best.unwrap()];
    assert_eq!(
        (best.title.as_str(), best.by.as_str()),
        ("Yesterday", "The Beatles")
    );
}

/// What a service answers for a title many bands have recorded, as the real ones do (#266, the report of the
/// seventh row): rows of one-off names with exactly the title first, and the original's own rows (the studio
/// song, the same song on its best-of, the live and the remastered ones) at places 4 to 10, with no "top".
fn crowded(at: usize) -> Vec<Candidate> {
    let (title, artist) = SONGS[at];
    let bands = [
        "Studio Players",
        "The Cover Kings",
        "Hit Factory",
        "Rock Revival",
        "Bar Band Boys",
        "Jam Session",
        "Garage Heroes",
        "Lounge Trio",
    ];
    let mut out: Vec<Candidate> = Vec::new();
    let mut original = vec![
        Candidate {
            kind: Kind::Song,
            title: title.into(),
            by: artist.into(),
            album: format!("{artist}: the first record"),
            top: false,
            library: false,
            ..Default::default()
        },
        Candidate {
            kind: Kind::Song,
            title: title.into(),
            by: artist.into(),
            album: format!("Best of {artist}"),
            top: false,
            library: false,
            ..Default::default()
        },
        Candidate {
            kind: Kind::Song,
            title: format!("{title} (Live)"),
            by: artist.into(),
            album: "Live".into(),
            top: false,
            library: false,
            ..Default::default()
        },
        Candidate {
            kind: Kind::Song,
            title: format!("{title} (2009 Remaster)"),
            by: artist.into(),
            album: "Remastered".into(),
            top: false,
            library: false,
            ..Default::default()
        },
        Candidate {
            kind: Kind::Album,
            title: title.into(),
            by: artist.into(),
            album: String::new(),
            top: false,
            library: false,
            ..Default::default()
        },
    ];
    // Four to ten places before the first of the original's rows: one-off names that hold exactly the title.
    let before = 3 + at % 7;
    for (n, band) in bands.iter().cycle().take(before + 4).enumerate() {
        out.push(Candidate {
            kind: if n % 3 == 2 { Kind::Album } else { Kind::Song },
            title: title.into(),
            by: (*band).into(),
            album: format!("Hits {n}"),
            top: false,
            library: false,
            ..Default::default()
        });
        if n == before - 1 {
            out.append(&mut original);
        }
    }
    out
}

fn place(rows: &[Candidate], at: usize) -> Option<usize> {
    rows.iter()
        .position(|c| c.kind == Kind::Song && c.title == SONGS[at].0 && c.by == SONGS[at].1)
}

fn page(order: chilpa_rank::Order, all: &[Candidate]) -> Vec<Candidate> {
    order
        .best
        .into_iter()
        .chain(order.groups.iter().flat_map(|g| g.iter().take(5).copied()))
        .map(|i| all[i].clone())
        .collect()
}

#[test]
fn the_original_of_a_title_that_many_have_recorded_is_in_the_first_three_from_the_rows_alone() {
    let songs: Vec<usize> = (0..16).collect();
    let (mut old_source, mut old_rank, mut new_rank) = (0, 0, 0);
    let mut missed = Vec::new();
    for &at in &songs {
        let all = crowded(at);
        let typed = SONGS[at].0.to_lowercase();
        let in_source = place(&all, at).unwrap();
        assert!(
            (3..=9).contains(&in_source),
            "the shape: the original is at place {} of the source",
            in_source + 1
        );
        old_source += usize::from(in_source < 3);
        old_rank += usize::from(
            place(&page(chilpa_rank::arrange_alone(&typed, &all), &all), at).is_some_and(|p| p < 3),
        );
        let found = place(&page(arrange(&typed, &all), &all), at);
        new_rank += usize::from(found.is_some_and(|p| p < 3));
        if !found.is_some_and(|p| p < 3) {
            missed.push(typed);
        }
    }
    eprintln!("many covers, no best named, the original at places 4 to 10 of the source: first three rows, source order {old_source} of 16, #272's order {old_rank} of 16, now {new_rank} of 16; missed {missed:?}");
    assert!(new_rank >= 15, "{new_rank} of 16; missed {missed:?}");
}

#[test]
fn a_cover_the_listener_names_is_first_and_a_modern_song_is_not_pushed_down_by_an_older_namesake() {
    let all = crowded(0);
    let mut with_cover = all.clone();
    with_cover.push(Candidate {
        kind: Kind::Song,
        title: "Mississippi Queen".into(),
        by: "Ozzy Osbourne".into(),
        album: "Covers".into(),
        top: false,
        library: false,
        ..Default::default()
    });
    let order = arrange("mississippi queen ozzy osbourne", &with_cover);
    assert_eq!(
        with_cover[order.best.unwrap()].by,
        "Ozzy Osbourne",
        "named, it is what was meant"
    );
    // "Hurt": an older song of a name held on four records, and a modern one the source calls its best.
    let mut hurt: Vec<Candidate> = (0..4)
        .map(|n| Candidate {
            kind: Kind::Song,
            title: "Hurt".into(),
            by: "Old Timer".into(),
            album: format!("Record {n}"),
            top: false,
            library: false,
            ..Default::default()
        })
        .collect();
    hurt.push(Candidate {
        kind: Kind::Song,
        title: "Hurt".into(),
        by: "Modern Star".into(),
        album: "New".into(),
        top: true,
        library: false,
        ..Default::default()
    });
    let order = arrange("hurt", &hurt);
    assert_eq!(
        hurt[order.best.unwrap()].by,
        "Modern Star",
        "the source's best of the title stays first"
    );
}

/// The shape of a real answer (made-up names): six records named like the song by unknown names and a
/// karaoke channel first, then fourteen tracks where one artist holds ten rows on eight records.
fn real_shape() -> Vec<Candidate> {
    let mut rows: Vec<Candidate> = [
        "Blackout Lane",
        "Audio Pyre",
        "Tractor Girl",
        "Cry Baby Blues",
        "Gorgo Lord",
        "The Karaoke Channel",
    ]
    .iter()
    .map(|by| Candidate {
        kind: Kind::Album,
        title: "Delta Dawn Road".into(),
        by: (*by).into(),
        album: String::new(),
        top: false,
        library: false,
        ..Default::default()
    })
    .collect();
    for (title, album) in [
        ("Delta Dawn Road", "Highlands"),
        ("Delta Dawn Road (Album Version)", "The Best Of Ridgeline"),
        ("Delta Dawn Road", "Highlands"),
        ("Delta Dawn Road", "Over The Hill"),
        ("Delta Dawn Road", "Super Hits"),
        ("Delta Dawn Road (Album Version)", "Flowers"),
        (
            "Delta Dawn Road (Live at New Years 1971)",
            "Live in the 70s",
        ),
        ("Delta Dawn Road", "Best Of Ridgeline"),
    ] {
        rows.push(Candidate {
            kind: Kind::Song,
            title: title.into(),
            by: "Ridgeline".into(),
            album: album.into(),
            top: false,
            library: false,
            ..Default::default()
        });
    }
    rows
}

#[test]
fn a_real_shaped_answer_puts_the_song_of_the_artist_with_most_records_first_with_the_artist_typed_or_not(
) {
    let rows = real_shape();
    for typed in [
        "delta dawn road",
        "delta dawn road ridgeline",
        "ridgeline delta dawn road",
    ] {
        let order = arrange(typed, &rows);
        let best = &rows[order.best.unwrap()];
        assert_eq!(
            (best.kind, best.by.as_str(), best.album.as_str()),
            (Kind::Song, "Ridgeline", "Highlands"),
            "{typed}: the studio record comes before the best-of and the live one"
        );
        let first_songs: Vec<usize> = order.groups[1].iter().copied().take(3).collect();
        assert!(
            first_songs.iter().all(|&i| rows[i].by == "Ridgeline"),
            "{typed}: the songs group leads with the artist's songs"
        );
    }
    // Before: the order of #272 puts the unknown names' songs and records where the source had them.
    let alone = chilpa_rank::arrange_alone("delta dawn road", &rows);
    eprintln!(
        "real shape, title alone: best before is an album: {}",
        rows[alone.best.unwrap()].kind == Kind::Album
            || rows[alone.best.unwrap()].by != "Ridgeline"
    );
}
