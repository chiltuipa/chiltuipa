//! Apostrophes, words typed joined or cut, in the ranking (#281): none of these makes a difference.
use chilpa_rank::{score, Candidate, Kind};

fn song(title: &str, by: &str) -> Candidate {
    Candidate {
        kind: Kind::Song,
        title: title.into(),
        by: by.into(),
        library: true,
        ..Default::default()
    }
}

#[test]
fn a_table_of_lines_that_name_the_same_song() {
    // (typed, title, artist): each must be the exact title (80 or more with the library's 3).
    let table = [
        ("dont stop", "Don't Stop", "Band A"),
        ("don't stop", "Don't Stop", "Band A"),
        ("don\u{2019}t stop", "Don't Stop", "Band A"),
        ("don`t stop", "Don\u{2019}t Stop", "Band A"),
        ("dont stop", "Don\u{02bc}t Stop", "Band A"),
        ("ones for the road", "One's For The Road", "Band B"),
        ("one's for the road", "One's For The Road", "Band B"),
        ("this ones for blanton", "This One's For Blanton", "Band C"),
        (
            "this one\u{2019}s for blanton",
            "This One's For Blanton",
            "Band C",
        ),
        ("lifes been good", "Life's Been Good", "Band D"),
        ("life's been good", "Life\u{2019}s Been Good", "Band D"),
        ("rockn roll", "Rock 'n' Roll", "Band E"),
        ("rock n roll", "Rock 'n' Roll", "Band E"),
        ("rock'n'roll", "Rock 'n' Roll", "Band E"),
        ("guns n roses", "Guns N' Roses", "Band F"),
        ("gunsn roses", "Guns N' Roses", "Band F"),
        ("daytripper", "Day Tripper", "Band G"),
        ("day tripper", "Daytripper", "Band G"),
        ("moon light", "Moonlight", "Band H"),
        ("moonlight", "Moon Light", "Band H"),
        ("o'jays", "O'Jays", "Band I"),
        ("ojays", "O'Jays", "Band I"),
        ("o jays", "OJays", "Band I"),
        ("ca\u{f1}\u{f3}n", "Ca\u{f1}\u{f3}n", "Band J"),
        ("m\u{fc}nchen nacht", "M\u{fc}nchen Nacht", "Band K"),
        (
            "\u{5e7b}\u{60f3}\u{66f2}",
            "\u{5e7b}\u{60f3}\u{66f2}",
            "Band L",
        ),
        (
            "\u{43c}\u{43e}\u{440}\u{435}",
            "\u{41c}\u{43e}\u{440}\u{435}",
            "Band M",
        ),
    ];
    assert!(table.len() >= 25);
    for (typed, title, by) in table {
        let worth = score(typed, &song(title, by));
        assert!(worth >= 80, "{typed:?} for {title:?}: {worth}");
    }
}

#[test]
fn other_songs_do_not_become_the_title_by_the_joining() {
    for (typed, title) in [
        ("daytripper", "Night Tripper"),
        ("ones", "Onesie Party"),
        ("dont stop", "Stop Dont Go Now Please"),
    ] {
        assert!(
            score(typed, &song(title, "Band")) < 80,
            "{typed:?} {title:?}"
        );
    }
}

#[test]
fn a_title_only_on_a_remastered_record_is_still_that_title() {
    assert!(chilpa_rank::is_title(
        "three mcs and one dj",
        "Three MC's And One DJ (Remastered 2009)"
    ));
    assert!(chilpa_rank::is_title("daytripper", "Day Tripper - Live"));
    assert!(!chilpa_rank::is_title("three mcs", "Three MC's And One DJ"));
}
