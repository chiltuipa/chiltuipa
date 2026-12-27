//! The words of a search that name a kind (#308): `album`, `artist`, `song`, `playlist` before or after the
//! words, small words that cost nothing, the keyword that finds nothing by itself. All names are made up.
use chilpa_rank::{arrange_for, parse, Candidate, Kind};

fn make(kind: Kind, title: &str, by: &str, album: &str) -> Candidate {
    Candidate {
        kind,
        title: title.into(),
        by: by.into(),
        album: album.into(),
        library: true,
        ..Default::default()
    }
}

/// What a library and a service hold, with the traps of the issue: a record found only through its song, an
/// artist and an orchestra with "Artists" in the name, titles that begin with a keyword.
fn rows() -> Vec<Candidate> {
    vec![
        make(
            Kind::Song,
            "Lantern Road",
            "Zorvak Lindqvist",
            "Alone In Quenby Harbor",
        ),
        make(
            Kind::Song,
            "Quenby Harbor Blues",
            "Pell Orrin",
            "Dock Songs",
        ),
        make(Kind::Artist, "Various Artists", "", ""),
        make(Kind::Artist, "Bellwether Artists Orchestra", "", ""),
        make(Kind::Song, "Mississippi Dusk", "Harlan Voss", "Dusk"),
        make(Kind::Song, "Harlan Voss", "Somebody Else", "Namesake"),
        make(Kind::Artist, "Harlan Voss", "", ""),
        make(
            Kind::Album,
            "Alone In Quenby Harbor",
            "Zorvak Lindqvist",
            "",
        ),
        make(Kind::Artist, "Zorvak Lindqvist", "", ""),
        make(Kind::Album, "Artist Unknown", "Pell Orrin", ""),
        make(Kind::Song, "Album Of The Decade", "Pell Orrin", "Decade"),
        make(Kind::Song, "Song Seven", "Harlan Voss", "Dusk"),
        make(Kind::Playlist, "Quenby Mix", "", ""),
        make(Kind::Playlist, "Harbor Radio", "", ""),
        make(Kind::Song, "Zorvak Lindqvist", "Somebody Else", "Namesake"),
    ]
}

fn best_of(line: &str) -> (Kind, String) {
    let found = rows();
    let parsed = parse(line, &[]);
    let order = arrange_for(&parsed.ranked(), &found, |c| parsed.worth(c));
    let at = order
        .best
        .unwrap_or_else(|| panic!("{line}: no top result"));
    (found[at].kind, found[at].title.clone())
}

#[test]
fn a_table_of_lines_with_a_word_for_the_kind_gives_that_kind_as_the_top_result() {
    let table: [(&str, Kind, &str); 28] = [
        (
            "album alone quenby harbor",
            Kind::Album,
            "Alone In Quenby Harbor",
        ),
        (
            "alone quenby harbor album",
            Kind::Album,
            "Alone In Quenby Harbor",
        ),
        (
            "album: alone quenby harbor",
            Kind::Album,
            "Alone In Quenby Harbor",
        ),
        (
            "ALBUM Alone Quenby Harbor",
            Kind::Album,
            "Alone In Quenby Harbor",
        ),
        ("alone quenby harbor", Kind::Album, "Alone In Quenby Harbor"),
        (
            "alone in quenby harbor",
            Kind::Album,
            "Alone In Quenby Harbor",
        ),
        (
            "alone the quenby harbor",
            Kind::Album,
            "Alone In Quenby Harbor",
        ),
        (
            "a alone quenby harbor album",
            Kind::Album,
            "Alone In Quenby Harbor",
        ),
        ("zorvak lindqvist artist", Kind::Artist, "Zorvak Lindqvist"),
        ("artist zorvak lindqvist", Kind::Artist, "Zorvak Lindqvist"),
        ("artist: zorvak lindqvist", Kind::Artist, "Zorvak Lindqvist"),
        ("Zorvak Lindqvist ARTIST", Kind::Artist, "Zorvak Lindqvist"),
        ("harlan voss artist", Kind::Artist, "Harlan Voss"),
        ("artist harlan voss", Kind::Artist, "Harlan Voss"),
        ("mississippi dusk song", Kind::Song, "Mississippi Dusk"),
        ("song mississippi dusk", Kind::Song, "Mississippi Dusk"),
        ("title mississippi dusk", Kind::Song, "Mississippi Dusk"),
        ("track mississippi dusk", Kind::Song, "Mississippi Dusk"),
        ("mississippi dusk track", Kind::Song, "Mississippi Dusk"),
        ("lantern road", Kind::Song, "Lantern Road"),
        ("playlist quenby mix", Kind::Playlist, "Quenby Mix"),
        ("quenby mix playlist", Kind::Playlist, "Quenby Mix"),
        ("playlists quenby mix", Kind::Playlist, "Quenby Mix"),
        ("harbor radio playlist", Kind::Playlist, "Harbor Radio"),
        // A title that begins with a word for a kind is found by its name, exact hits first.
        ("artist unknown", Kind::Album, "Artist Unknown"),
        ("album of the decade", Kind::Song, "Album Of The Decade"),
        ("song seven", Kind::Song, "Song Seven"),
        ("various artists", Kind::Artist, "Various Artists"),
    ];
    for (line, kind, title) in table {
        assert_eq!(best_of(line), (kind, title.to_string()), "{line}");
    }
}

