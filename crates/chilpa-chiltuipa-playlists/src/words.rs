//! Words to a theme: which genre the words name, what is left of them, the rules of Chilpa's smart
//! playlists that follow from both, and the genres nearest to words that fit nothing.
//!
//! The library is asked by the caller; here are only the decisions, so they are tested without one.
//! A spelling never matters: "Hip-Hop", "hip hop", "HipHop" and the part "Hip Hop" of "Hip Hop/Rap"
//! are one genre (letters and digits only, lower case, "&" as "and", as Chilpa's own key).

/// Most words that are read, and the longest word; the rest is dropped before anything is asked.
pub const MOST_WORDS: usize = 8;
pub const LONGEST_WORD: usize = 40;

/// Letters and digits, lower case, "&" as "and".
pub fn key(text: &str) -> String {
    text.to_lowercase().replace('&', "and").chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The words of what was typed: control characters gone, at most [`MOST_WORDS`], each cut.
pub fn split(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.chars().filter(|c| !c.is_control()).take(LONGEST_WORD).collect::<String>())
        .filter(|w| !w.is_empty())
        .take(MOST_WORDS)
        .collect()
}

/// The genre the words name: the library's names for it and which words they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenreHit {
    pub names: Vec<String>,
    pub from: usize,
    pub to: usize,
}

/// The parts of a genre name that stand for it: the whole, and each side of "/", "," and ";".
fn parts(genre: &str) -> Vec<String> {
    let mut all = vec![key(genre)];
    all.extend(genre.split(['/', ',', ';']).map(key));
    all.retain(|k| !k.is_empty());
    all
}

/// The longest run of words (the earliest of equal length) that is a genre of the library.
pub fn find_genre(words: &[String], genres: &[String]) -> Option<GenreHit> {
    for len in (1..=words.len()).rev() {
        for from in 0..=words.len() - len {
            let wanted = key(&words[from..from + len].concat());
            if wanted.is_empty() {
                continue;
            }
            let mut names: Vec<String> = Vec::new();
            for genre in genres {
                if parts(genre).contains(&wanted) && !names.contains(genre) {
                    names.push(genre.clone());
                }
            }
            if !names.is_empty() {
                return Some(GenreHit { names, from, to: from + len });
            }
        }
    }
    None
}


/// The longest run of words of a name that one typed word may stand for ("hiphop" for "Hip-Hop").
const RUN: usize = 3;

/// The words of a name as they are read: letters and digits, lower case, "&" as "and".
fn name_words(name: &str) -> Vec<String> {
    name.replace('&', " and ").split(|c: char| !c.is_alphanumeric()).map(key).filter(|k| !k.is_empty()).collect()
}

/// Whether every typed word is a whole word of the name (hyphens, spaces and case ignored, so "cosyfi" is
/// "Cosy-Fi" and "hip hop" is "Hip-Hop"). Part of a word is not enough: "love" is not "Lovely".
pub fn name_has_words(name: &str, words: &[String]) -> bool {
    let wanted: Vec<String> = words.iter().map(|w| key(w)).filter(|k| !k.is_empty()).collect();
    if wanted.is_empty() {
        return false;
    }
    let have = name_words(name);
    let runs: std::collections::HashSet<String> =
        (0..have.len()).flat_map(|from| (1..=RUN.min(have.len() - from)).map(move |len| (from, len))).map(|(from, len)| have[from..from + len].concat()).collect();
    wanted.iter().all(|w| runs.contains(w))
}

/// Whether the words are the whole name, spelled any way ("cosyfi hip hop" is "Cosy-Fi Hip Hop").
pub fn name_is(name: &str, words: &[String]) -> bool {
    let wanted = key(&words.concat());
    !wanted.is_empty() && wanted == key(name)
}

/// The words that are not the genre, as one text.
pub fn rest(words: &[String], hit: Option<&GenreHit>) -> String {
    words.iter().enumerate().filter(|(i, _)| hit.is_none_or(|h| *i < h.from || *i >= h.to)).map(|(_, w)| w.as_str()).collect::<Vec<_>>().join(" ")
}

/// Whether `typed` looks like a minor typo of `genre` (rather than an alias like "alt rock").
pub fn is_genre_typo(typed: &str, genre: &str) -> bool {
    let a: Vec<char> = key(typed).chars().collect();
    let b: Vec<char> = key(genre).chars().collect();
    if a.len() < 4 || b.len() < 4 || a == b {
        return false;
    }
    a.len().abs_diff(b.len()) <= 2 && distance(&a, &b) <= 2 && typed.split_whitespace().count() == genre.split_whitespace().count()
}

fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let now = row[j + 1];
            row[j + 1] = (last + usize::from(x != y)).min(row[j + 1] + 1).min(row[j] + 1);
            last = now;
        }
    }
    row[b.len()]
}

