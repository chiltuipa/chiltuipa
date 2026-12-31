//! A playlist file (M3U, M3U8) as it comes from outside: what its lines name,
//! what the library is asked for a line, and which answer is that song.
//!
//! The file may come from anybody. Its size, the number of its lines and the
//! length of a path are limited; a text of it that is shown has no control and
//! no invisible character; an address in it (a web address, a share of another
//! computer) is never a file and so is never contacted: it is only reported.
//!
//! Invariants: [`read`] never panics and leaves nothing out without a word: a
//! line that names something is an [`Entry`], in the order of the file, and a
//! file with more than can be kept is refused as a whole. Only a line that begins
//! with `#` is a comment, as the format has it. [`best`] takes a song only when
//! artist and title (or title and folder) are the same letters and digits, and
//! the length fits when both sides say one; a title alone is never enough, and a
//! number in a title is left out only when no other song fits then. A song that
//! is not found is better than a wrong one.

use crate::name::{clean, is_invisible, MAX_NAME};
use crate::words::key;
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// The largest file read, in bytes.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// The most songs of one file; a playlist of a server holds as many.
pub const MAX_ENTRIES: usize = 10_000;
/// The longest path of a line, in bytes.
pub const MAX_PATH: usize = 4096;
/// The longest text of a line that is shown, in characters.
pub const MAX_SHOWN: usize = 200;
/// How far the length in the file and the one in the library may be apart, in seconds: another pressing
/// of the song, not a live version.
pub const LENGTH_SLACK: u64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListError {
    TooLarge,
    TooMany,
    /// Not a text at all.
    NotText,
    /// No line names a song.
    Empty,
}

impl fmt::Display for ListError {
    /// The English msgids; the caller translates.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ListError::TooLarge => "That playlist file is too large",
            ListError::TooMany => "That playlist file has more than 10,000 songs",
            ListError::NotText => "That is not a playlist file",
            ListError::Empty => "That playlist file names no songs",
        })
    }
}

impl std::error::Error for ListError {}

/// Where a line says its song is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The path, in the ways it may be meant (as written, `%20` read as a space, `\` as `/`), likeliest first. Empty
    /// when no path can be made of the line.
    Files(Vec<String>),
    /// A web address or a share of another computer.
    Address,
}

/// One song of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub place: Place,
    /// "Artist - Title" (or only a title) as the line before it says, empty when none does.
    pub said: String,
    pub seconds: Option<u64>,
    /// What a report calls it.
    pub shown: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// The name the file gives itself, or empty.
    pub name: String,
    pub entries: Vec<Entry>,
}

/// Reads the bytes of a playlist file.
pub fn read(bytes: &[u8]) -> Result<List, ListError> {
    if bytes.len() > MAX_BYTES {
        return Err(ListError::TooLarge);
    }
    let text = decode(bytes)?;
    let mut list = List::default();
    let (mut seconds, mut said) = (None, String::new());
    for line in text.split(['\n', '\r']).map(str::trim).filter(|line| !line.is_empty()) {
        if line.starts_with('#') {
            if let Some(info) = tag(line, "#EXTINF:") {
                (seconds, said) = info_of(info);
            } else if let Some(name) = tag(line, "#PLAYLIST:").filter(|_| list.name.is_empty()) {
                list.name = shown(name, MAX_NAME);
            }
            continue;
        }
        if list.entries.len() == MAX_ENTRIES {
            return Err(ListError::TooMany);
        }
        let place = place_of(line);
        let said = std::mem::take(&mut said);
        let called = if !said.is_empty() {
            said.clone()
        } else if place == Place::Address {
            shown(&address(line), MAX_SHOWN)
        } else {
            shown(names(line).last().copied().unwrap_or(line), MAX_SHOWN)
        };
        list.entries.push(Entry { place, said, seconds: seconds.take(), shown: called });
    }
    if list.entries.is_empty() {
        return Err(ListError::Empty);
    }
    Ok(list)
}

/// UTF-8, or else the Western code page that old programs write a `.m3u` in.
fn decode(bytes: &[u8]) -> Result<String, ListError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.contains(&0) {
        return Err(ListError::NotText);
    }
    Ok(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|b| western(*b)).collect(),
    })
}

/// One byte of Windows-1252; a place it leaves empty stays the control character it is in Latin-1.
fn western(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
        '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// What follows `name` at the start of the line, in capitals or not.
fn tag<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let head = line.get(..name.len())?;
    head.eq_ignore_ascii_case(name).then(|| &line[name.len()..])
}