#[test]
fn the_word_for_a_kind_finds_nothing_by_itself_and_the_kind_asked_stands_first() {
    let found = rows();
    for line in [
        "zorvak lindqvist artist",
        "artist zorvak lindqvist",
        "harlan voss artist",
    ] {
        let parsed = parse(line, &[]);
        assert_eq!(parsed.wanted(), Some(Kind::Artist), "{line}");
        assert!(
            !parsed.ranked().contains("artist"),
            "{line}: the keyword is not searched for"
        );
        for c in found.iter().filter(|c| c.title.contains("Artists")) {
            assert_eq!(
                parsed.worth(c),
                0,
                "{line}: {} stands there only by the word",
                c.title
            );
        }
    }
    assert_eq!(
        parse("alone quenby harbor album", &[]).wanted(),
        Some(Kind::Album)
    );
    assert_eq!(
        parse("quenby mix playlist", &[]).wanted(),
        Some(Kind::Playlist)
    );
    assert_eq!(parse("alone quenby harbor", &[]).wanted(), None);
    assert_eq!(parse("artist unknown", &[]).parts.len(), 1);
}

#[test]
fn a_song_found_only_through_its_record_stands_below_that_record() {
    let found = rows();
    for line in [
        "alone quenby harbor",
        "album alone quenby harbor",
        "alone in quenby harbor album",
    ] {
        let parsed = parse(line, &[]);
        let (song, album) = (parsed.worth(&found[0]), parsed.worth(&found[7]));
        assert!(
            album >= 70 && album > song,
            "{line}: record {album}, song {song}"
        );
    }
}

#[test]
fn the_namesake_song_is_below_the_artist_when_artist_is_said() {
    let found = rows();
    for line in [
        "harlan voss artist",
        "artist harlan voss",
        "zorvak lindqvist artist",
    ] {
        let parsed = parse(line, &[]);
        let artist = found
            .iter()
            .position(|c| c.kind == Kind::Artist && parsed.worth(c) >= 100)
            .expect(line);
        for (i, c) in found
            .iter()
            .enumerate()
            .filter(|(_, c)| c.kind == Kind::Song)
        {
            assert!(
                parsed.worth(c) < parsed.worth(&found[artist]),
                "{line}: song {i}"
            );
        }
    }
}

#[test]
fn small_words_left_out_cost_nothing_and_a_name_of_only_small_words_is_still_itself() {
    let name = |t: &str| make(Kind::Album, t, "X", "");
    for typed in [
        "alone quenby harbor",
        "alone in quenby harbor",
        "in alone quenby harbor the",
        "alone and quenby harbor",
    ] {
        assert!(
            parse(typed, &[]).worth(&name("Alone In Quenby Harbor")) >= 77,
            "{typed}"
        );
    }
    assert!(parse("the the", &[]).worth(&name("The The")) >= 77);
    assert!(
        parse("quenby", &[]).worth(&name("Alone In Quenby Harbor")) < 70,
        "one word of the title is not the title"
    );
}