/// The genres nearest to the typed words (a few letters off, or holding them), nearest first; none
/// when nothing is near.
pub fn nearest_genres(typed: &str, genres: &[String], most: usize) -> Vec<String> {
    let wanted: Vec<char> = key(typed).chars().collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let room = wanted.len() / 2 + 1;
    let mut near: Vec<(usize, &String)> = genres
        .iter()
        .filter_map(|g| {
            let k: Vec<char> = key(g).chars().collect();
            // A name of signs alone ("???") is no genre to offer.
            if k.is_empty() {
                return None;
            }
            let off = distance(&wanted, &k);
            let holds = wanted.len() >= 3 && (key(g).contains(&key(typed)) || key(typed).contains(&key(g)));
            (off <= room || holds).then_some((if holds { 0 } else { off }, g))
        })
        .collect();
    near.sort();
    near.into_iter().take(most).map(|(_, g)| g.clone()).collect()
}

fn text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn condition(field: &str, op: &str, value: &str) -> String {
    format!(r#"{{"kind":"condition","field":"{field}","op":"{op}","value":{{"type":"text","value":{}}}}}"#, text(value))
}

fn group(mode: &str, rules: &[String]) -> String {
    format!(r#"{{"kind":"group","match_mode":"{mode}","rules":[{}]}}"#, rules.join(","))
}

fn document(mode: &str, rules: &[String]) -> String {
    format!(r#"{{"version":1,"root":{{"match_mode":"{mode}","rules":[{}]}},"sort":{{"field":"random"}}}}"#, rules.join(","))
}

/// Chilpa gives out at most 5,000 songs of a smart playlist, so the order is random: a theme larger than that is
/// then not only its first titles.
/// "This one only": the artist, or the album, by name. Chilpa's own rules; nothing here runs them.
pub fn exact_rules(field: &str, name: &str) -> String {
    document("all", &[condition(field, "is", name)])
}

/// The rules "the genre holds these letters": the tell whether a word is a kind of music.
pub fn genre_words_rules(text: &str) -> String {
    document("all", &[condition("genre", "contains", text)])
}

/// The rules "every word starts a word of the field" (the title, the album), as the search box reads it.
pub fn words_rules(field: &str, text: &str) -> String {
    document("all", &[condition(field, "has_words", text)])
}

/// Whether every word starts a word of the text, as Chilpa's `has_words` reads it.
pub fn has_words(text: &str, words: &[String]) -> bool {
    let have: Vec<String> = text.split(|c: char| !c.is_alphanumeric()).map(key).filter(|k| !k.is_empty()).collect();
    words.iter().map(|w| key(w)).filter(|k| !k.is_empty()).all(|k| have.iter().any(|h| h.starts_with(&k)))
}

/// A decade or year asked for in `--play` / `:play` ("90s", "1990s", "1994").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Period {
    pub from: i64,
    pub to: i64,
    pub label: String,
    pub is_decade: bool,
}

/// Parses one word as a decade ("90s", "90's", "1990s", "1990's", "00s", "20s") or a four-digit year ("1994").
pub fn parse_period(word: &str) -> Option<Period> {
    let w = word.trim().trim_start_matches('\'');
    let lower = w.to_ascii_lowercase();
    if let Some(stem) = lower.strip_suffix("'s").or_else(|| lower.strip_suffix('s')) {
        if stem.len() == 2 && stem.bytes().all(|b| b.is_ascii_digit()) {
            let two: i64 = stem.parse().ok()?;
            if two % 10 == 0 {
                let from = if two <= 20 { 2000 + two } else { 1900 + two };
                return Some(Period { from, to: from + 9, label: format!("{from}s"), is_decade: true });
            }
        }
        if stem.len() == 4 && stem.bytes().all(|b| b.is_ascii_digit()) {
            let year: i64 = stem.parse().ok()?;
            if (1900..=2090).contains(&year) && year % 10 == 0 {
                return Some(Period { from: year, to: year + 9, label: format!("{year}s"), is_decade: true });
            }
        }
        return None;
    }
    if lower.len() == 4 && lower.bytes().all(|b| b.is_ascii_digit()) {
        let year: i64 = lower.parse().ok()?;
        if (1900..=2099).contains(&year) {
            return Some(Period { from: year, to: year, label: year.to_string(), is_decade: false });
        }
    }
    None
}

/// Extracts the first decade or year token from `words`, returning it and the remaining words.
pub fn extract_period(words: &[String]) -> Option<(Period, Vec<String>)> {
    for (i, w) in words.iter().enumerate() {
        if let Some(period) = parse_period(w) {
            let mut rest = Vec::with_capacity(words.len() - 1);
            rest.extend(words[..i].iter().cloned());
            rest.extend(words[i + 1..].iter().cloned());
            return Some((period, rest));
        }
    }
    None
}

fn year_condition(from: i64, to: i64) -> String {
    if from == to {
        format!(r#"{{"kind":"condition","field":"year","op":"eq","value":{{"type":"int","value":{from}}}}}"#)
    } else {
        format!(r#"{{"kind":"condition","field":"year","op":"between","value":{{"type":"int_range","value":{{"from":{from},"to":{to}}}}}}}"#)
    }
}

/// The rules of a theme. The genres (the library's names for the one named) and the rest of the words:
/// the rest is in the genre, the album or the title, never tied to a date unless a decade or year was
/// asked for (`period`), so Christmas words find Christmas music in July.
pub fn theme_rules(genres: &[String], rest: &str) -> String {
    theme_rules_with_period(genres, rest, None)
}

/// [`theme_rules`], optionally constrained to a year or decade `(from, to)`.
/// When a period is given, the remaining words also match the artist.
pub fn theme_rules_with_period(genres: &[String], rest: &str, period: Option<(i64, i64)>) -> String {
    let near: Vec<String> = if rest.is_empty() {
        Vec::new()
    } else if period.is_some() {
        vec![condition("genre", "contains", rest), condition("artist", "has_words", rest), condition("album", "has_words", rest), condition("title", "has_words", rest)]
    } else {
        vec![condition("genre", "contains", rest), condition("album", "has_words", rest), condition("title", "has_words", rest)]
    };
    let genre = (!genres.is_empty()).then(|| {
        let names: Vec<String> = genres.iter().map(|g| text(g)).collect();
        format!(r#"{{"kind":"condition","field":"genre","op":"in","value":{{"type":"text_list","value":[{}]}}}}"#, names.join(","))
    });
    let year = period.map(|(from, to)| year_condition(from, to));
    let mut all_rules: Vec<String> = Vec::new();
    if let Some(g) = genre {
        all_rules.push(g);
    }
    if let Some(y) = year {
        all_rules.push(y);
    }
    if !near.is_empty() {
        if all_rules.is_empty() {
            return document("any", &near);
        }
        all_rules.push(group("any", &near));
    }
    document("all", &all_rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &[&str]) -> Vec<String> {
        text.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_spelling_of_a_genre_is_that_genre() {
        let genres = all(&["Jazz", "Hip-Hop", "Rock"]);
        for typed in ["Hip-Hop", "hip hop", "HipHop", "HIP  HOP", "hip-hop"] {
            let hit = find_genre(&split(typed), &genres).unwrap_or_else(|| panic!("{typed}"));
            assert_eq!(hit.names, ["Hip-Hop"], "{typed}");
        }
        let combined = all(&["Hip Hop/Rap", "Jazz"]);
        for typed in ["Hip Hop/Rap", "hip hop", "rap", "hiphop"] {
            assert_eq!(find_genre(&split(typed), &combined).unwrap().names, ["Hip Hop/Rap"], "{typed}");
        }
        assert_eq!(find_genre(&split("r&b"), &all(&["R&B/Soul"])).unwrap().names, ["R&B/Soul"]);
        assert!(find_genre(&split("opera"), &genres).is_none());
        assert!(find_genre(&[], &genres).is_none());
    }

    #[test]
    fn the_genre_may_stand_anywhere_among_the_words_and_the_longest_wins() {
        let genres = all(&["Hip-Hop", "Hop", "Christmas"]);
        let words = split("christmas hip hop");
        let hit = find_genre(&words, &genres).unwrap();
        assert_eq!((hit.names.clone(), hit.from, hit.to), (all(&["Hip-Hop"]), 1, 3));
        assert_eq!(rest(&words, Some(&hit)), "christmas");
        assert_eq!(rest(&split("a b"), None), "a b");
    }

    #[test]
    fn several_names_of_one_genre_are_all_kept() {
        let hit = find_genre(&split("hip hop"), &all(&["Hip-Hop", "Hip Hop", "Hip Hop/Rap", "Jazz"])).unwrap();
        assert_eq!(hit.names, ["Hip-Hop", "Hip Hop", "Hip Hop/Rap"]);
    }

    #[test]
    fn words_are_cut_and_cleaned_before_anything_is_asked() {
        assert_eq!(split("  a\u{7}b   c "), ["ab", "c"]);
        assert_eq!(split(&"x ".repeat(20)).len(), MOST_WORDS);
        assert_eq!(split(&"y".repeat(100))[0].chars().count(), LONGEST_WORD);
        assert!(split("\u{1b}  ").is_empty());
    }

    #[test]
    fn a_word_that_misses_a_genre_by_a_few_letters_names_it() {
        let genres = all(&["Jazz", "Hip-Hop", "Rock", "Classical", "Christmas Music"]);
        assert_eq!(nearest_genres("jaz", &genres, 3), ["Jazz"]);
        assert_eq!(nearest_genres("clasical", &genres, 3), ["Classical"]);
        assert_eq!(nearest_genres("christmas", &genres, 3), ["Christmas Music"]);
        assert!(nearest_genres("zzzzzzzz", &genres, 3).is_empty());
        assert!(nearest_genres("", &genres, 3).is_empty());
        // A genre of signs alone is never offered.
        let signs: Vec<String> = ["???", "Jazz"].iter().map(|s| s.to_string()).collect();
        assert_eq!(nearest_genres("jaz", &signs, 3), ["Jazz"]);
        assert!(nearest_genres("ab", &signs, 3).iter().all(|g| g != "???"));
    }

    #[test]
    fn words_start_words_of_a_title() {
        assert!(has_words("Mississippi Queen", &split("missis queen")));
        assert!(!has_words("Mississippi Queen", &split("missis king")));
        assert!(has_words("Anything", &[]));
    }

    #[test]
    fn a_playlist_is_meant_when_all_the_words_are_whole_words_of_its_name() {
        let name = "Cosy-Fi Hip Hop Snow";
        for typed in ["hip hop snow", "HIP-HOP Snow", "cosyfi snow", "cosy fi hiphop", "snow", "cosyfi hip hop snow"] {
            assert!(name_has_words(name, &split(typed)), "{typed}");
        }
        for typed in ["hip hop snow jazz", "sno", "hop snows", "", "  "] {
            assert!(!name_has_words(name, &split(typed)), "{typed:?}");
        }
        assert!(!name_has_words("Lovely Day", &split("love")));
        assert!(name_has_words("Rock & Roll", &split("rock and roll")));
        assert!(name_is(name, &split("cosyfi HIP-hop snow")));
        assert!(!name_is(name, &split("hip hop snow")));
        assert!(!name_is(name, &[]));
    }

    #[test]
    fn rules_are_chilpas_and_say_what_was_meant() {
        let both = theme_rules(&all(&["Hip-Hop", "Hip Hop"]), "christmas");
        assert!(both.contains(r#""match_mode":"all""#) && both.contains(r#""op":"in""#) && both.contains("Hip Hop"), "{both}");
        assert!(both.contains(r#""field":"genre","op":"contains""#) && both.contains(r#""field":"album","op":"has_words""#) && both.contains(r#""field":"title","op":"has_words""#), "{both}");
        assert!(!both.contains("added_at") && !both.contains("last_played") && !both.contains("year"), "no date in a theme: {both}");
        assert!(theme_rules(&all(&["Jazz"]), "").contains(r#""match_mode":"all""#));
        assert!(theme_rules(&[], "christmas").contains(r#""match_mode":"any""#));
        let quoted = exact_rules("artist", "Say \"hi\" \\ there\n");
        assert!(quoted.contains(r#"Say \"hi\" \\ there "#), "{quoted}");
    }

    #[test]
    fn decades_and_years_are_parsed_and_kept_in_rules() {
        for (input, from, to, is_decade, label) in [
            ("90s", 1990, 1999, true, "1990s"),
            ("90's", 1990, 1999, true, "1990s"),
            ("'90s", 1990, 1999, true, "1990s"),
            ("1990s", 1990, 1999, true, "1990s"),
            ("00s", 2000, 2009, true, "2000s"),
            ("10s", 2010, 2019, true, "2010s"),
            ("20s", 2020, 2029, true, "2020s"),
            ("60s", 1960, 1969, true, "1960s"),
            ("1994", 1994, 1994, false, "1994"),
        ] {
            let got = parse_period(input).unwrap_or_else(|| panic!("{input}"));
            assert_eq!((got.from, got.to, got.is_decade, got.label.as_str()), (from, to, is_decade, label), "{input}");
        }
        for bad in ["95s", "abc", "90", "12345", "1800s", "90ss"] {
            assert!(parse_period(bad).is_none(), "{bad}");
        }
        let (p, rest) = extract_period(&split("90s alt rock")).unwrap();
        assert_eq!((p.from, p.to), (1990, 1999));
        assert_eq!(rest, ["alt", "rock"]);
        let decade_rules = theme_rules_with_period(&all(&["Alternative Rock"]), "", Some((1990, 1999)));
        assert!(decade_rules.contains(r#""field":"year","op":"between""#) && decade_rules.contains(r#""from":1990,"to":1999"#), "{decade_rules}");
        let year_rules = theme_rules_with_period(&[], "", Some((1994, 1994)));
        assert!(year_rules.contains(r#""field":"year","op":"eq""#) && year_rules.contains(r#""value":1994"#), "{year_rules}");
        let artist_rules = theme_rules_with_period(&[], "dana ross", Some((1990, 1999)));
        assert!(artist_rules.contains(r#""field":"artist","op":"has_words""#), "{artist_rules}");
    }
}
