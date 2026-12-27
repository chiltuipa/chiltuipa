//! The words before the text of a search (#266): `song`, `artist`, `album`, `genre`, `year` and the name of a
//! source, with or without a colon, narrow the search to that kind; and the nearness of a misspelt word to
//! the names an answer holds.
//!
//! Invariants: only words at the BEGINNING are taken for keywords; with a colon the keyword is meant, without
//! one it is a guess (`guess`), so the caller also searches for the whole line, and a title that really begins
//! with the word ("Song 2", "Album of the Year") is found; a keyword with nothing after it is not one; the
//! text that goes to a service never holds the keywords.

use crate::{score, words, Candidate, Kind};

/// What a keyword narrows to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    Song,
    Artist,
    Album,
    Genre,
    Year,
    /// Playlists only (`playlist`, `playlists`).
    Playlist,
    /// A source, by the name it was given in the line (lower case).
    Source(String),
}

/// A search line taken apart.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Parsed {
    /// The keywords and the words each one holds, in the order typed.
    pub parts: Vec<(Field, String)>,
    /// The words after the last keyword that belong to none of them (`artist:mountain mississippi`).
    pub free: String,
    /// Some keyword was typed without a colon: a guess, the whole line is searched as well.
    pub guess: bool,
    /// What was typed, trimmed.
    pub whole: String,
}

const KEYWORDS: [(&str, Field); 9] = [
    ("playlist", Field::Playlist),
    ("playlists", Field::Playlist),
    ("song", Field::Song),
    ("track", Field::Song),
    ("title", Field::Song),
    ("artist", Field::Artist),
    ("album", Field::Album),
    ("genre", Field::Genre),
    ("year", Field::Year),
];

/// The kinds a word at the end of a line may name: not a source, a genre or a year, which are words of a title too often.
fn trailing(word: &str) -> Option<Field> {
    let word = word.to_lowercase();
    KEYWORDS
        .iter()
        .find(|(k, f)| {
            *k == word
                && matches!(
                    f,
                    Field::Song | Field::Artist | Field::Album | Field::Playlist
                )
        })
        .map(|(_, f)| f.clone())
}

/// The keywords, for the line under the field and for Tab.
pub const WORDS: [&str; 8] = [
    "song", "artist", "album", "genre", "year", "title", "track", "playlist",
];

/// The field a word names; `sources` are the names (lower case) a source answers to.
fn keyword(word: &str, sources: &[String]) -> Option<Field> {
    let word = word.to_lowercase();
    KEYWORDS
        .iter()
        .find(|(k, _)| *k == word)
        .map(|(_, f)| f.clone())
        .or_else(|| {
            sources
                .iter()
                .find(|s| **s == word)
                .map(|s| Field::Source(s.clone()))
        })
}

/// Splits `word` at its colon: the keyword and what follows the colon in the same word.
fn colon(word: &str) -> Option<(&str, &str)> {
    word.split_once(':').filter(|(k, _)| !k.is_empty())
}

