//! What a number key does to a rating.

use chilpa_ratings::{Stars, MOST};

fn stars(n: u8) -> Stars {
    Stars::new(n).unwrap()
}

#[test]
fn the_digits_zero_to_five_are_the_rating_keys() {
    for (key, want) in ('0'..='5').zip(0u8..) {
        assert_eq!(Stars::from_key(key), Some(stars(want)), "{key}");
    }
    for key in [
        '6', '7', '8', '9', 'a', ' ', '\n', '+', '\u{ff13}', '\u{b3}', '\u{663}',
    ] {
        assert_eq!(Stars::from_key(key), None, "{key:?}");
    }
}

#[test]
fn a_new_number_sets_the_same_number_clears_and_zero_clears() {
    assert_eq!(stars(0).after(stars(3)), stars(3));
    assert_eq!(stars(2).after(stars(5)), stars(5));
    assert_eq!(
        stars(3).after(stars(3)),
        Stars::NONE,
        "the same number again undoes it"
    );
    assert_eq!(stars(4).after(Stars::NONE), Stars::NONE);
    assert_eq!(
        Stars::NONE.after(Stars::NONE),
        Stars::NONE,
        "clearing an unrated track keeps it unrated"
    );
}

#[test]
fn chilpa_values_outside_the_scale_stay_inside_it() {
    assert_eq!(Stars::from_chilpa(-1), Stars::NONE);
    assert_eq!(Stars::from_chilpa(0), Stars::NONE);
    assert_eq!(Stars::from_chilpa(3), stars(3));
    assert_eq!(Stars::from_chilpa(6), stars(MOST));
    assert_eq!(Stars::from_chilpa(i32::MAX), stars(MOST));
    assert_eq!(Stars::new(6), None);
}

#[test]
fn the_two_forms_of_a_rating() {
    assert_eq!(Stars::NONE.compact(), "");
    assert_eq!(stars(3).compact(), "3\u{2605}");
    assert_eq!(
        Stars::NONE.row(),
        "\u{2606}\u{2606}\u{2606}\u{2606}\u{2606}"
    );
    assert_eq!(stars(2).row(), "\u{2605}\u{2605}\u{2606}\u{2606}\u{2606}");
    assert_eq!(stars(MOST).row().chars().count(), usize::from(MOST));
}
