//! `chiltuipa --play WORDS` and `:play WORDS`: words to music that plays without end.
//!
//! The words are matched against the library (genre first, then artist, album, title, see
//! `chilpa_chiltuipa_playlists::words`), saved as one of Chilpa's own smart playlists (the same words use the same
//! one) and played from a deck: every song once in a mixed order, then a new order, a refill from the
//! rules whenever the queue runs short. Chilpa's blacklist counts because its rules run through the
//! facade. Exactly one song, album or artist is a seed for Song Swarm; several meanings are asked
//! (one line, keys); nothing that fits starts nothing.
//!
//! Invariants: nothing is written but the one smart playlist of the words (marked in its description,
//! never an unmarked one of the same name); no setting of Chilpa is changed; the endless play ends when
//! another song than ours plays or playback stops; a refill never asks the library (the deck holds the
//! answer of the rules and is read again only when the library changed).

use super::App;
use chilpa_api::{Chilpa, Reader};
use chilpa_chiltuipa_playlists::words::{
    extract_period, find_genre, genre_words_rules, has_words, key, name_has_words, name_is,
    nearest_genres, rest, split, theme_rules, theme_rules_with_period, words_rules, GenreHit,
};
use chilpa_chiltuipa_playlists::{plain, Deck};
use crossterm::event::{KeyCode, KeyEvent};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use unicode_width::UnicodeWidthStr;

/// How the smart playlist of the words is marked, so that only ours is ever changed.
const MARK: &str = "Made by chiltuipa --play";
/// A playlist with fewer songs than this repeats soon, and the line says so.
const FEW: usize = 20;
/// Fewer songs than this (of the words, no playlist) are played once, and a Song Swarm from one of them goes on: a
/// round of fewer than fifteen songs is under an hour, and the same hour again is not a theme any more, while from
/// fifteen on the words are wide enough to be heard again for a while.
const SWARM_BELOW: usize = 15;
/// A Song Swarm list asked at a time, and how many of the last songs it does not repeat while others fit: more than
/// anybody hears in a week.
const SWARM_LEN: usize = 25;
const RECENT: usize = 3_000;
/// The line fits the bottom line of an 80 column window.
const LINE: usize = 80;
/// Songs given to the player at the start; the queue length below which more are given, and how many at a
/// time: the player reads each file it is given, so a few a tick keep one tick short on a slow disk.
const BATCH: usize = 25;
const LOW: usize = 10;
const REFILL: usize = 1;
/// The most that are offered when several things are meant.
const OFFERED: usize = 4;
const NEAREST: usize = 3;

mod leave;

/// One song, one album or one artist that is the seed of a Song Swarm.
#[derive(Clone, Debug, PartialEq)]
pub enum Seed {
    Song(i64),
    Album(i64),
    Artist(String),
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub seed: Seed,
    pub name: String,
    pub by: String,
}

/// What the words came to.
pub enum Outcome {
    Theme(Box<Theme>),
    /// `name` is the song, album or artist, `by` the artist of a song.
    Seed { seed: Seed, name: String, by: String },
    Ask(Vec<Choice>),
    /// Nothing fits: what to say; nothing starts.
    Nothing(String),
}

/// A theme that plays: the smart playlist, the deck and what was given to the queue.
pub struct Theme {
    /// Where the songs are read from: the smart playlist of the words and the playlists named by them.
    sources: Vec<Source>,
    /// The smart playlist of the words, which the queue is said to come from; none for playlists alone.
    origin: Option<i64>,
    /// Playlists are part of it: they are read again at each round, as nothing tells when one changed.
    lists: bool,
    line: String,
    deck: Deck,
    given: HashSet<String>,
    started: bool,
    started_at: Option<std::time::Instant>,
    stale: bool,
    /// The rules match more songs than were read.
    large: bool,
    /// The songs that play first, in order, when a Song Swarm follows them.
    first: Option<Vec<String>>,
    /// A Song Swarm that goes on without end, from one song.
    swarm: Option<Swarm>,
    /// The artist and title of the songs read, by path.
    credits: HashMap<String, (String, String)>,
}

/// A Song Swarm that plays without end: lists of 25 from one song, each another variation, and no song again while others fit.
struct Swarm {
    seed: i64,
    variation: u64,
    /// Nothing of it plays yet: its first list starts the player.
    fresh: bool,
    recent: VecDeque<String>,
    /// Lists in a row that had nothing new.
    empty: u8,
    /// Lists in a row of which every song was left out (blocked): a few of them end the endless play.
    blocked: u8,
}

/// Lists in a row that are all blocked, after which an endless Song Swarm stops and says so.
const BLOCKED_LISTS: u8 = 3;

impl Theme {
    /// A Song Swarm and nothing before it: its first list starts the player.
    fn swarm_only(seed: i64, line: String) -> Theme {
        Theme {
            sources: Vec::new(),
            origin: None,
            lists: false,
            line,
            deck: Deck::new(1, Vec::new()),
            given: HashSet::new(),
            started: false,
            started_at: None,
            stale: false,
            large: false,
            first: None,
            swarm: Some(Swarm { seed, variation: super::mix_recent::fresh_seed(), fresh: true, recent: VecDeque::new(), empty: 0, blocked: 0 }),
            credits: HashMap::new(),
        }
    }

    /// The one line that says what was understood and how much there is.
    pub fn line(&self) -> &str {
        &self.line
    }
}