/// `61,Artist - Title`, `-1 key="a, b",Title`: the length and the text.
fn info_of(info: &str) -> (Option<u64>, String) {
    let info = info.trim_start();
    let digits = info.len() - info.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let seconds = info[..digits].parse::<u64>().ok().filter(|s| *s > 0);
    let mut quoted = false;
    let comma = info.char_indices().find(|(_, c)| {
        quoted ^= *c == '"';
        *c == ',' && !quoted
    });
    let said = comma.map(|(at, _)| &info[at + 1..]).or_else(|| info.split_once(',').map(|(_, said)| said)).unwrap_or_default();
    (seconds, shown(said, MAX_SHOWN))
}

/// A text of the file made fit to be shown and to be a name.
fn shown(text: &str, max: usize) -> String {
    let kept: String = text.chars().filter(|c| !c.is_control() && !is_invisible(*c)).collect();
    kept.trim().chars().take(max).collect::<String>().trim_end().to_string()
}

/// An address without what may be a secret in it: a name and password, and all after `?` or `#`.
fn address(line: &str) -> String {
    let line = line.split(['?', '#']).next().unwrap_or_default();
    let Some((scheme, rest)) = line.split_once("://") else { return line.to_string() };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    format!("{scheme}://{}{path}", host.rsplit('@').next().unwrap_or_default())
}

/// `\\computer\share`, in any mix of the two strokes: Windows would ask that computer for it.
fn is_share(path: &str) -> bool {
    let mut first = path.chars();
    let stroke = |c: Option<char>| matches!(c, Some('/' | '\\'));
    stroke(first.next()) && stroke(first.next())
}

fn place_of(line: &str) -> Place {
    let path = match tag(line, "file:") {
        Some(rest) => {
            let path = match rest.strip_prefix("//") {
                None => rest,
                Some(rest) => match rest.find('/') {
                    Some(at) if at == 0 || rest[..at].eq_ignore_ascii_case("localhost") => &rest[at..],
                    _ => return Place::Address,
                },
            };
            let path = percent(path).unwrap_or_else(|| path.to_string());
            // "/C:/Music" is "C:/Music".
            let drive = matches!(path.as_bytes(), [b'/', letter, b':', ..] if letter.is_ascii_alphabetic());
            if drive { path[1..].to_string() } else { path }
        }
        None if line.contains("://") => return Place::Address,
        None => line.to_string(),
    };
    if is_share(&path) {
        return Place::Address;
    }
    let mut ways = vec![path];
    if line.contains('%') {
        let read = percent(&ways[0]);
        ways.extend(read);
    }
    if !cfg!(windows) {
        let turned: Vec<String> = ways.iter().filter(|way| way.contains('\\')).map(|way| way.replace('\\', "/")).collect();
        ways.extend(turned);
    }
    let mut kept: Vec<String> = Vec::new();
    for way in ways {
        if !way.is_empty() && way.len() <= MAX_PATH && !is_share(&way) && !way.chars().any(char::is_control) && !kept.contains(&way) {
            kept.push(way);
        }
    }
    Place::Files(kept)
}

/// `%20` read as the byte it stands for; none when the result is not text.
fn percent(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let digit = |at: usize| bytes.get(at).and_then(|b| char::from(*b).to_digit(16)).and_then(|d| u8::try_from(d).ok());
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match (bytes[at], digit(at + 1), digit(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                at += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The names of a path, whichever stroke divides them.
fn names(path: &str) -> Vec<&str> {
    path.split(['/', '\\']).filter(|name| !matches!(*name, "" | "." | "..")).collect()
}

/// `path` from the folder `base` of the playlist file, with `.` and `..` worked out, as the library spells a path.
/// The disk is not asked.
pub fn from_folder(base: &Path, path: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for part in base.join(path).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                // At the root there is nothing above.
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            part => out.push(part),
        }
    }
    out
}

/// What the library is asked when the path of a line leads to no song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// "Artist - Title".
    Said(String),
    /// A title, and one of the folders over the file: the artist or the record. `numbers` are those the name of the
    /// file has before this title ("03", "3" in "03 3. Allegro"): one of them may belong to it.
    Named { title: String, folder: String, numbers: Vec<String> },
}

impl Ask {
    /// The words for the library's search.
    pub fn words(&self) -> String {
        match self {
            Ask::Said(said) => said.clone(),
            Ask::Named { title, folder, .. } => format!("{folder} {title}"),
        }
    }
}

