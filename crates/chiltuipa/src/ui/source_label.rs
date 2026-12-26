//! The word that says where a row of a search comes from, in a column of its own at the right (#244).
//!
//! Invariants: the column is as wide as the longest word and never wider than 16 cells (in a list under 48
//! cells a quarter of it, at least 6); a word that is longer is shortened with "…"; two different names never come out
//! alike (the shortened ones are numbered); the word of the library is the first one of the list.

use super::fit;
use unicode_width::UnicodeWidthStr;

/// The most cells the column takes in a list `width` wide: 16 whatever the width (a service name is a few
/// words at most), less only where the list is too narrow to leave a title and an artist their part.
pub fn most(width: usize) -> usize {
    if width >= 48 { 16 } else { (width / 4).clamp(6, 16) }
}

/// The words of `names` as they stand in the column, in the same order, and the column's width. Equal names
/// stay equal; different ones stay different.
pub fn column(names: &[String], width: usize) -> (Vec<String>, usize) {
    let cap = most(width);
    let mut shown: Vec<String> = names.iter().map(|name| if name.width() <= cap { name.clone() } else { fit(name, cap) }).collect();
    // Different names that came out alike get a number, and the number is kept whole.
    let mut distinct: Vec<&String> = Vec::new();
    for name in names {
        if !distinct.contains(&name) {
            distinct.push(name);
        }
    }
    for (at, name) in distinct.iter().enumerate() {
        let mine = shown[names.iter().position(|n| n == *name).unwrap_or(0)].clone();
        let alike: Vec<&&String> = distinct.iter().filter(|other| shown[names.iter().position(|n| n == **other).unwrap_or(0)] == mine).collect();
        if alike.len() > 1 {
            let number = alike.iter().position(|other| *other == name).unwrap_or(at) + 1;
            let tail = number.to_string();
            let numbered = format!("{}{tail}", fit(name, cap.saturating_sub(tail.width()).max(2)).trim_end_matches('…'));
            for (n, shown) in names.iter().zip(shown.iter_mut()) {
                if n == *name {
                    shown.clone_from(&numbered);
                }
            }
        }
    }
    let wide = shown.iter().map(|word| word.width()).max().unwrap_or(0);
    (shown, wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(names: &[&str], width: usize) -> (Vec<String>, usize) {
        column(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>(), width)
    }

    #[test]
    fn short_names_stay_whole_and_the_column_is_as_wide_as_the_longest() {
        let (shown, wide) = words(&["library", "Qobuz", "Spotify"], 80);
        assert_eq!(shown, ["library", "Qobuz", "Spotify"]);
        assert_eq!(wide, 7);
    }

    #[test]
    fn a_long_name_is_shortened_to_the_room() {
        let (shown, wide) = words(&["A very long name of a service"], 80);
        assert!(wide <= most(80) && shown[0].ends_with('…'), "{shown:?}");
    }

    #[test]
    fn two_names_that_would_come_out_alike_do_not() {
        let (shown, _) = words(&["Navidrome at home", "Navidrome at work", "Navidrome at home"], 60);
        assert_ne!(shown[0], shown[1], "{shown:?}");
        assert_eq!(shown[0], shown[2], "the same name stays the same");
    }
}

#[cfg(test)]
mod room_tests {
    use super::*;

    #[test]
    fn a_name_of_fourteen_cells_is_whole_in_a_list_of_fifty_five() {
        let (shown, wide) = column(&["Search fixture".to_string(), "library".to_string()], 55);
        assert_eq!((shown[0].as_str(), wide), ("Search fixture", 14));
    }
}