/// What `:play` keeps between ticks.
#[derive(Default)]
pub struct PlayWords {
    theme: Option<Theme>,
    asking: Option<Vec<Choice>>,
    /// Songs given to the queue by Song Swarm lists, counted (the deck-given set cannot count a song that comes again).
    sent: usize,
    /// A window that came back looked at what was left for it (once).
    looked: bool,
    /// Lists the endless Song Swarm drew, counted (a test watches that a swarm with nothing to play does not draw for ever).
    draws: u32,
    /// When the listener last cancelled a `:play` question, so a looping refill does not overwrite the reply right away.
    cancelled_at: Option<std::time::Instant>,
}

fn time(api: &Chilpa, ms: u64) -> String {
    let minutes = (ms / 60_000) as i64;
    if minutes >= 60 {
        api.tf("{} h {} min", "{} h {} min", minutes, &[&(minutes / 60).to_string(), &(minutes % 60).to_string()])
    } else {
        api.tf("{} min", "{} min", minutes.max(1), &[&minutes.max(1).to_string()])
    }
}

fn matched(reader: &Reader, rules: &str) -> Result<usize, String> {
    let said: Value = serde_json::from_str(&reader.smart_list_preview(rules)).unwrap_or_default();
    match said["error"].as_str().filter(|e| !e.is_empty()) {
        Some(error) => Err(error.to_string()),
        None => Ok(said["matched"].as_u64().unwrap_or(0) as usize),
    }
}

/// The smart playlist of these words: made, or the one made before by the same words.
fn keep(api: &mut Chilpa, name: &str, rules: &str) -> Result<i64, String> {
    let lists: Vec<Value> = serde_json::from_str(&api.smart_lists_json()).unwrap_or_default();
    let mine = lists.iter().find(|l| l["name"] == name && l["description"] == MARK).and_then(|l| l["id"].as_i64());
    let said: Value = serde_json::from_str(&api.save_smart_list(mine.unwrap_or(0), name, MARK, rules)).unwrap_or_default();
    match said["id"].as_i64().filter(|id| *id > 0) {
        Some(id) => Ok(id),
        None => Err(said["error"].as_str().unwrap_or_default().to_string()),
    }
}

/// Where a theme's songs are read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// A playlist of the library, of a server or of a plugin.
    Plain(i64),
    /// A smart playlist.
    Smart(i64),
}

/// The playlists the words name: those whose name is the words, and those whose name holds all of them.
#[derive(Default)]
struct Named {
    exact: Vec<(Source, String)>,
    holding: Vec<(Source, String)>,
}

/// Looks at the names of the playlists (Chilpa's own, imported ones, a server's) and of the smart playlists,
/// except the ones this program made for earlier words: those are no list of the listener's and must not
/// find themselves. Nothing is changed. An empty playlist is no theme.
fn named_playlists(api: &mut Chilpa, words: &[String]) -> Named {
    let mut all: Vec<(Source, String)> = api.cached_playlists().into_iter().filter(|p| p.track_count > 0).map(|p| (Source::Plain(p.id), p.name)).collect();
    let smart: Vec<Value> = serde_json::from_str(&api.smart_lists_json()).unwrap_or_default();
    all.extend(smart.iter().filter(|l| l["description"] != MARK).filter_map(|l| Some((Source::Smart(l["id"].as_i64()?), l["name"].as_str()?.to_string()))));
    let mut named = Named::default();
    for (source, name) in all {
        if name_is(&name, words) {
            named.exact.push((source, name));
        } else if name_has_words(&name, words) {
            named.holding.push((source, name));
        }
    }
    named
}

fn lists_label(api: &Chilpa, lists: &[(Source, String)]) -> String {
    match lists {
        [(_, name)] => api.tf("Playlist \"{}\"", "Playlist \"{}\"", 1, &[&plain(name, 40)]),
        _ => api.tf("{} playlist", "{} playlists", lists.len() as i64, &[&lists.len().to_string()]),
    }
}

/// What the songs of the sources came to.
struct Pool {
    songs: Vec<String>,
    ms: u64,
    /// How many songs there are in all, also those not read.
    all: usize,
    /// The id and the title of each song read.
    known: HashMap<String, (i64, String)>,
    /// The artist and title of each, by path, for the ban.
    credits: HashMap<String, (String, String)>,
}

/// The songs of the sources now that can play (each once, in the order of the sources), how long they are
/// together, and how many songs there are in all: Chilpa gives out at most 5,000 of a smart playlist, picked
/// at random (the order of our rules).
fn pool(api: &mut Chilpa, reader: &Reader, sources: &[Source]) -> Pool {
    let (mut songs, mut ms, mut unread) = (Vec::new(), 0u64, 0usize);
    let mut known = HashMap::new();
    let mut credits = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    for source in sources {
        let (rows, matched) = match source {
            Source::Smart(id) => {
                let (page, rows) = reader.smart_list_page(*id);
                let matched = serde_json::from_str::<Value>(&page).ok().and_then(|p| p["matched"].as_u64()).unwrap_or(0) as usize;
                (rows, matched)
            }
            Source::Plain(id) => {
                let rows = if *id < 0 { api.album_track_rows(*id) } else { api.playlist_rows(*id) };
                let all = rows.len();
                (rows, all)
            }
        };
        unread += matched.saturating_sub(rows.len());
        for row in rows.into_iter().filter(|row| row.available) {
            if seen.insert(row.path.clone()) {
                ms += row.duration_ms;
                credits.insert(row.path.clone(), (row.artist.clone(), row.title.clone()));
                known.insert(row.path.clone(), (row.id, row.title));
                songs.push(row.path);
            }
        }
    }
    let all = songs.len() + unread;
    Pool { songs, ms, all, known, credits }
}