#[test]
fn all_the_words_in_the_title_of_the_kind_asked_is_the_top_result_and_of_equal_worth_the_bigger_artist_goes_first(
) {
    let mut found = vec![
        make(
            Kind::Song,
            "Hush Hush",
            "Zorvak Lindqvist",
            "Quenby Alone In San Francisco",
        ),
        make(
            Kind::Album,
            "Quenby Alone In San Francisco",
            "Zorvak Lindqvist",
            "",
        ),
        make(Kind::Artist, "Orrin", "", ""),
        make(Kind::Artist, "The Orrin", "", ""),
    ];
    found[2].weight = 1;
    found[3].weight = 13;
    for line in ["album alone san francisco", "alone san francisco album"] {
        let parsed = parse(line, &[]);
        let order = arrange_for(&parsed.ranked(), &found, |c| parsed.worth(c));
        assert_eq!(
            order.best,
            Some(1),
            "{line}: the record whose title holds all the words"
        );
    }
    let parsed = parse("orrin", &[]);
    let order = arrange_for(&parsed.ranked(), &found, |c| parsed.worth(c));
    assert_eq!(
        order.best,
        Some(3),
        "the artist with more in the library goes first of two that fit equally"
    );
}

/// The whole line is the exact name of a row (case, accents and punctuation folded): that row beats every
/// reading of the line with a word for a kind, at the end or at the beginning. Names are made up.
#[test]
fn a_line_that_is_exactly_a_name_beats_the_readings_with_a_word_for_a_kind() {
    let found = vec![
        make(Kind::Song, "Love Song", "Ashgrove", "Gardens"),
        make(Kind::Song, "Love", "Pell Orrin", "Dock Songs"),
        make(Kind::Album, "Love Album", "Ashgrove", ""),
        make(Kind::Album, "Love", "Pell Orrin", ""),
        make(Kind::Playlist, "Love Playlist", "", ""),
        make(Kind::Song, "Love", "Harlan Voss", "Dusk"),
        make(Kind::Artist, "The Night Artist", "", ""),
        make(Kind::Artist, "The Night", "", ""),
        make(Kind::Album, "Album Of The Year", "Zorvak Lindqvist", ""),
        make(Kind::Album, "The Year", "Pell Orrin", ""),
        make(Kind::Song, "Song For My Father", "Harlan Voss", "Dusk"),
        make(Kind::Song, "For My Father", "Pell Orrin", "Dock Songs"),
        make(Kind::Artist, "Artist In Residence", "", ""),
        make(Kind::Artist, "In Residence", "", ""),
        make(Kind::Song, "Caf\u{e9} Song", "Ashgrove", "Gardens"),
        make(Kind::Song, "Cafe", "Pell Orrin", ""),
    ];
    let mut served = found.clone();
    // The same names from a service, marked as its best, do not change the order either.
    served[1].library = false;
    served[1].top = true;
    for rows in [&found, &served] {
        let table = [
            ("love song", 0),
            ("Love Song", 0),
            ("love album", 2),
            ("love playlist", 4),
            ("the night artist", 6),
            ("album of the year", 8),
            ("song for my father", 10),
            ("artist in residence", 12),
            ("CAF\u{c9} song", 14),
            ("love-song!", 0),
        ];
        for (line, want) in table {
            let parsed = parse(line, &[]);
            let order = arrange_for(&parsed.ranked(), rows, |c| parsed.worth(c));
            assert_eq!(order.best, Some(want), "{line}");
        }
    }
    // Where no row has the whole line as its name, the kind asked for stands first (#308).
    let wants = [
        ("album love", Kind::Album),
        ("love album", Kind::Album),
        ("artist the night", Kind::Artist),
        ("the night artist", Kind::Artist),
    ];
    let only: Vec<Candidate> = vec![
        make(Kind::Song, "Love", "Pell Orrin", ""),
        make(Kind::Album, "Love", "Pell Orrin", ""),
        make(Kind::Song, "The Night", "Pell Orrin", ""),
        make(Kind::Artist, "The Night", "", ""),
    ];
    for (line, kind) in wants {
        let parsed = parse(line, &[]);
        let order = arrange_for(&parsed.ranked(), &only, |c| parsed.worth(c));
        assert_eq!(only[order.best.expect(line)].kind, kind, "{line}");
    }
}