pub fn parse(line: &str, sources: &[String]) -> Parsed {
    let line: String = line.chars().take(crate::LONGEST).collect();
    let whole = line.trim().to_string();
    let tokens: Vec<&str> = whole.split_whitespace().collect();
    let mut out = Parsed {
        whole: whole.clone(),
        ..Default::default()
    };
    let mut i = 0;
    let mut free: Vec<&str> = Vec::new();
    while i < tokens.len() {
        let token = tokens[i];
        // `artist:mountain`, `artist:` + value, `artist :mountain`, `artist : mountain`, `artist mountain`.
        let (field, meant, mut value, next) =
            if let Some((k, rest)) = colon(token).filter(|(k, _)| keyword(k, sources).is_some()) {
                (
                    keyword(k, sources),
                    true,
                    if rest.is_empty() { None } else { Some(rest) },
                    i + 1,
                )
            } else if let Some(field) = keyword(token, sources)
                .filter(|_| tokens.get(i + 1).is_some_and(|t| t.starts_with(':')))
            {
                let rest = tokens[i + 1].trim_start_matches(':');
                (
                    Some(field),
                    true,
                    if rest.is_empty() { None } else { Some(rest) },
                    i + 2,
                )
            } else {
                (keyword(token, sources), false, None, i + 1)
            };
        let Some(field) = field.filter(|_| free.is_empty()) else {
            free.extend(&tokens[i..]);
            break;
        };
        if matches!(field, Field::Source(_)) {
            // A source's name holds no words of its own: what follows is searched in that source.
            if next >= tokens.len() && value.is_none() {
                free.extend(&tokens[i..]);
                break;
            }
            out.guess |= !meant;
            out.parts.push((field, String::new()));
            if let Some(rest) = value {
                free.push(rest);
                free.extend(&tokens[next..]);
                break;
            }
            i = next;
            continue;
        }
        let mut at = next;
        let mut held: Vec<&str> = Vec::new();
        if meant {
            // With a colon the value is one word; the rest is free text, or the next keyword.
            if value.is_none() {
                value = tokens.get(at).copied();
                at += 1;
            }
            held.extend(value);
        } else {
            // Without a colon the value runs to the next keyword that has words after it.
            while at < tokens.len() {
                let looks = keyword(tokens[at], sources).is_some()
                    || colon(tokens[at]).is_some_and(|(k, _)| keyword(k, sources).is_some());
                if looks && !held.is_empty() && at + 1 < tokens.len() {
                    break;
                }
                held.push(tokens[at]);
                at += 1;
            }
        }
        if held.is_empty() {
            // A keyword with nothing after it is a word of the title.
            free.extend(&tokens[i..]);
            break;
        }
        out.guess |= !meant;
        out.parts.push((field, held.join(" ")));
        i = at;
        // The words after a one-word value that are no keyword are free text; a keyword goes on.
        if meant
            && tokens.get(i).is_some_and(|t| {
                keyword(t, sources).is_none()
                    && colon(t).is_none_or(|(k, _)| keyword(k, sources).is_none())
            })
        {
            free.extend(&tokens[i..]);
            break;
        }
    }
    if out.parts.is_empty() {
        // "wyclef jean artist": a word for the kind at the END, with words before it, is the same guess.
        if let Some((last, rest)) = tokens.split_last().filter(|(_, rest)| !rest.is_empty()) {
            if let Some(field) = trailing(last) {
                out.parts.push((field, rest.join(" ")));
                out.guess = true;
                free = Vec::new();
            }
        }
    }
    if out.parts.is_empty() {
        free = tokens;
    }
    out.free = free.join(" ");
    if out.parts.is_empty() {
        out.guess = false;
    }
    out
}

/// What the row that is the whole line adds: more than a source's best (50) and the crowd (34) together.
const EXACT_NAME: i32 = 100;

impl Parsed {
    /// The words that go to a service: no keyword, no source name.
    pub fn text(&self) -> String {
        let mut all: Vec<&str> = self
            .parts
            .iter()
            .filter(|(f, _)| !matches!(f, Field::Source(_)))
            .map(|(_, v)| v.as_str())
            .collect();
        all.push(&self.free);
        let text = all
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if self.parts.is_empty() {
            self.whole.clone()
        } else {
            text
        }
    }

    /// The source the line names, if it names one.
    pub fn source(&self) -> Option<&str> {
        self.parts.iter().find_map(|(f, _)| {
            if let Field::Source(s) = f {
                Some(s.as_str())
            } else {
                None
            }
        })
    }

    fn has(&self, wanted: &Field) -> bool {
        self.parts.iter().any(|(f, _)| f == wanted)
    }

    /// The words the order is made for: what is typed without genre and year, which no row says.
    pub fn ranked(&self) -> String {
        let kept: Vec<&str> = self
            .parts
            .iter()
            .filter(|(f, _)| {
                matches!(
                    f,
                    Field::Song | Field::Artist | Field::Album | Field::Playlist
                )
            })
            .map(|(_, v)| v.as_str())
            .chain(Some(self.free.as_str()))
            .filter(|s| !s.is_empty())
            .collect();
        if kept.is_empty() {
            self.text()
        } else {
            kept.join(" ")
        }
    }

    /// What a result is worth for this line (0: not for it). The line as typed counts too when it was only a
    /// guess, and its exact hits come first.
    pub fn worth(&self, c: &Candidate) -> i32 {
        let mut guessed = if self.guess || self.parts.is_empty() {
            score(&self.whole, c)
        } else {
            0
        };
        if self.guess && guessed > 0 && !self.parts.is_empty() && self.is_name(c) {
            // The whole line is this row's name: no reading of it with a word for a kind (a source's best, the
            // crowd of a shorter title) may stand above it (#308).
            guessed += EXACT_NAME;
        }
        if self.parts.is_empty() {
            return guessed;
        }
        guessed.max(self.narrowed(c))
    }