fn seed_for(typed: &str) -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    now ^ typed.len() as u64
}

/// A line of at most 80 columns: `build` is given the name and a second name (a song's title), both cut so that the whole
/// fits. The names are shortened, never the end of the sentence; the first name goes first.
fn fit(name: &str, other: &str, build: impl Fn(&str, &str) -> String) -> String {
    let (mut a, mut b) = (name.chars().count().min(200), other.chars().count().min(200));
    loop {
        let line = build(&plain(name, a), &plain(other, b));
        if line.width() <= LINE || (a <= 3 && b <= 3) {
            return line;
        }
        // The longer of the two gives way first, the name when they are as long.
        if a >= b && a > 3 || b <= 3 {
            a -= 1;
        } else {
            b -= 1;
        }
    }
}

/// What a theme is made of.
struct Made<'a> {
    typed: &'a str,
    /// What the words are called in the line, for example `Hip-Hop + "christmas"`.
    label: &'a str,
    rules: Option<&'a str>,
    lists: &'a [(Source, String)],
    /// The words alone were taken because no song has the genre named here and the words: the genre.
    alone_of: Option<&'a str>,
}

/// A theme made of the rules (kept as one smart playlist) and of the playlists the words name: read and
/// ready to play, or why nothing fits. Songs both have are there once. Without rules that match, the
/// playlists alone are the theme. Fewer than `SWARM_BELOW` songs of the words are played once and a Song
/// Swarm from one of them goes on.
fn theme_from(api: &mut Chilpa, reader: &Reader, made: Made) -> Outcome {
    let Made { typed, label, rules, lists, alone_of } = made;
    let mut sources: Vec<Source> = lists.iter().map(|(source, _)| *source).collect();
    let mut origin = None;
    let mut shown = lists_label(api, lists);
    if let Some(rules) = rules {
        let count = match matched(reader, rules) {
            Ok(n) => n,
            Err(why) => return Outcome::Nothing(why),
        };
        if count == 0 && lists.is_empty() {
            return Outcome::Nothing(api.tf("Nothing fits {}: no song has all of it", "Nothing fits {}: no song has all of it", 1, &[&plain(label, 60)]));
        }
        if count > 0 {
            let words = split(typed).join(" ").to_lowercase();
            let name = if alone_of.is_some() { format!("Play: {words} (words alone)") } else { format!("Play: {words}") };
            let id = match keep(api, &plain(&name, 120), rules) {
                Ok(id) => id,
                Err(why) => return Outcome::Nothing(api.tf("The words could not be kept as a smart playlist: {}", "The words could not be kept as a smart playlist: {}", 1, &[&why])),
            };
            sources.insert(0, Source::Smart(id));
            origin = Some(id);
            let n = lists.len() as i64;
            shown = if lists.is_empty() { label.to_string() } else { api.tf("{} + {} playlist", "{} + {} playlists", n, &[label, &n.to_string()]) };
        }
    }
    let Pool { songs, ms, all, known, credits } = pool(api, reader, &sources);
    if songs.is_empty() {
        return Outcome::Nothing(api.tf("Nothing fits {}: no song can play", "Nothing fits {}: no song can play", 1, &[&plain(&shown, 60)]));
    }
    let songs_read = songs.len();
    let with_lists = !lists.is_empty();
    let n = all as i64;
    // Few songs and no playlist: they play once, in a mixed order, and a Song Swarm from the last of them goes on.
    let mut deck = Deck::new(seed_for(typed), songs);
    let few = !with_lists && all == songs_read && songs_read < SWARM_BELOW;
    let first = few.then(|| deck.take(songs_read));
    let seed = first.as_ref().and_then(|order| order.last()).and_then(|path| known.get(path)).cloned();
    // The second name of the line: the song the swarm starts from, and in the line of the words alone the genre.
    let title = match alone_of {
        Some(genre) => plain(genre, 20),
        None => seed.as_ref().map(|(_, title)| title.clone()).unwrap_or_default(),
    };
    let count = n.to_string();
    let line = fit(&shown, &title, |name, song| match (alone_of, seed.is_some()) {
        (Some(_), true) => api.tf("Nothing is both {} and {}. Playing it: {} song, then a Song Swarm", "Nothing is both {} and {}. Playing it: {} songs, then a Song Swarm", n, &[song, name, &count]),
        (Some(_), false) => api.tf("Nothing is both {} and {}. Playing {}: {} song", "Nothing is both {} and {}. Playing {}: {} songs", n, &[song, name, name, &count]),
        (None, true) => api.tf("{}: {} song, then a Song Swarm from \"{}\"", "{}: {} songs, then a Song Swarm from \"{}\"", n, &[name, &count, song]),
        // More than Chilpa gives out at once: the length of the whole is not known, only of what was read.
        (None, false) if all > songs_read => api.tf("{}: {} song, without end", "{}: {} songs, without end", n, &[name, &count]),
        // A playlist theme says its count, as the playlist does; the length of the whole is of no use to say.
        (None, false) if with_lists && songs_read < FEW => api.tf("{}: {} song. They repeat soon", "{}: {} songs. They repeat soon", n, &[name, &count]),
        (None, false) if with_lists => api.tf("{}: {} song", "{}: {} songs", n, &[name, &count]),
        (None, false) => api.tf("{}: {} song, {}, without end", "{}: {} songs, {}, without end", n, &[name, &count, &time(api, ms)]),
    });
    Outcome::Theme(Box::new(Theme {
        sources,
        origin,
        lists: with_lists,
        line,
        deck,
        given: HashSet::new(),
        started: false,
        started_at: None,
        stale: false,
        large: all > songs_read,
        first,
        swarm: seed.map(|(id, _)| Swarm { seed: id, variation: super::mix_recent::fresh_seed(), fresh: false, recent: VecDeque::new(), empty: 0, blocked: 0 }),
        credits,
    }))
}

