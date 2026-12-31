//! Spellings compared with case and punctuation ignored, and what a title says about its recording.
use crate::Kind;

/// Letters and digits, lowercased; everything else dropped. Empty means unknown.
pub fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Tags come from files and servers nobody checked. More letters than this in
/// one, or more names than [`MAX_NAMES`] in one field, are not read.
const MAX_CHARS: usize = 256;
pub const MAX_NAMES: usize = 32;

/// The part of a tag that is read.
pub fn clip(s: &str) -> &str {
    s.char_indices().nth(MAX_CHARS).map_or(s, |(i, _)| &s[..i])
}

/// A tag as it may stand in a reason: without what could steer a terminal or turn the text
/// around. A control character becomes a space, a character that draws nothing goes away (the
/// two joiners stay, because scripts and emoji need them).
pub fn plain(s: &str) -> String {
    let kept: String = s
        .chars()
        .filter(|c| !is_hidden(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Format characters: marks and overrides of direction, zero width, tags, annotations.
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{61C}' | '\u{180E}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

/// A Latin letter without its accent: "Motörhead" and "Motorhead" are one.
fn bare(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' | 'ı' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ś' | 'š' | 'ş' => 's',
        'ź' | 'ż' | 'ž' => 'z',
        'ł' => 'l',
        'ř' => 'r',
        c => c,
    }
}

/// Like [`norm`], without "The" at either end, accents, and with "&" as "and": "The Clash", "Clash"
/// and "Clash, The" are one.
pub fn artist_key(s: &str) -> String {
    let s = s.trim();
    let s = match s.len().checked_sub(5).and_then(|at| s.split_at_checked(at)) {
        Some((front, end)) if end.eq_ignore_ascii_case(", the") => front,
        _ => s,
    };
    let rest = match s.get(..4) {
        Some(p) if p.eq_ignore_ascii_case("the ") => &s[4..],
        _ => s,
    };
    let key: String = norm(&rest.replace(['&', '+'], " and ")).chars().map(bare).collect();
    if key.is_empty() {
        norm(s)
    } else {
        key
    }
}

/// Whether two names are one artist, whatever the spelling.
pub fn same_name(a: &str, b: &str) -> bool {
    let key = artist_key(clip(a));
    !key.is_empty() && key == artist_key(clip(b))
}

/// The ways an artist's name stands in tags, for who has to look for it letter by letter: as given, with "The" before
/// it, after it and without, and with "&" for "and". Accents stay as they are. Four at most, the likely ones first.
pub fn spellings(name: &str) -> Vec<String> {
    let name = clip(name).trim();
    if name.is_empty() {
        return Vec::new();
    }
    let strip = |s: &str, at: usize, the: &str| match (s.get(..at), s.get(at..)) {
        (Some(a), Some(b)) if a.eq_ignore_ascii_case(the) => Some(b.trim().to_string()),
        (Some(a), Some(b)) if b.eq_ignore_ascii_case(the) => Some(a.trim().to_string()),
        _ => None,
    };
    let without = strip(name, 4, "the ").or_else(|| strip(name, name.len().saturating_sub(5), ", the"));
    let mut all = vec![name.to_string()];
    match without {
        Some(bare) if !bare.is_empty() => all.extend([format!("The {bare}"), format!("{bare}, The"), bare]),
        _ => {
            for (from, to) in [(" & ", " and "), (" and ", " & ")] {
                if name.contains(from) {
                    all.push(name.replace(from, to));
                }
            }
            all.push(format!("The {name}"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    all.retain(|s| !s.is_empty() && seen.insert(s.to_lowercase()));
    all.truncate(4);
    all
}

/// Names that say that nobody knows who it is, or that it is many.
pub fn is_nobody(name: &str) -> bool {
    matches!(
        norm(name).as_str(),
        "" | "unknown"
            | "unknownartist"
            | "artistunknown"
            | "noartist"
            | "various"
            | "variousartists"
            | "variousartist"
            | "va"
            | "diverse"
            | "verschiedene"
            | "verschiedeneinterpreten"
            | "unbekannt"
            | "unbekannterinterpret"
            | "unbekannterkünstler"
            | "onbekend"
            | "onbekendeartiest"
            | "diverseartiesten"
            | "artisteinconnu"
            | "artistesdivers"
            | "artistadesconocido"
            | "variosartistas"
            | "artistasconosciuto"
            | "artistivari"
            | "artistadesconhecido"
            | "váriosartistas"
            | "varios"
            | "vários"
            | "variosintérpretes"
            | "variosinterpretes"
            | "artistasvarios"
            | "variousinterprets"
            | "variousinterpreters"
            | "variousperformers"
            | "diversartistes"
            | "verschiedenekünstler"
            | "blandadeartister"
            | "ヴァリアスアーティスト"
            | "オムニバス"
            | "群星"
    )
}

/// The artists of a credit, the first one first: "A feat. B" is A and B, and so are "A; B" and
/// "A • B", as music servers join the artists of a duet.
/// "A & B" stays one: it is as often a name as a list.
pub fn credits(s: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for p in parts(clip(s)) {
        if names.len() < MAX_NAMES && !names.contains(&p) {
            names.push(p);
        }
    }
    names
}

/// The credit that says who made a song: its own, and the album's artist only where the song names nobody.
pub(crate) fn credit<'a>(artist: &'a str, album_artist: &'a str) -> &'a str {
    if is_nobody(clip(artist)) { clip(album_artist) } else { clip(artist) }
}

/// Everybody a song is credited to, guests too: the names a list asks [`crate::Allow`] for.
pub fn credited(artist: &str, album_artist: &str) -> Vec<String> {
    credits(credit(artist, album_artist)).into_iter().filter(|a| !is_nobody(a)).collect()
}

/// The first artist of a credit, empty when it names nobody. A stray comma at its ends is not part of the name.
pub fn main_artist(credit: &str) -> String {
    let first = credits(credit).into_iter().find(|a| !is_nobody(a)).unwrap_or_default();
    first.trim_matches(|c: char| c == ',' || c.is_whitespace()).to_string()
}

/// The artist an album is credited to, `None` when that is nobody or many (a sampler, a soundtrack).
pub fn album_artist(credit: &str) -> Option<String> {
    let many = |name: &str| {
        matches!(norm(name).as_str(), "soundtrack" | "soundtracks" | "originalsoundtrack" | "ost" | "compilation" | "compilations")
    };
    credits(credit).into_iter().next().filter(|a| !is_nobody(a) && !many(a))
}

/// The name before "& The Band", "and Friends", ", Somebody" or "Quintet", the
/// shortest first. Where the library also has that name by itself, both are
/// one artist, or one person would fill a list under four spellings.
pub fn leaders(name: &str) -> Vec<String> {
    const JOINS: [&str; 14] = [
        "&",
        "and",
        "with",
        "und",
        "et",
        "y",
        "+",
        "trio",
        "quartet",
        "quintet",
        "sextet",
        "septet",
        "orchestra",
        "band",
    ];
    let words: Vec<&str> = name.split_whitespace().collect();
    (1..words.len())
        .filter(|&i| {
            words[i - 1].ends_with(',') || JOINS.contains(&words[i].to_lowercase().as_str())
        })
        .map(|i| artist_key(&words[..i].join(" ")))
        .filter(|k| !k.is_empty())
        .collect()
}

fn parts(s: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    for word in s
        .replace([';', '•', '(', ')', '[', ']'], " ; ")
        .split_whitespace()
    {
        let bare = word.trim_end_matches('.').to_lowercase();
        if word == ";" || matches!(bare.as_str(), "feat" | "ft" | "featuring") {
            parts.push(String::new());
        } else if let Some(p) = parts.last_mut() {
            p.push(' ');
            p.push_str(word);
        }
    }
    parts
        .into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !norm(p).is_empty())
        .collect()
}

const EDITION: [&str; 19] = [
    "remaster",
    "remastered",
    "mono",
    "stereo",
    "live",
    "version",
    "edit",
    "mix",
    "remix",
    "demo",
    "take",
    "bonus",
    "deluxe",
    "edition",
    "expanded",
    "anniversary",
    "reissue",
    "acoustic",
    "instrumental",
];

/// Whether the title says that it is not the song as it is known: live, a demo, a remix.
pub fn is_edition(title: &str) -> bool {
    const OTHER: [&str; 9] = ["live", "demo", "take", "remix", "bonus", "instrumental", "karaoke", "rehearsal", "outtake"];
    let from = [title.find('('), title.find('['), title.find(" - "), title.find(" \u{2013} "), title.find(" \u{2014} ")].into_iter().flatten().min();
    from.is_some_and(|i| title[i..].split(|c: char| !c.is_alphanumeric()).any(|w| OTHER.contains(&w.to_lowercase().as_str())))
}

/// The title without what names an edition: "Song (2009 Remaster)" and
/// "Song - Live" are "song". One list wants a song once, whatever the edition.
pub fn song_key(title: &str) -> String {
    let mut t = title.trim();
    loop {
        let open = match t.chars().last() {
            Some(')') => t.rfind('('),
            Some(']') => t.rfind('['),
            _ => None,
        };
        let cut = open.or_else(|| {
            [" - ", " \u{2013} ", " \u{2014} "]
                .into_iter()
                .filter_map(|sep| t.rfind(sep))
                .max()
                .filter(|&i| {
                    t[i..]
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| EDITION.contains(&w.to_lowercase().as_str()))
                })
        });
        match cut {
            Some(i) if !norm(&t[..i]).is_empty() => t = t[..i].trim_end(),
            _ => return norm(t),
        }
    }
}

/// Tags that fill the genre field and say nothing about the music.
pub fn is_no_genre(key: &str) -> bool {
    matches!(
        key,
        "" | "other"
            | "unknown"
            | "unknowngenre"
            | "genreunknown"
            | "misc"
            | "miscellaneous"
            | "none"
            | "various"
            | "undefined"
            | "default"
            | "genreonbekend"
            | "onbekend"
            | "autre"
            | "inconnu"
            | "sonstige"
            | "andere"
            | "otros"
    )
}

/// Like [`norm`]: "Rock Music" is "Rock".
pub fn genre_key(genre: &str) -> String {
    let key = norm(genre);
    match key.strip_suffix("music") {
        Some(rest) if !rest.is_empty() => rest.to_string(),
        _ => key,
    }
}

/// A genre that names half of all music whatever the library.
pub fn is_umbrella(genre: &str) -> bool {
    const WORDS: [&str; 11] = ["rock", "pop", "alternative", "alternatif", "music", "general", "international", "world", "popular", "oldies", "contemporary"];
    let mut words = genre.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).peekable();
    words.peek().is_some() && words.all(|w| WORDS.contains(&w.to_lowercase().as_str()))
}

/// Specific, non-umbrella words of a genre name (for neighbouring genre widening).
pub fn genre_words(genre: &str) -> Vec<String> {
    genre
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.chars().map(bare).flat_map(|c| c.to_lowercase()).collect::<String>())
        .filter(|w| w.chars().count() >= 3 && !is_umbrella(w))
        .collect()
}

/// Music for a few weeks of the year: it fits only a seed that is the same.
pub fn is_seasonal(title: &str, genres: &[String]) -> bool {
    const WORDS: [&str; 12] = [
        "christmas",
        "xmas",
        "santaclaus",
        "jinglebell",
        "silentnight",
        "winterwonderland",
        "weihnacht",
        "kerstmuziek",
        "navidad",
        "natale",
        "noël",
        "feliznavidad",
    ];
    genres
        .iter()
        .map(String::as_str)
        .chain([title])
        .map(norm)
        .any(|k| WORDS.iter().any(|w| k.contains(w)))
}

/// What a track is, as far as its tags and length say. A length of zero means unknown.
pub fn kind_of(title: &str, genres: &[String], duration_ms: u64) -> Kind {
    const SPOKEN: [&str; 9] = [
        "speech",
        "spoken",
        "spokenword",
        "audiobook",
        "audiobooks",
        "podcast",
        "interview",
        "hörbuch",
        "luisterboek",
    ];
    /// Whole titles of what stands between the songs of a record or a concert.
    const BETWEEN: [&str; 14] = [
        "intro", "outro", "introduction", "bandintroduction", "bandintroductions", "bandintros", "applause", "crowd", "crowdnoise", "announcement",
        "stagebanter", "banter", "tuning", "dialogue",
    ];
    let full = title;
    let title = norm(title);
    let first = full.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or_default().to_lowercase();
    if genres.iter().any(|g| SPOKEN.contains(&norm(g).as_str())) 
        || title == "interview"
        || (first == "speech" || first == "interview") && duration_ms < 60_000
        || BETWEEN.contains(&title.as_str())
    {
        Kind::Spoken
    } else if title == "silence" || title == "silent" || title == "blank" {
        Kind::Silent
    } else if duration_ms > 0 && duration_ms < 40_000 {
        Kind::Fragment
    } else {
        Kind::Music
    }
}