    /// Whether the whole line typed is the name of the row: a title without what is added in brackets, or the name of a playlist.
    fn is_name(&self, c: &Candidate) -> bool {
        if c.kind == Kind::Playlist {
            words(&self.whole) == words(&c.title)
        } else {
            crate::is_title(&self.whole, &c.title)
        }
    }

    /// The kind a word of the line asked for, if one did: its group stands first on the page.
    pub fn wanted(&self) -> Option<Kind> {
        self.parts.iter().find_map(|(f, _)| match f {
            Field::Song => Some(Kind::Song),
            Field::Artist => Some(Kind::Artist),
            Field::Album => Some(Kind::Album),
            Field::Playlist => Some(Kind::Playlist),
            _ => None,
        })
    }

    /// Whether playlists can be among the results: no keyword, or `playlist`, or only keywords that name no kind.
    pub fn wants_playlists(&self) -> bool {
        self.parts.is_empty() || self.has(&Field::Playlist) || parts_kind_free(self)
    }

    fn narrowed(&self, c: &Candidate) -> i32 {
        let text = self.ranked();
        if self.has(&Field::Playlist) {
            // `playlist lo fi`: the playlists whose names hold the words, nothing else.
            return if c.kind == Kind::Playlist {
                crate::name_worth(&text, &c.title)
            } else {
                0
            };
        }
        if parts_kind_free(self) {
            return score(&text, c);
        }
        let artist = self
            .parts
            .iter()
            .find(|(f, _)| *f == Field::Artist)
            .map(|(_, v)| words(v));
        let (song, album) = (self.has(&Field::Song), self.has(&Field::Album));
        let more = song
            || album
            || !self.free.is_empty()
            || self.has(&Field::Genre)
            || self.has(&Field::Year);
        let by_artist = |c: &Candidate| {
            artist.as_ref().is_some_and(|a| {
                !a.is_empty()
                    && a.iter()
                        .all(|w| words(&c.by).iter().any(|b| b == w || crate::near(w, b)))
            })
        };
        match c.kind {
            Kind::Artist => match (&artist, more) {
                (Some(_), false) => score(&text, c),
                // The whole text is the artist's name: "artist:led zeppelin".
                (Some(_), true) if score(&text, c) >= 100 => score(&text, c),
                (Some(_), true) => 0,
                _ => 0,
            },
            Kind::Song | Kind::Album => {
                let allowed = (c.kind == Kind::Song && (song || !album))
                    || (c.kind == Kind::Album && (album || !song));
                if !allowed || (artist.is_some() && !by_artist(c)) {
                    return 0;
                }
                if artist.is_some() && !more {
                    // The artist's top songs and records: after the artist, in the order they came.
                    return if c.kind == Kind::Song { 60 } else { 55 } + i32::from(c.library) * 3;
                }
                let worth = score(&text, c);
                // All the words typed are in the title of the kind asked for, small words left out: a top result, below the exact title.
                let asked = (c.kind == Kind::Album && album) || (c.kind == Kind::Song && song);
                if asked
                    && worth < 72
                    && crate::all(&words(&text), &words(&c.title)) == 2
                    && artist.is_none()
                {
                    72 + i32::from(c.library) * 3
                } else {
                    worth
                }
            }
            Kind::Playlist => {
                if parts_kind_free(self) {
                    score(&text, c)
                } else {
                    0
                }
            }
        }
    }
}

/// No keyword says what kind the result is.
fn parts_kind_free(p: &Parsed) -> bool {
    p.parts
        .iter()
        .all(|(f, _)| matches!(f, Field::Source(_) | Field::Genre | Field::Year))
}

/// Letters between two words, never more than `most` (then `most` + 1).
fn distance(a: &[char], b: &[char], most: usize) -> usize {
    if a.len().abs_diff(b.len()) > most {
        return most + 1;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        let mut least = row[0];
        for (j, y) in b.iter().enumerate() {
            let held = row[j + 1];
            row[j + 1] = (last + usize::from(x != y)).min(row[j] + 1).min(held + 1);
            last = held;
            least = least.min(row[j + 1]);
        }
        if least > most {
            return most + 1;
        }
    }
    row[b.len()].min(most + 1)
}