/// Finds a genre directly in `genres`, or via Chilpa's genre aliases (`alt rock` -> `Alternative Rock`).
fn find_genre_or_alias(words: &[String], genres: &[String], reader: &Reader) -> Option<GenreHit> {
    if let Some(hit) = find_genre(words, genres) {
        return Some(hit);
    }
    if words.is_empty() || genres.is_empty() {
        return None;
    }
    let known: HashSet<&str> = genres.iter().map(String::as_str).collect();
    for len in (1..=words.len().min(3)).rev() {
        for from in 0..=words.len() - len {
            let phrase = words[from..from + len].join(" ");
            if phrase.contains(['"', '\\']) || phrase.chars().any(char::is_control) {
                continue;
            }
            let doc: Value = serde_json::from_str(&reader.smart_list_from_query(&format!("genre:\"{phrase}\""))).unwrap_or_default();
            let values = doc["definition"]["root"]["rules"]
                .as_array()
                .and_then(|rules| rules.first())
                .and_then(|rule| rule["value"]["value"].as_array());
            let Some(values) = values else { continue };
            let mut names: Vec<String> = Vec::new();
            for v in values {
                if let Some(name) = v.as_str().filter(|n| known.contains(n) && !chilpa_chiltuipa_playlists::words::is_genre_typo(&phrase, n)) {
                    if !names.iter().any(|existing| existing == name) {
                        names.push(name.to_string());
                    }
                }
            }
            if !names.is_empty() {
                return Some(GenreHit { names, from, to: from + len });
            }
        }
    }
    None
}

/// What the words mean. Reads the library; writes only the smart playlist of a theme.
///
/// The order of meanings, simply: a playlist whose name is the words wins and plays alone (the listener
/// named it, nothing is more exact). Otherwise a decade/year, a genre (with the rest of the words), a kind
/// found in the titles and albums, or the playlists whose names hold all the words make one theme together,
/// each song once. When a genre and words are both in the library and no song has both, the words alone
/// play, never the whole genre: they are what was asked for, the genre only a class. One artist, album or
/// song is a Song Swarm, and is asked about when it is not clear.
pub fn understand(api: &mut Chilpa, typed: &str) -> Outcome {
    let words = split(typed);
    if words.is_empty() {
        return Outcome::Nothing(api.t("Say what to play, for example :play hip hop christmas"));
    }
    let genres: Vec<String> = api.genres(usize::MAX).into_iter().map(|(name, _)| name).collect();
    let Some(reader) = api.reader() else { return Outcome::Nothing(api.t("The library cannot be read")) };
    let text = words.join(" ");
    let named = named_playlists(api, &words);
    if !named.exact.is_empty() {
        return theme_from(api, &reader, Made { typed, label: "", rules: None, lists: &named.exact, alone_of: None });
    }
    let lists = named.holding;
    if let Some((period, rest_words)) = extract_period(&words) {
        let range = Some((period.from, period.to));
        if rest_words.is_empty() {
            let rules = theme_rules_with_period(&[], "", range);
            if period.is_decade || matched(&reader, &rules).is_ok_and(|n| n > 0) {
                return theme_from(api, &reader, Made { typed, label: &period.label, rules: Some(&rules), lists: &lists, alone_of: None });
            }
        } else if let Some(hit) = find_genre_or_alias(&rest_words, &genres, &reader) {
            let left = rest(&rest_words, Some(&hit));
            let label = if left.is_empty() {
                format!("{} ({})", hit.names[0], period.label)
            } else {
                format!("{} + \"{left}\" ({})", hit.names[0], period.label)
            };
            let rules = theme_rules_with_period(&hit.names, &left, range);
            if matched(&reader, &rules).is_ok_and(|n| n > 0) || !lists.is_empty() {
                return theme_from(api, &reader, Made { typed, label: &label, rules: Some(&rules), lists: &lists, alone_of: None });
            }
        } else {
            let rem_text = rest_words.join(" ");
            let label = format!("\"{rem_text}\" ({})", period.label);
            let rules = theme_rules_with_period(&[], &rem_text, range);
            if matched(&reader, &rules).is_ok_and(|n| n > 0) || !lists.is_empty() {
                return theme_from(api, &reader, Made { typed, label: &label, rules: Some(&rules), lists: &lists, alone_of: None });
            }
        }
    }
    if let Some(hit) = find_genre_or_alias(&words, &genres, &reader) {
        let left = rest(&words, Some(&hit));
        let label = if left.is_empty() { hit.names[0].clone() } else { format!("{} + \"{left}\"", hit.names[0]) };
        let outcome = theme_from(api, &reader, Made { typed, label: &label, rules: Some(&theme_rules(&hit.names, &left)), lists: &lists, alone_of: None });
        if matches!(outcome, Outcome::Nothing(_)) && lists.is_empty() && !left.is_empty() {
            // The genre is there and the words are there, and no song has both: the words alone, never the whole genre.
            let alone = format!("\"{left}\"");
            if matched(&reader, &theme_rules(&hit.names, "")).is_ok_and(|n| n > 0) && matched(&reader, &theme_rules(&[], &left)).is_ok_and(|n| n > 0) {
                return theme_from(api, &reader, Made { typed, label: &alone, rules: Some(&theme_rules(&[], &left)), lists: &lists, alone_of: Some(&hit.names[0]) });
            }
        }
        return outcome;
    }
    let found = reader.find(&text, 8);
    if let Some(artist) = found.artists.iter().find(|a| key(&a.name) == key(&text)) {
        return Outcome::Seed { seed: Seed::Artist(artist.name.clone()), name: plain(&artist.name, 60), by: String::new() };
    }
    let quoted = format!("\"{text}\"");
    if matched(&reader, &genre_words_rules(&text)).is_ok_and(|n| n > 0) {
        return theme_from(api, &reader, Made { typed, label: &quoted, rules: Some(&theme_rules(&[], &text)), lists: &lists, alone_of: None });
    }
    // Words that stand in the names of many albums or songs are a kind of music: all of them play.
    let titled = matched(&reader, &words_rules("title", &text)).unwrap_or(0);
    if found.albums.len() >= 2 || titled >= 2 {
        return theme_from(api, &reader, Made { typed, label: &quoted, rules: Some(&theme_rules(&[], &text)), lists: &lists, alone_of: None });
    }
    if !lists.is_empty() {
        return theme_from(api, &reader, Made { typed, label: "", rules: None, lists: &lists, alone_of: None });
    }
    let mut options: Vec<Choice> = Vec::new();
    for artist in found.artists.iter().take(2) {
        options.push(Choice { label: api.tf("artist {}", "artist {}", 1, &[&plain(&artist.name, 24)]), seed: Seed::Artist(artist.name.clone()), name: plain(&artist.name, 60), by: String::new() });
    }
    for album in found.albums.iter().take(1) {
        options.push(Choice { label: api.tf("album {}", "album {}", 1, &[&plain(&album.title, 24)]), seed: Seed::Album(album.id), name: plain(&album.title, 60), by: String::new() });
    }
    if let Some(song) = found.tracks.iter().find(|t| titled == 1 && has_words(&t.title, &words)) {
        options.push(Choice { label: api.tf("song {}", "song {}", 1, &[&plain(&song.title, 24)]), seed: Seed::Song(song.id), name: plain(&song.title, 60), by: plain(&song.artist, 40) });
    }
    options.truncate(OFFERED);
    match options.len() {
        0 => {
            let near = nearest_genres(&text, &genres, NEAREST);
            let said = api.tf("Nothing fits \"{}\"", "Nothing fits \"{}\"", 1, &[&plain(&text, 40)]);
            Outcome::Nothing(if near.is_empty() { said } else { format!("{said}. {} {}", api.t("Nearest genres:"), near.iter().map(|g| plain(g, 30)).collect::<Vec<_>>().join(", ")) })
        }
        1 => {
            let one = options.remove(0);
            Outcome::Seed { seed: one.seed, name: one.name, by: one.by }
        }
        _ => Outcome::Ask(options),
    }
}