/// The questions for one song, the surest first.
pub fn asks(entry: &Entry) -> Vec<Ask> {
    let mut asks = Vec::new();
    if !key(&entry.said).is_empty() {
        asks.push(Ask::Said(entry.said.clone()));
    }
    let Place::Files(ways) = &entry.place else { return asks };
    // The last way is the one with the signs of other systems read.
    let names = ways.last().map(|way| names(way)).unwrap_or_default();
    let Some((file, folders)) = names.split_last() else { return asks };
    let stem = file.rsplit_once('.').map_or(*file, |(stem, _)| stem).replace('_', " ");
    let (before, title) = numbered(&stem);
    if title.contains(" - ") && !key(title).is_empty() {
        asks.push(Ask::Said(title.to_string()));
    }
    // A line that says only a title names no artist: the folders have to.
    let alone = Some(entry.said.as_str()).filter(|said| !said.contains(" - ") && key(said) != key(title));
    for said in alone.into_iter().chain([title]).filter(|title| !key(title).is_empty()) {
        for folder in folders.iter().rev().take(2).rev().filter(|folder| !key(folder).is_empty()) {
            let numbers = if key(said) == key(title) { numbers_of(before) } else { Vec::new() };
            asks.push(Ask::Named { title: said.to_string(), folder: folder.replace('_', " "), numbers });
        }
    }
    asks
}

/// The number before a name, and the name: "01 Dew", "1-03. Dew" and "02 - Dew" are "Dew"; "1979" stays.
fn numbered(stem: &str) -> (&str, &str) {
    let stem = stem.trim();
    let rest = stem.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, ' ' | '.' | '-'));
    let before = &stem[..stem.len() - rest.len()];
    // "99problems" is a name.
    if rest.is_empty() || before.ends_with(|c: char| c.is_ascii_digit()) { ("", stem) } else { (before, rest) }
}

fn numbers_of(before: &str) -> Vec<String> {
    before.split(|c: char| !c.is_ascii_digit()).filter(|number| !number.is_empty()).map(str::to_string).collect()
}

/// A song of the library that may be the one asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// 0 when it is not known.
    pub seconds: u64,
}

/// Which of `songs` (in the order the library ranks them) the question means: the surest title, and of those the nearest
/// in length.
pub fn best(ask: &Ask, seconds: Option<u64>, songs: &[Song]) -> Option<usize> {
    let mut found: Option<((Fit, u64), usize)> = None;
    // The titles that fit only without a number the file does not have.
    let mut guesses: Vec<String> = Vec::new();
    for (at, song) in songs.iter().enumerate() {
        let apart = seconds.filter(|_| song.seconds > 0).map(|s| s.abs_diff(song.seconds));
        if apart.is_some_and(|apart| apart > LENGTH_SLACK) {
            continue;
        }
        let Some(fit) = fit(ask, song) else { continue };
        if fit == Fit::Guess && !guesses.contains(&key(&song.title)) {
            guesses.push(key(&song.title));
        }
        let rank = (fit, apart.unwrap_or(LENGTH_SLACK + 1));
        if found.is_none_or(|(nearest, _)| rank < nearest) {
            found = Some((rank, at));
        }
    }
    // "1. Allegro" or "3. Allegro" for an "Allegro": nothing says which.
    found.filter(|((fit, _), _)| *fit != Fit::Guess || guesses.len() == 1).map(|(_, at)| at)
}

/// How a song fits a question, the surest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// The file has a number of its own before the whole title: "03 3. Allegro" for "3. Allegro".
    Whole,
    Exact,
    /// The number of the title is the only one the file has: "99 Luftballons".
    Number,
    /// The title fits without its number, and the file does not have that number.
    Guess,
}

fn fit(ask: &Ask, song: &Song) -> Option<Fit> {
    match ask {
        Ask::Said(said) => {
            // A title alone is too little, also for a song without an artist.
            let whole = !key(&song.title).is_empty() && (!key(&song.artist).is_empty() || said.contains(" - "));
            (whole && key(&format!("{} - {}", song.artist, song.title)) == key(said)).then_some(Fit::Exact)
        }
        Ask::Named { title, folder, numbers } => {
            let (wanted, folder) = (key(title), key(folder));
            if wanted.is_empty() || folder.is_empty() || (key(&song.artist) != folder && key(&song.album) != folder) {
                return None;
            }
            if key(&song.title) == wanted {
                return Some(Fit::Exact);
            }
            let (before, rest) = numbered(&song.title);
            let own = numbers_of(before);
            if own.is_empty() || key(rest) != wanted {
                None
            } else if numbers.ends_with(&own) {
                Some(if numbers.len() > own.len() { Fit::Whole } else { Fit::Number })
            } else {
                // With two numbers in the file, one of them is most likely the title's, and it is another one.
                (numbers.len() < 2).then_some(Fit::Guess)
            }
        }
    }
}