/// A word of four letters or more that is a slip of the other: one letter off in a short word, two in a
/// medium one, three in a long one ("missippi", "mississippi").
pub fn close(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let longest = a.len().max(b.len());
    if a.len().min(b.len()) < 4 {
        return false;
    }
    let most = match longest {
        0..=5 => 1,
        6..=8 => 2,
        _ => 3,
    };
    distance(&a, &b, most) <= most
}

/// A line with more words than this is not mended and not guessed at: the work grows with every word, and nobody
/// types a title of that length with a slip in it.
const MOST_WORDS: usize = 12;

/// The line mended from the words of names that are known: each typed word that is not known is put right by
/// the closest known one. None when a word has no near name or nothing needed mending.
pub fn mend(typed: &[String], known: &[String]) -> Option<Vec<String>> {
    if typed.len() > MOST_WORDS {
        return None;
    }
    let mut changed = false;
    let mut out = Vec::new();
    for word in typed {
        if known.contains(word) || word.chars().count() < 4 {
            out.push(word.clone());
            continue;
        }
        let best = known.iter().filter(|k| close(word, k)).min_by_key(|k| {
            distance(
                &word.chars().collect::<Vec<_>>(),
                &k.chars().collect::<Vec<_>>(),
                3,
            )
        })?;
        out.push(best.clone());
        changed = true;
    }
    changed.then_some(out)
}