/// Whether a server's lists are not known yet: it is reading them, or never has (nothing of it is in the library from an
/// earlier run). What an earlier run left in the library is used at once; the flag `syncing` may not be set yet at the
/// first look, so it is not what is waited for alone.
pub fn must_wait(servers: &[chilpa_api::ServerRow]) -> bool {
    servers.iter().any(|server| server.enabled && (server.syncing || server.tracks == 0))
}

/// A music server that is still reading its playlists is waited for, eight seconds at most, before the words are matched
/// (its playlists count as well as Chilpa's own): `say` is told once, in a line, that it waits. Nothing is waited for when
/// no server reads.
pub fn wait_for_servers(api: &mut Chilpa, say: impl Fn(&str)) {
    wait_for_servers_on(api, None, say);
}

/// Like [`wait_for_servers`], overlaying runtime sync states from a running player when attached.
pub fn wait_for_servers_on(api: &mut Chilpa, remote: Option<&crate::player::RemotePlayer>, say: impl Fn(&str)) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
    let mut said = false;
    loop {
        let mut servers = api.servers();
        if let Some(player) = remote {
            super::servers::overlay_server_states(&mut servers, &player.model().servers);
        }
        if !must_wait(&servers) || std::time::Instant::now() >= until {
            break;
        }
        if !said {
            said = true;
            say(&api.t("Waiting for the music server's playlists…"));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// What `--swarm WORDS` and `:swarm WORDS` start from: the one song, album or artist the words name, else the best
/// matching song (the title and the artist typed together, in any order, count). No genres, no playlists. Reads the library;
/// writes nothing.
pub fn understand_swarm(api: &mut Chilpa, typed: &str) -> Outcome {
    let words = split(typed);
    if words.is_empty() {
        return Outcome::Nothing(api.t("Say what to start from, for example :swarm ball and biscuit"));
    }
    let Some(reader) = api.reader() else { return Outcome::Nothing(api.t("The library cannot be read")) };
    let text = words.join(" ");
    let mut found = reader.find(&text, 30);
    // Title and artist typed together are in no one field: each longer word finds songs too.
    for word in words.iter().filter(|w| w.chars().count() >= 3) {
        for track in reader.find(word, 30).tracks {
            if !found.tracks.iter().any(|t| t.id == track.id) {
                found.tracks.push(track);
            }
        }
    }
    let artists: Vec<_> = found.artists.iter().filter(|a| key(&a.name) == key(&text)).collect();
    let albums: Vec<_> = found.albums.iter().filter(|a| key(&a.title) == key(&text)).collect();
    let songs: Vec<_> = found.tracks.iter().filter(|t| key(&t.title) == key(&text)).collect();
    let song = |t: &chilpa_api::TrackRow| Outcome::Seed { seed: Seed::Song(t.id), name: plain(&t.title, 60), by: plain(&t.artist, 40) };
    if artists.len() + albums.len() + songs.len() == 1 {
        if let Some(a) = artists.first() {
            return Outcome::Seed { seed: Seed::Artist(a.name.clone()), name: plain(&a.name, 60), by: String::new() };
        }
        if let Some(a) = albums.first() {
            return Outcome::Seed { seed: Seed::Album(a.id), name: plain(&a.title, 60), by: String::new() };
        }
        if let Some(t) = songs.first() {
            return song(t);
        }
    }
    // The best song: every word in the title or the artist; the title that is the most of the words, then the most played.
    let best = found
        .tracks
        .iter()
        .filter(|t| has_words(&format!("{} {}", t.title, t.artist), &words))
        .max_by_key(|t| (words.iter().filter(|w| has_words(&t.title, std::slice::from_ref(*w))).count(), key(&t.title) == key(&text), t.plays, std::cmp::Reverse(t.title.len())));
    if let Some(t) = best {
        return song(t);
    }
    if let Some(a) = artists.first() {
        return Outcome::Seed { seed: Seed::Artist(a.name.clone()), name: plain(&a.name, 60), by: String::new() };
    }
    if let Some(a) = albums.first() {
        return Outcome::Seed { seed: Seed::Album(a.id), name: plain(&a.title, 60), by: String::new() };
    }
    Outcome::Nothing(api.tf("Nothing fits \"{}\"", "Nothing fits \"{}\"", 1, &[&plain(&text, 40)]))
}

impl PlayWords {
    /// A question about the words waits for a key.
    pub(super) fn asking_words(&self) -> bool {
        self.asking.is_some()
    }
}

impl App {
    /// `:play WORDS`.
    pub(super) fn play_command(&mut self, rest: &str) -> Result<(), String> {
        match understand(&mut self.api, rest.trim()) {
            Outcome::Nothing(why) => Err(why),
            outcome => {
                self.play_begin(outcome);
                Ok(())
            }
        }
    }

    /// `:swarm WORDS`: a Song Swarm from what the words name.
    pub fn swarm_words(&mut self, words: &str) -> Result<(), String> {
        match understand_swarm(&mut self.api, words.trim()) {
            Outcome::Nothing(why) => Err(why),
            outcome => {
                self.play_begin(outcome);
                Ok(())
            }
        }
    }

    pub fn swarm_fresh(&self) -> bool {
        self.play.theme.as_ref().is_some_and(|t| t.swarm.as_ref().is_some_and(|s| s.fresh))
    }

    pub fn swarm_seed(&mut self, id: i64, title: &str, artist: &str) {
        self.play_begin(Outcome::Seed {
            seed: Seed::Song(id),
            name: plain(title, 60),
            by: plain(artist, 40),
        });
    }

    /// Starts what the words came to. A player that plays takes the new list over.
    pub fn play_begin(&mut self, outcome: Outcome) {
        self.play.asking = None;
        self.play.cancelled_at = None;
        match outcome {
            Outcome::Nothing(why) => self.notice = why,
            Outcome::Ask(options) => {
                let list: Vec<String> = options.iter().enumerate().map(|(i, c)| format!("{} {}", i + 1, c.label)).collect();
                self.notice = format!("{} {} · Esc {}", self.api.t("Which one?"), list.join(" · "), self.api.t("cancels"));
                self.play.asking = Some(options);
            }
            Outcome::Seed { seed, name, by } => {
                let found = match &seed {
                    Seed::Song(id) => Some(*id),
                    Seed::Album(id) => self.editions_of(*id).into_iter().flat_map(|(_, _, rows)| rows).map(|row| row.id).find(|id| *id > 0),
                    Seed::Artist(name) => {
                        let albums: Vec<i64> = self.api.artist_albums(name).iter().map(|a| a.id).collect();
                        albums.into_iter().flat_map(|id| self.editions_of(id)).flat_map(|(_, _, rows)| rows).map(|row| row.id).find(|id| *id > 0)
                    }
                };
                self.play.theme = None;
                match found {
                    Some(id) => {
                        let line = fit(&name, &by, |name, by| match &seed {
                            Seed::Song(_) if by.is_empty() => self.api.tf("Song Swarm from the song \"{}\"", "Song Swarm from the song \"{}\"", 1, &[name]),
                            Seed::Song(_) => self.api.tf("Song Swarm from the song \"{}\" by {}", "Song Swarm from the song \"{}\" by {}", 1, &[name, by]),
                            Seed::Album(_) => self.api.tf("Song Swarm from the album \"{}\"", "Song Swarm from the album \"{}\"", 1, &[name]),
                            Seed::Artist(_) => self.api.tf("Song Swarm from the artist {}", "Song Swarm from the artist {}", 1, &[name]),
                        });
                        self.notice = line.clone();
                        self.play.theme = Some(Theme::swarm_only(id, line));
                    }
                    None => self.notice = self.api.tf("Nothing can start from {}", "Nothing can start from {}", 1, &[&plain(&name, 60)]),
                }
            }
            Outcome::Theme(mut theme) => {
                let first = match theme.first.take() {
                    Some(order) => order,
                    None => theme.deck.take(BATCH),
                };
                self.ban_note(std::mem::take(&mut theme.credits));
                // The last gate: the list as it is now, before anything is sent.
                let (asked, first_sent) = (first.len(), self.sieve_paths(first.clone()));
                if asked > 0 && first_sent.is_empty() {
                    return;
                }
                match theme.origin {
                    Some(id) if !self.is_remote() => {
                        self.start_other(|app| app.api.use_smart_list(id, "play", &first_sent));
                    }
                    _ => self.start_paths(&first_sent),
                }
                if let Some(swarm) = theme.swarm.as_mut() {
                    swarm.recent.extend(first.iter().cloned());
                }
                theme.given.extend(first);
                self.notice = theme.line.clone();
                self.play.theme = Some(*theme);
            }
        }
    }

    /// The key that answers the question: a number chooses, anything else leaves it.
    pub(super) fn play_answer(&mut self, event: KeyEvent) {
        let Some(options) = self.play.asking.take() else { return };
        let chosen = match event.code {
            KeyCode::Char(c) => c.to_digit(10).and_then(|n| n.checked_sub(1)).and_then(|n| options.get(n as usize)).cloned(),
            _ => None,
        };
        let Some(choice) = chosen else {
            self.notice = self.api.t("Nothing was started");
            self.play.cancelled_at = Some(std::time::Instant::now());
            return;
        };
        let outcome = Outcome::Seed { seed: choice.seed, name: choice.name, by: choice.by };
        self.play_begin(outcome);
    }

    /// The library changed: the rules are asked again when the reading is through.
    pub(super) fn play_library_changed(&mut self) {
        if let Some(theme) = &mut self.play.theme {
            theme.stale = true;
        }
    }

    /// Keeps the queue filled from the deck, and ends the endless play when the listener went elsewhere.
    pub fn play_tick(&mut self) -> bool {
        if !self.play.looked {
            self.play_resume();
        }
        let Some(theme) = &mut self.play.theme else { return false };
        if theme.swarm.as_ref().is_some_and(|swarm| swarm.fresh) {
            self.swarm_refill();
            return false;
        }
        if !theme.started {
            theme.started = theme.given.contains(&self.now.path);
            if theme.started {
                theme.started_at = Some(std::time::Instant::now());
            }
            return false;
        }
        // Another song, or nothing left to play: the endless play is over.
        if if self.now.path.is_empty() { self.now.count == 0 } else { !theme.given.contains(&self.now.path) } {
            self.play.theme = None;
            return false;
        }
        // A theme larger than Chilpa gives out at once is read again, at random, when a round is over; so is one with
        // playlists in it (nothing tells when one changed), so that songs added to them join at the next round.
        theme.stale |= theme.deck.round_over() && (theme.large || theme.lists);
        if theme.stale && !self.api.scan_status().running {
            theme.stale = false;
            if let Some(reader) = self.api.reader() {
                let pooled = pool(&mut self.api, &reader, &theme.sources);
                self.ban.credits.extend(pooled.credits);
                let songs = pooled.songs;
                if !songs.is_empty() {
                    theme.deck.refresh(songs);
                }
            }
        }
        let low = self.now.count.saturating_sub(self.now.index + 1) < LOW;
        if low && theme.swarm.is_some() {
            self.swarm_refill();
            return false;
        }
        if low {
            let more = theme.deck.take(REFILL);
            theme.given.extend(more.iter().cloned());
            let origin = theme.origin;
            let more = self.sieve_paths(more);
            match origin {
                Some(id) if !self.is_remote() => self.api.use_smart_list(id, "queue", &more),
                _ => self.queue_paths(&more),
            }
        }
        false
    }

    /// How many lists the endless Song Swarms of this window drew so far.
    pub fn swarm_draws(&self) -> u32 {
        self.play.draws
    }

    /// Whether an endless Song Swarm plays.
    pub(super) fn swarm_plays(&self) -> bool {
        self.play.theme.as_ref().is_some_and(|t| t.swarm.is_some())
    }

    /// "Keep as playlist" of an endless Song Swarm: the last songs it gave, as they came.
    pub(super) fn swarm_keep(&mut self) -> Result<(), String> {
        let Some((seed, paths)) = self.play.theme.as_ref().and_then(|t| t.swarm.as_ref()).map(|s| (s.seed, s.recent.iter().rev().take(SWARM_LEN).rev().cloned().collect::<Vec<String>>())) else {
            return Err(self.api.t("There is no Song Swarm to save"));
        };
        let ids: Vec<i64> = paths.iter().filter_map(|path| self.playing_id(path)).filter(|id| *id > 0).collect();
        if ids.is_empty() {
            return Err(self.api.t("There is no Song Swarm to save"));
        }
        let title = self.api.track_rows(&[seed]).into_iter().flatten().next().map(|row| row.title).unwrap_or_default();
        let name = self.api.tf("Like {}", "Like {}", 1, &[&crate::reader::clean(&title)]);
        self.pick_playlist_for(ids, &name);
        Ok(())
    }

    /// The songs that the endless Song Swarm of this window gave, as paths.
    pub(super) fn swarm_given(&self) -> Vec<String> {
        self.play.theme.as_ref().and_then(|t| t.swarm.as_ref()).map(|s| s.recent.iter().cloned().collect()).unwrap_or_default()
    }

    /// The next list of the endless Song Swarm, when it is made; the first one starts the player. The songs that it gave
    /// are left out, so none comes again while others fit.
    fn swarm_refill(&mut self) {
        let Some((seed, variation)) = self.play.theme.as_ref().and_then(|t| t.swarm.as_ref()).map(|s| (s.seed, s.variation)) else { return };
        let songs = match self.swarm_songs(seed, SWARM_LEN, variation) {
            Ok(Some(songs)) => songs,
            Ok(None) => return,
            Err(why) => {
                self.play.theme = None;
                self.notice = why;
                return;
            }
        };
        self.play.draws += 1;
        let Some(theme) = &mut self.play.theme else { return };
        let Some(swarm) = &mut theme.swarm else { return };
        swarm.variation = swarm.variation.wrapping_add(1).max(1);
        let mut new: Vec<String> = songs.into_iter().map(|(path, _)| path).filter(|path| !swarm.recent.contains(path)).collect();
        if new.is_empty() {
            swarm.empty += 1;
            if swarm.empty < 2 {
                return;
            }
            // Nothing new fits: the words' own songs go round (the deck, a new order), and a Song Swarm from one song goes
            // back to the songs it played longest ago. Never silence.
            swarm.empty = 0;
            new = if theme.deck.is_empty() { swarm.recent.iter().take(SWARM_LEN).cloned().collect() } else { theme.deck.take(SWARM_LEN) };
            if new.is_empty() {
                self.play.theme = None;
                if self.play.asking.is_none() {
                    self.notice = self.api.t("The Song Swarm has no more songs that fit");
                }
                return;
            }
            for song in &new {
                if let Some(at) = swarm.recent.iter().position(|r| r == song) {
                    swarm.recent.remove(at);
                }
            }
            let keep_theme_line = self.notice == theme.line
                && theme.started_at.is_none_or(|t| t.elapsed() < std::time::Duration::from_secs(5));
            let keep_cancel = self.play.cancelled_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(5))
                && self.notice == self.api.t("Nothing was started");
            if self.play.asking.is_none() && !keep_theme_line && !keep_cancel {
                self.notice = self.api.t("No new songs fit: the songs come round again");
            }
        }
        swarm.empty = 0;
        // Cleared only when something starts: a first list that is all blocked leaves the player to the next one.
        let fresh = swarm.fresh;
        swarm.recent.extend(new.iter().cloned());
        while swarm.recent.len() > RECENT {
            swarm.recent.pop_front();
        }
        self.play.sent += new.len();
        theme.given.extend(new.iter().cloned());
        let new = self.sieve_paths(new);
        if new.is_empty() {
            // Every song of the list is blocked: a few such lists in a row end it, so that it does not draw for ever.
            let Some(swarm) = self.play.theme.as_mut().and_then(|t| t.swarm.as_mut()) else { return };
            swarm.blocked += 1;
            if swarm.blocked >= BLOCKED_LISTS {
                self.play.theme = None;
                self.notice = self.api.t("The Song Swarm has no more songs that fit");
            }
            return;
        }
        if let Some(swarm) = self.play.theme.as_mut().and_then(|t| t.swarm.as_mut()) {
            swarm.fresh = false;
            swarm.blocked = 0;
        }
        if fresh {
            self.start_paths(&new);
        } else {
            self.queue_paths(&new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_shortened_and_the_end_of_the_sentence_stays() {
        let long = "A very long name of a playlist that goes on and on and on and on and on and on and on and on";
        let line = fit(long, "Song", |name, song| format!("{name}: 12 songs, then a Song Swarm from \"{song}\""));
        assert!(line.width() <= LINE, "{line}");
        assert!(line.ends_with(": 12 songs, then a Song Swarm from \"Song\""), "{line}");
        assert!(line.contains('…'), "{line}");
        // Short names are not touched.
        assert_eq!(fit("Jazz", "Song", |n, s| format!("{n} {s}")), "Jazz Song");
        // The name that stands twice (the words alone) is cut at both places.
        let twice = fit(long, "", |n, _| format!("Nothing is both Rock and {n}. Playing {n}: 4 songs"));
        assert!(twice.width() <= LINE && twice.ends_with(": 4 songs"), "{twice}");
    }
}

#[cfg(test)]
mod wait_tests {
    use super::must_wait;
    use chilpa_api::ServerRow;

    fn server(enabled: bool, syncing: bool, tracks: usize) -> ServerRow {
        ServerRow {
            id: 1,
            provider: "subsonic".into(),
            name: "s".into(),
            product: String::new(),
            address: String::new(),
            icon: String::new(),
            reachable: true,
            enabled,
            syncing,
            tracks,
            albums: 0,
            orphans: 0,
            state: String::new(),
            unencrypted: false,
        }
    }

    #[test]
    fn a_server_is_waited_for_while_it_reads_or_before_its_lists_were_ever_known() {
        assert!(!must_wait(&[]));
        // Known from the last run: used at once, even if the flag is not set yet.
        assert!(!must_wait(&[server(true, false, 900)]));
        assert!(must_wait(&[server(true, true, 900)]));
        // Never read: the flag may not be set at the first look, the server is waited for anyway.
        assert!(must_wait(&[server(true, false, 0)]));
        assert!(!must_wait(&[server(false, true, 0)]));

        // Attached window: facade syncing is false, player ServerState reports syncing true.
        let mut rows = [server(true, false, 900)];
        crate::app::servers::overlay_server_states(
            &mut rows,
            &[chilpa_chiltuipa_remote::state::ServerState { id: 1, syncing: true, reachable: true, state: "syncing".into() }],
        );
        assert!(must_wait(&rows));
    }
}