/// The name of the new playlist: the one the file gives itself, else the name of the file.
pub fn list_name(own: &str, stem: &str) -> Option<String> {
    [own, stem].iter().find_map(|text| clean(&shown(text, MAX_NAME)).ok())
}

/// `name`, or "name (2)" and on when there is one called so already: an import never changes a playlist that is there.
pub fn free_name(name: &str, taken: &[String]) -> String {
    let is_free = |name: &str| !taken.iter().any(|t| t == name);
    if is_free(name) {
        return name.to_string();
    }
    let short: String = name.chars().take(MAX_NAME - 10).collect();
    (2..=taken.len() + 2).map(|n| format!("{} ({n})", short.trim_end())).find(|name| is_free(name)).unwrap_or_else(|| name.to_string())
}

/// The kinds of playlist file Chilpa writes, by their ending; any other name gets the first one behind it, so that no
/// song or picture is ever written over by a slip.
pub const KINDS: [&str; 4] = ["m3u8", "m3u", "xspf", "json"];

/// The file an export goes to.
pub fn export_file(path: PathBuf) -> PathBuf {
    let known = path.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()));
    if known {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(KINDS[0]);
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(entry: &Entry) -> Vec<&str> {
        match &entry.place {
            Place::Files(ways) => ways.iter().map(String::as_str).collect(),
            Place::Address => panic!("an address: {entry:?}"),
        }
    }

    fn song(artist: &str, title: &str, album: &str, seconds: u64) -> Song {
        Song { title: title.into(), artist: artist.into(), album: album.into(), seconds }
    }

    fn named(title: &str, folder: &str, numbers: &[&str]) -> Ask {
        Ask::Named { title: title.into(), folder: folder.into(), numbers: numbers.iter().map(|n| n.to_string()).collect() }
    }

    #[test]
    fn names_lengths_and_paths_are_read_in_order() {
        let list = read(b"\xEF\xBB\xBF#EXTM3U\r\n#PLAYLIST:Late night\r\n#EXTINF:61,Anna Bell - Dew\r\na/Dew.flac\r\n\r\n#EXTINF:-1 tvg-name=\"x, y\",Gate\r\n../b/Gate.flac\r\nplain.flac").unwrap();
        assert_eq!(list.name, "Late night");
        let said: Vec<_> = list.entries.iter().map(|e| (e.said.as_str(), e.seconds, e.shown.as_str())).collect();
        assert_eq!(said, [("Anna Bell - Dew", Some(61), "Anna Bell - Dew"), ("Gate", None, "Gate"), ("", None, "plain.flac")]);
        assert_eq!(files(&list.entries[1]), ["../b/Gate.flac"]);
    }

    #[test]
    fn a_file_that_is_no_list_or_too_big_is_refused_whole() {
        assert_eq!(read(b""), Err(ListError::Empty));
        assert_eq!(read(b"#EXTM3U\n#EXTINF:1,x\n"), Err(ListError::Empty));
        assert_eq!(read(b"RIFF\0\0"), Err(ListError::NotText));
        assert_eq!(read(&vec![b'a'; MAX_BYTES + 1]), Err(ListError::TooLarge));
        assert_eq!(read("a\n".repeat(MAX_ENTRIES).as_bytes()).unwrap().entries.len(), MAX_ENTRIES);
        assert_eq!(read("a\n".repeat(MAX_ENTRIES + 1).as_bytes()), Err(ListError::TooMany));
    }

    #[test]
    fn an_old_file_is_read_in_the_western_code_page() {
        let list = read(b"Zo\xEB/Caf\xE9 \x96 1.mp3").unwrap();
        assert_eq!(files(&list.entries[0]), ["Zoë/Café – 1.mp3"]);
    }

    #[test]
    fn an_address_or_a_share_is_never_a_file() {
        for line in ["http://example.org/a.mp3", "HTTPS://example.org/a.mp3", "smb://nas/a.mp3", "file://nas/music/a.mp3", r"\\nas\music\a.mp3", "//nas/music/a.mp3", r"/\nas\a.mp3", "file:////nas/a.mp3", "file:///%5Cnas/a.mp3"] {
            assert_eq!(read(line.as_bytes()).unwrap().entries[0].place, Place::Address, "{line}");
        }
        assert_eq!(files(&read(b"%5C%5Cnas/a.mp3").unwrap().entries[0]), ["%5C%5Cnas/a.mp3"], "a share is not read out of the signs either");
        let shown = read(b"https://me:secret@example.org/a.mp3?token=1#x").unwrap().entries.remove(0).shown;
        assert_eq!(shown, "https://example.org/a.mp3", "no password and no token in a report");
    }

    #[test]
    fn the_ways_a_path_may_be_written() {
        let of = |line: &str| read(line.as_bytes()).unwrap().entries.remove(0);
        assert_eq!(files(&of("file:///music/A%20B/c.flac")), ["/music/A B/c.flac"]);
        assert_eq!(files(&of("file://localhost/a.flac")), ["/a.flac"]);
        assert_eq!(files(&of("file:///C:/a.flac")), ["C:/a.flac"]);
        assert_eq!(files(&of("A%20B.flac")), ["A%20B.flac", "A B.flac"]);
        assert_eq!(files(&of("100%.flac")), ["100%.flac"]);
        if !cfg!(windows) {
            assert_eq!(files(&of(r"A\b.flac")), [r"A\b.flac", "A/b.flac"]);
        }
        assert!(files(&of("a\u{1b}[2Jb.flac")).is_empty(), "no control character gets into a path");
        assert_eq!(of("a\u{1b}[2Jb.flac").shown, "a[2Jb.flac");
        assert!(files(&of(&"x".repeat(MAX_PATH + 1))).is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn a_path_starts_at_the_folder_of_the_file() {
        let base = Path::new("/home/me/lists");
        assert_eq!(from_folder(base, "../Music/./a.flac"), Path::new("/home/me/Music/a.flac"));
        assert_eq!(from_folder(base, "/m/a.flac"), Path::new("/m/a.flac"));
        assert_eq!(from_folder(base, "../../../../../a.flac"), Path::new("/a.flac"));
    }

    #[test]
    fn a_song_is_taken_by_artist_title_and_length() {
        let said = Ask::Said("Anna Bell - Dew".into());
        let songs = [song("Anna Bell", "Dew", "Live", 300), song("Anna Bell", "Dew", "Morning Field", 63), song("ANNA BELL", "Dew!", "Best", 61), song("Anna Bell", "Dew Point", "", 61)];
        assert_eq!(best(&said, Some(61), &songs), Some(2), "the nearest length");
        assert_eq!(best(&said, None, &songs), Some(0), "without a length the first");
        assert_eq!(best(&said, Some(200), &songs), None, "another version is not the song");
        let title = Ask::Said("Dew".into());
        assert_eq!(best(&title, None, &songs), None, "a title alone is too little");
        assert_eq!(best(&title, Some(62), &songs), None, "also when the length fits");
        assert_eq!(best(&title, Some(62), &[song("", "Dew", "", 62)]), None, "also for a song without an artist");
        assert_eq!(best(&Ask::Said("???".into()), None, &[song("", "!!!", "", 0)]), None);
    }

    #[test]
    fn a_file_name_and_its_folder_name_a_song() {
        let entry = read(b"E:\\Music\\Anna Bell\\Morning Field\\01 Dew.mp3").unwrap().entries.remove(0);
        let asks = asks(&entry);
        assert_eq!(asks, [named("Dew", "Anna Bell", &["01"]), named("Dew", "Morning Field", &["01"])]);
        let songs = [song("Someone", "Dew", "Else", 60), song("Anna Bell", "Dew", "Morning Field", 60)];
        assert_eq!(best(&asks[0], None, &songs), Some(1));
        assert_eq!(best(&asks[1], None, &songs), Some(1));
        assert_eq!(best(&asks[1], None, &songs[..1]), None);
        for (stem, title) in [("01 Dew", "Dew"), ("1-03. Dew", "Dew"), ("02 - Dew", "Dew"), ("1979", "1979"), ("1979 ", "1979"), ("99problems", "99problems"), ("50-50", "50-50")] {
            assert_eq!(numbered(stem).1, title);
        }
    }

    /// The song of `songs` that the first question with an answer finds, as the import asks them.
    fn found<'a>(list: &str, songs: &'a [Song]) -> Option<&'a Song> {
        let entry = read(list.as_bytes()).unwrap().entries.remove(0);
        asks(&entry).iter().find_map(|ask| best(ask, entry.seconds, songs)).map(|at| &songs[at])
    }

    #[test]
    fn a_title_without_an_artist_needs_the_folder_to_name_the_artist_or_the_record() {
        let list = "#EXTINF:60,Intro\nAnna Bell/Morning Field/01 Intro.mp3";
        let (other, right) = (song("Someone", "Intro", "Else", 58), song("Anna Bell", "Intro", "Morning Field", 63));
        for songs in [[other.clone(), right.clone()], [right.clone(), other.clone()]] {
            assert_eq!(found(list, &songs), Some(&right));
        }
        assert_eq!(found(list, &[other]), None, "another artist's song is not the one");
        // The name of the file says nothing: the title of the line and the folder do.
        assert_eq!(found("#EXTINF:60,Intro\nAnna Bell/Morning Field/track07.mp3", std::slice::from_ref(&right)), Some(&right));
        assert_eq!(found("#EXTINF:60,Intro\ntrack07.mp3", &[right]), None);
    }

    #[test]
    fn a_number_that_tells_two_songs_apart_is_not_left_out() {
        let of = |title: &str| song("Anna Bell", title, "Sonata", 0);
        let (first, second, third) = (of("1. Allegro"), of("2. Adagio"), of("3. Allegro"));
        for songs in [[first.clone(), second.clone(), third.clone()], [third.clone(), second.clone(), first.clone()]] {
            assert_eq!(found("Anna Bell/Sonata/03 3. Allegro.flac", &songs), Some(&third));
            assert_eq!(found("Anna Bell/Sonata/01 1. Allegro.flac", &songs), Some(&first));
            assert_eq!(found("Anna Bell/Sonata/3. Allegro.flac", &songs), Some(&third));
            assert_eq!(found("Anna Bell/Sonata/Allegro.flac", &songs), None, "either may be meant");
            assert_eq!(found("Anna Bell/Sonata/05 Allegro.flac", &songs), None);
            assert_eq!(found("Anna Bell/Sonata/02 Adagio.flac", &songs), Some(&second), "the only one that fits");
        }
        assert_eq!(found("Anna Bell/Sonata/03 3. Allegro.flac", &[first]), None, "the file names another number");
        assert_eq!(found("Anna Bell/Sonata/03 3. Allegro.flac", &[of("33. Allegro")]), None);
        let (plain, ninth) = (of("Symphony"), of("9 Symphony"));
        for songs in [[plain.clone(), ninth.clone()], [ninth.clone(), plain.clone()]] {
            assert_eq!(found("Anna Bell/Sonata/01 Symphony.flac", &songs), Some(&plain));
            assert_eq!(found("Anna Bell/Sonata/9 Symphony.flac", &songs), Some(&plain), "the exact title first");
            assert_eq!(found("Anna Bell/Sonata/04 9 Symphony.flac", &songs), Some(&ninth));
        }
        let balloons = song("Nena", "99 Luftballons", "", 0);
        for file in ["Nena/99 Luftballons.mp3", "Nena/05 99 Luftballons.mp3", "Nena/Luftballons.mp3"] {
            assert_eq!(found(file, std::slice::from_ref(&balloons)), Some(&balloons), "{file}");
        }
    }

    #[test]
    fn a_new_playlist_never_takes_the_name_of_another() {
        assert_eq!(list_name("", "mix").as_deref(), Some("mix"));
        assert_eq!(list_name("Late\u{1b} night", "mix").as_deref(), Some("Late night"));
        assert_eq!(list_name(" ", "\u{200B}"), None);
        let taken = ["Mix".to_string(), "Mix (2)".to_string()];
        assert_eq!(free_name("Mix", &taken), "Mix (3)");
        assert_eq!(free_name("Other", &taken), "Other");
        let long = "x".repeat(MAX_NAME);
        assert!(clean(&free_name(&long, std::slice::from_ref(&long))).is_ok());
    }

    #[test]
    fn an_export_never_ends_like_a_song() {
        for (typed, file) in [("mix", "mix.m3u8"), ("mix.M3U", "mix.M3U"), ("mix.xspf", "mix.xspf"), ("song.flac", "song.flac.m3u8"), ("vol. 2", "vol. 2.m3u8")] {
            assert_eq!(export_file(typed.into()), Path::new(file));
        }
    }
}