/// What a second answer says the line meant: the words of the title (and artist) of the row whose words are
/// nearest to the typed ones, when every typed word is in it or close to a word in it. The row's own title
/// without "(Live)" and the like.
pub fn meant(typed: &[String], found: &[Candidate]) -> Option<String> {
    if typed.len() > MOST_WORDS {
        return None;
    }
    let mut best: Option<(usize, usize)> = None;
    for (at, c) in found.iter().enumerate() {
        let pool: Vec<String> = words(&c.title).into_iter().chain(words(&c.by)).collect();
        let mut exact = 0;
        let mut fixed = 0;
        for w in typed {
            if pool.contains(w) {
                exact += 1
            } else if pool.iter().any(|p| close(w, p)) {
                fixed += 1
            } else {
                exact = 0;
                fixed = 0;
                break;
            }
        }
        if fixed > 0 && best.is_none_or(|(_, n)| exact * 2 + fixed > n) {
            best = Some((at, exact * 2 + fixed));
        }
    }
    let (at, _) = best?;
    let c = &found[at];
    let pool: Vec<String> = words(&c.title).into_iter().chain(words(&c.by)).collect();
    let mended: Vec<String> = typed
        .iter()
        .map(|w| {
            if pool.contains(w) {
                w.clone()
            } else {
                pool.iter()
                    .find(|p| close(w, p))
                    .cloned()
                    .unwrap_or_else(|| w.clone())
            }
        })
        .collect();
    Some(mended.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_more_than_twelve_words_is_not_mended_or_guessed() {
        let known = vec!["jazzz".to_string()];
        let few: Vec<String> = ["jazz"; 12].iter().map(|s| s.to_string()).collect();
        let many: Vec<String> = ["jazz"; 13].iter().map(|s| s.to_string()).collect();
        assert!(mend(&few, &known).is_some(), "twelve words are mended");
        assert!(mend(&many, &known).is_none(), "thirteen are not");
        assert!(meant(&many, &[]).is_none());
    }

    fn p(line: &str) -> Parsed {
        parse(line, &["qobuz".to_string()])
    }
    fn part(f: Field, v: &str) -> (Field, String) {
        (f, v.to_string())
    }

    #[test]
    fn a_keyword_at_the_beginning_with_or_without_a_colon_any_case_and_blanks_narrows_the_search() {
        for line in [
            "song Mississippi Queen",
            "Song: Mississippi Queen",
            "SONG : Mississippi Queen",
            "song :Mississippi Queen",
            "track:Mississippi Queen",
        ] {
            let parsed = p(line);
            assert_eq!(parsed.text(), "Mississippi Queen", "{line}");
            assert!(matches!(parsed.parts[0].0, Field::Song), "{line}");
        }
        assert!(
            p("song Mississippi Queen").guess
                && !p("song: Mississippi Queen").guess
                && !p("song : Mississippi Queen").guess
        );
    }

    #[test]
    fn keywords_combine_and_a_word_after_a_colon_is_free_text() {
        let a = p("artist mountain song mississippi queen");
        assert_eq!(
            a.parts,
            vec![
                part(Field::Artist, "mountain"),
                part(Field::Song, "mississippi queen")
            ]
        );
        let b = p("artist:mountain mississippi");
        assert_eq!(
            (b.parts.clone(), b.free.as_str(), b.text().as_str()),
            (
                vec![part(Field::Artist, "mountain")],
                "mississippi",
                "mountain mississippi"
            )
        );
        let c = p("qobuz: artist mountain");
        assert_eq!((c.source(), c.text().as_str()), (Some("qobuz"), "mountain"));
    }

    #[test]
    fn a_title_that_begins_with_a_keyword_is_still_the_whole_line() {
        for line in ["Song 2", "Album of the Year", "Artist", "song", "year"] {
            let parsed = p(line);
            assert_eq!(parsed.whole, line);
            assert!(
                parsed.text() == line || parsed.guess,
                "{line}: the whole line is searched too"
            );
        }
        assert!(p("Artist").parts.is_empty() && p("song").parts.is_empty());
    }

    #[test]
    fn the_exact_title_that_begins_like_a_keyword_goes_before_what_the_guess_finds() {
        let song = |t: &str, by: &str| Candidate {
            kind: Kind::Song,
            title: t.into(),
            by: by.into(),
            album: String::new(),
            top: false,
            library: false,
            ..Default::default()
        };
        let (blur, other) = (song("Song 2", "Blur"), song("Two", "Somebody"));
        let parsed = p("Song 2");
        assert!(parsed.worth(&blur) > parsed.worth(&other));
        let year = p("Album of the Year");
        let album = Candidate {
            kind: Kind::Album,
            title: "Album of the Year".into(),
            by: "Faith No More".into(),
            album: String::new(),
            top: false,
            library: false,
            ..Default::default()
        };
        assert!(year.worth(&album) >= 70, "{}", year.worth(&album));
    }

    #[test]
    fn an_artist_alone_gives_the_artist_first_and_then_their_songs_not_the_namesakes() {
        let make = |kind, title: &str, by: &str| Candidate {
            kind,
            title: title.into(),
            by: by.into(),
            album: String::new(),
            top: false,
            library: false,
            ..Default::default()
        };
        let parsed = p("artist mountain");
        let (a, goats, song, other) = (
            make(Kind::Artist, "Mountain", ""),
            make(Kind::Artist, "The Mountain Goats", ""),
            make(Kind::Song, "Nantucket Sleighride", "Mountain"),
            make(Kind::Song, "Mountain", "Somebody"),
        );
        assert!(parsed.worth(&a) >= 100 && parsed.worth(&a) > parsed.worth(&goats));
        assert!(parsed.worth(&song) > 0 && parsed.worth(&other) == 0);
        assert!(parsed.worth(&a) > parsed.worth(&song));
    }

    #[test]
    fn a_word_is_close_to_its_misspelling_and_not_to_another_word() {
        assert!(
            close("missippi", "mississippi")
                && close("missisippi", "mississippi")
                && close("quen", "queen")
        );
        assert!(!close("queen", "green") && !close("mount", "mountain") && !close("abc", "abd"));
        let known: Vec<String> = ["mississippi", "queen", "mountain"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            mend(&["missippi".into(), "queen".into()], &known),
            Some(vec!["mississippi".to_string(), "queen".to_string()])
        );
        assert_eq!(mend(&["queen".into()], &known), None);
    }

    #[test]
    fn the_word_playlist_narrows_to_playlists_with_or_without_a_colon() {
        let list = Candidate {
            kind: Kind::Playlist,
            title: "Lo-Fi Hip-Hop Beats".into(),
            by: String::new(),
            album: String::new(),
            top: false,
            library: false,
            ..Default::default()
        };
        let song = Candidate {
            kind: Kind::Song,
            title: "Lo Fi".into(),
            by: "X".into(),
            album: String::new(),
            top: false,
            library: true,
            ..Default::default()
        };
        for line in ["playlist lo fi", "playlist:lo fi", "Playlists : lo fi"] {
            let parsed = p(line);
            assert!(
                parsed.has(&Field::Playlist) && parsed.wants_playlists(),
                "{line}"
            );
            assert!(
                parsed.worth(&list) > 0 && parsed.worth(&song) == 0,
                "{line}"
            );
            assert_eq!(parsed.ranked(), "lo fi", "{line}");
        }
        assert!(!p("artist:foo").wants_playlists() && p("lo fi").wants_playlists());
        assert!(
            p("playlist").parts.is_empty(),
            "a keyword alone is a word of the title"
        );
    }
}
