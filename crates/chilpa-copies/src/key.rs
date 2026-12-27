//! What makes two tag spellings the same album: title and credit with case,
//! punctuation, edition notes and disc markers taken out, and the folder a
//! disc of a set sits in. Pure text functions; the grouping reads them.

/// Lower case, letters and digits only, one space between words. An
/// apostrophe joins ("that's" is "thats"), any other mark parts.
pub(crate) fn words(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '`'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A note that names an edition, a format or a disc, not the record: what
/// Chilpa's `album_group` drops (kept in step by hand), and the disc markers.
/// A live or remix note names another record and is kept.
fn is_note(text: &str) -> bool {
    let lower = words(text);
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    // "24-96" and "24 192": depth and rate as a note.
    if tokens.len() == 2
        && tokens.iter().all(|t| t.bytes().all(|b| b.is_ascii_digit()))
        && matches!(tokens[0], "16" | "20" | "24" | "32")
    {
        return true;
    }
    if tokens
        .iter()
        .any(|w| matches!(*w, "live" | "concert" | "remix" | "remixes"))
    {
        return false;
    }
    tokens.iter().any(|w| {
        matches!(
            *w,
            "remaster"
                | "remastered"
                | "remastering"
                | "deluxe"
                | "expanded"
                | "anniversary"
                | "edition"
                | "reissue"
                | "bonus"
                | "mono"
                | "stereo"
                | "sacd"
                | "dsd"
                | "dsf"
                | "dff"
                | "vinyl"
                | "flac"
                | "alac"
                | "mp3"
                | "bit"
                | "hires"
                | "khz"
                | "cd"
                | "disc"
                | "disk"
        ) || disc_word(w)
            || (w.ends_with("bit") && w.starts_with(|c: char| c.is_ascii_digit()))
    })
}

/// "cd1", "disc2", "disk03".
fn disc_word(word: &str) -> bool {
    ["cd", "disc", "disk"].iter().any(|p| {
        word.strip_prefix(p)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// `text` with the bracketed notes taken out, in one pass.
fn without_notes(text: &str, open: char, close: char) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(start) = rest.find(open) {
        let Some(len) = rest[start..].find(close) else {
            break;
        };
        let end = start + len;
        if is_note(&rest[start + open.len_utf8()..end]) {
            out.push_str(&rest[..start]);
            out.push(' ');
        } else {
            out.push_str(&rest[..end + close.len_utf8()]);
        }
        rest = &rest[end + close.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// The album title as one spelling: notes in brackets or after a dash taken
/// out, a leading year and a leading "the" dropped.
pub fn title_key(title: &str) -> String {
    let mut base = title.trim().to_string();
    for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
        base = without_notes(&base, open, close);
    }
    for separator in [" - ", " \u{2013} ", " \u{2014} "] {
        if let Some((head, tail)) = base.rsplit_once(separator) {
            if is_note(tail) {
                base = head.to_string();
            }
        }
    }
    let mut name = words(&base);
    let tokens: Vec<&str> = name.split_whitespace().collect();
    if tokens.len() > 1
        && tokens[0].len() == 4
        && tokens[0]
            .parse::<u32>()
            .is_ok_and(|year| (1900..=2099).contains(&year))
    {
        name = tokens[1..].join(" ");
    }
    if name.is_empty() {
        name = words(title);
    }
    name.strip_prefix("the ")
        .filter(|tail| !tail.is_empty())
        .map(str::to_string)
        .unwrap_or(name)
}

/// The credit of an album as one spelling: "Various Artists" in its common
/// forms is one credit, a guest ("feat. ...") is not part of it, a leading
/// "the" is dropped. Empty when nobody is named.
pub fn credit_key(artist: &str) -> String {
    let lower = words(artist);
    let mut tokens: Vec<&str> = lower.split_whitespace().collect();
    if let Some(at) = tokens
        .iter()
        .position(|t| matches!(*t, "feat" | "ft" | "featuring"))
        .filter(|&at| at > 0)
    {
        tokens.truncate(at);
    }
    if tokens.len() > 1 && tokens[0] == "the" {
        tokens.remove(0);
    }
    let name = tokens.join(" ");
    if VARIOUS_SPELLINGS.lines().any(|line| line == name) {
        return VARIOUS.to_string();
    }
    name
}

/// The spellings of the compilation credit (one per line, `#` for notes), as a data file so the credits of every language stay out of the source text.
const VARIOUS_SPELLINGS: &str = include_str!("various-credits.txt");

/// The credit every compilation gets.
pub(crate) const VARIOUS: &str = "various artists";

/// The directory of a path, with `/` for either separator; empty for a bare name.
pub(crate) fn dir_of(path: &str) -> String {
    let path = path.replace('\\', "/");
    path.rsplit_once('/')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_default()
}

/// A folder named for a disc of a set: the name without the disc ("Album"
/// of "Album CD2", "Album [24-96] CD1" gives "Album [24-96]") and the disc
/// number. "CD1", "Disc 02", "Album - Disc 2" and "Album (CD 2)" count;
/// "Discovery" and "Abcd1" do not.
pub(crate) fn disc_folder(name: &str) -> Option<(String, u16)> {
    let lower = name.to_ascii_lowercase();
    let b = lower.as_bytes();
    for word in ["disc", "disk", "cd"] {
        for (at, _) in lower.match_indices(word) {
            if at > 0 && b[at - 1].is_ascii_alphanumeric() {
                continue;
            }
            let mut end = at + word.len();
            while end < b.len() && matches!(b[end], b' ' | b'.' | b'_' | b'-') {
                end += 1;
            }
            let start = end;
            while end < b.len() && b[end].is_ascii_digit() {
                end += 1;
            }
            if end == start || end - start > 3 || b.get(end).is_some_and(u8::is_ascii_alphanumeric)
            {
                continue;
            }
            let Some(number) = lower[start..end].parse::<u16>().ok().filter(|n| *n > 0) else {
                continue;
            };
            let rest = format!("{}{}", &name[..at], &name[end..])
                .replace("()", "")
                .replace("[]", "");
            let rest = rest.split_whitespace().collect::<Vec<_>>().join(" ");
            let rest = rest.trim_matches(|c: char| {
                c.is_whitespace() || matches!(c, '-' | '_' | '.' | '\u{2013}')
            });
            return Some((rest.to_string(), number));
        }
    }
    None
}

/// Where the copy lives: the folder, or for a disc folder the folder of the
/// whole set, and the disc number the folder names.
pub(crate) fn place_of(path: &str) -> (String, Option<u16>) {
    let dir = dir_of(path);
    let (parent, name) = dir
        .rsplit_once('/')
        .map(|(p, n)| (p.to_string(), n.to_string()))
        .unwrap_or((String::new(), dir.clone()));
    match disc_folder(&name) {
        Some((rest, number)) if rest.is_empty() => (parent, Some(number)),
        Some((rest, number)) => (
            if parent.is_empty() {
                rest
            } else {
                format!("{parent}/{rest}")
            },
            Some(number),
        ),
        None => (dir, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn spellings() -> Vec<&'static str> {
        VARIOUS_SPELLINGS
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .collect()
    }

    #[test]
    fn every_listed_spelling_is_the_compilation_credit() {
        let all = spellings();
        assert_eq!(all.len(), 9);
        for s in all {
            assert_eq!(credit_key(s), VARIOUS, "{s:?}");
            assert_eq!(credit_key(&s.to_uppercase()), VARIOUS, "{s:?}");
        }
    }

    proptest! {
        #[test]
        fn spelling_with_noise_still_matches(i in 0usize..9, pad in "[ .,;]{0,3}", up in any::<bool>()) {
            let s = spellings()[i];
            let s = if up { s.to_uppercase() } else { s.to_string() };
            prop_assert_eq!(credit_key(&format!("{pad}{s}{pad}")), VARIOUS);
        }

        #[test]
        fn other_names_never_match(name in "[a-z]{1,8}( [a-z]{1,8}){0,2}") {
            prop_assume!(!spellings().contains(&name.as_str()) && !name.split(" ").any(|t| matches!(t, "the" | "feat" | "ft" | "featuring")));
            prop_assert_ne!(credit_key(&name), VARIOUS);
        }
    }

    #[test]
    fn titles_that_are_one_album() {
        let same: [(&str, &str); 14] = [
            ("Kind of Blue", "kind of blue"),
            ("KIND OF BLUE", "kind of blue"),
            ("Kind Of Blue (Legacy Edition)", "kind of blue"),
            ("Kind of Blue [24-96]", "kind of blue"),
            ("Kind of Blue (24bit)", "kind of blue"),
            ("Kind of Blue - Remastered 2011", "kind of blue"),
            ("Kind of Blue (Disc 1)", "kind of blue"),
            ("Kind of Blue [CD2]", "kind of blue"),
            ("Kind of Blue - Disc 2", "kind of blue"),
            ("Kind of Blue (Deluxe Edition) [SACD]", "kind of blue"),
            ("1959 Kind of Blue", "kind of blue"),
            ("The Dark Side of the Moon", "dark side of the moon"),
            (
                "Dark Side of the Moon (Remastered)",
                "dark side of the moon",
            ),
            ("Dark-Side of the Moon!", "dark side of the moon"),
        ];
        for (raw, want) in same {
            assert_eq!(title_key(raw), want, "{raw}");
        }
    }

    #[test]
    fn titles_that_are_other_albums() {
        for raw in [
            "Live at the Fillmore",
            "Kind of Blue (Live)",
            "Kind of Blue (Remix)",
            "1984",
            "Abbey Road (1969)",
            "Vol. 2",
            "Discovery",
            "Kind of Blue Part 2",
        ] {
            assert_ne!(title_key(raw), title_key("Kind of Blue"), "{raw}");
        }
        assert_eq!(
            title_key("1984"),
            "1984",
            "a year that is the whole title stays"
        );
        assert_ne!(title_key("Live (1994)"), title_key("Live (1999)"));
    }

    #[test]
    fn credits_by_one_spelling() {
        for (raw, want) in [
            ("Miles Davis", "miles davis"),
            ("MILES  DAVIS", "miles davis"),
            ("The Beatles", "beatles"),
            ("Beatles", "beatles"),
            ("Herbie Hancock feat. Chick Corea", "herbie hancock"),
            ("Herbie Hancock ft. X", "herbie hancock"),
            ("Various Artists", VARIOUS),
            ("various", VARIOUS),
            ("V.A.", VARIOUS),
            ("", ""),
            ("  ", ""),
            ("AC/DC", "ac dc"),
        ] {
            assert_eq!(credit_key(raw), want, "{raw:?}");
        }
    }

    #[test]
    fn disc_folders() {
        for (name, want) in [
            ("CD1", Some(("", 1))),
            ("cd 02", Some(("", 2))),
            ("Disc 2", Some(("", 2))),
            ("Disk3", Some(("", 3))),
            ("Disc_1", Some(("", 1))),
            ("Album CD2", Some(("Album", 2))),
            ("Album - Disc 1", Some(("Album", 1))),
            ("Album (CD 2)", Some(("Album", 2))),
            (
                "Live at Last CD1 [24-96]",
                Some(("Live at Last [24-96]", 1)),
            ),
            ("Discovery", None),
            ("Disc", None),
            ("Abcd1", None),
            ("Album 2", None),
            ("CD0", None),
            ("CD1234", None),
        ] {
            let want = want.map(|(rest, n)| (rest.to_string(), n));
            assert_eq!(disc_folder(name), want, "{name}");
        }
    }

    #[test]
    fn places() {
        assert_eq!(
            place_of("/m/Miles/Kind of Blue/01.flac"),
            ("/m/Miles/Kind of Blue".to_string(), None)
        );
        assert_eq!(
            place_of("/m/Miles/Kind of Blue/CD2/01.flac"),
            ("/m/Miles/Kind of Blue".to_string(), Some(2))
        );
        assert_eq!(
            place_of("/m/Miles/Kind of Blue CD1/01.flac"),
            ("/m/Miles/Kind of Blue".to_string(), Some(1))
        );
        assert_eq!(
            place_of("C:\\m\\Kind of Blue\\Disc 1\\01.flac"),
            ("C:/m/Kind of Blue".to_string(), Some(1))
        );
        assert_eq!(place_of("01.flac"), (String::new(), None));
    }
}
