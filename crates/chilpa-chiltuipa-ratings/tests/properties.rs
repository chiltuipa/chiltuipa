//! The rule for a key, for every key and every rating.

use chilpa_chiltuipa_ratings::{Stars, MOST};
use proptest::prelude::*;

proptest! {
    /// Only the six ASCII digits are rating keys, whatever the character.
    #[test]
    fn only_the_ascii_digits_zero_to_five_are_keys(key in any::<char>()) {
        let want = matches!(key, '0'..='5');
        prop_assert_eq!(Stars::from_key(key).is_some(), want);
        if let Some(stars) = Stars::from_key(key) {
            prop_assert_eq!(char::from(b'0' + stars.count()), key);
        }
    }

    /// Every value Chilpa could hand over lands on the scale, and a value on the scale is kept.
    #[test]
    fn the_scale_is_never_left(value in any::<i32>()) {
        let stars = Stars::from_chilpa(value);
        prop_assert!(stars.count() <= MOST);
        if (0..=i32::from(MOST)).contains(&value) {
            prop_assert_eq!(i32::from(stars.count()), value);
        }
    }

    /// A key never gives a rating that is off the scale, and pressing it twice is back where it started.
    #[test]
    fn a_key_twice_is_back_to_none_or_the_same(have in 0u8..=MOST, pressed in 0u8..=MOST) {
        let (have, pressed) = (Stars::new(have).unwrap(), Stars::new(pressed).unwrap());
        let once = have.after(pressed);
        prop_assert!(once.count() <= MOST);
        prop_assert!(once == pressed || once.is_none());
        if !pressed.is_none() && have != pressed {
            prop_assert_eq!(once.after(pressed), Stars::NONE);
        }
        if pressed.is_none() {
            prop_assert_eq!(once, Stars::NONE);
        }
    }

    /// The row of signs is always as long as the scale; the short form is empty only when unrated.
    #[test]
    fn the_forms_have_a_fixed_shape(n in 0u8..=MOST) {
        let stars = Stars::new(n).unwrap();
        prop_assert_eq!(stars.row().chars().count(), usize::from(MOST));
        prop_assert_eq!(stars.row().chars().filter(|c| *c == '\u{2605}').count(), usize::from(n));
        prop_assert_eq!(stars.compact().is_empty(), n == 0);
    }
}
