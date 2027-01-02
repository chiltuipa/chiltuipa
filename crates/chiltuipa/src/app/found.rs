//! The order of the search page: the best result, then a few of each kind, library and sources in the same
//! groups (`chilpa-chiltuipa-rank` decides the order; this reads what was found and lays it out).
//!
//! Invariants: the library's rows and the sources' rows are kept whole and the page is made from them again
//! each time something arrives; the row under the cursor stays the row under the cursor, on the same line of
//! the screen, whatever arrives; nothing found is dropped, a group shows five and says how many are behind.

use super::{App, Item, Page, Rows};
use chilpa_api::navigation::Screen;
use chilpa_chiltuipa_rank::{arrange_for, editions, images, Candidate, Kind, Parsed};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Rows of a group before "All songs (43)".
const SHOWN: usize = 5;

/// What the page was made from.
#[derive(Default)]
pub(super) struct View {
    /// What the library found, as rows without headings; none until it answered.
    pub library: Option<Vec<Item>>,
    /// The groups opened in place.
    pub opened: HashSet<usize>,
    /// What the sources had found when this page was last made, for when another search page asked them since.
    pub sources: Vec<Item>,
    /// The playlists whose names hold the words, read when the search began.
    pub playlists: Vec<Item>,
    /// The line taken apart, and what the order is made for: the line itself, or what it was mended to.
    pub parsed: Parsed,
    pub ranked: Parsed,
    /// Where it was asked and what was sent to the services: the words without the keywords.
    pub target: String,
    pub sent: String,
    /// 0 asked, 1 the whole line asked too (a guess), 2 the mended line asked, 3 done: never more.
    pub stage: u8,
    pub asked_at: Option<Instant>,
    pub running_seen: bool,
    /// What earlier answers of the sources held, kept when they are asked again.
    pub stash: Vec<Item>,
    /// Where the cursor and the first row stood when the page was last made: if they still do, the listener has not
    /// moved, and the page stays at its top while rows arrive (the best hit chosen).
    pub placed: Option<(usize, usize)>,
    /// The listener opened a group: from then on the row under the cursor stays under it.
    pub touched: bool,
    /// The line over the page: what was searched in place of what was typed.
    pub note: String,
    /// What the library's own words mend the line to, written by the library's reader.
    pub mended: Arc<Mutex<Option<String>>>,
    pub mend_tried: bool,
}

/// What the search pages that are gone held is freed with them: only the visits in `keep` stay.
pub(super) fn forget_closed(searched: &mut std::collections::HashMap<u64, View>, keep: impl Fn(u64) -> bool) {
    searched.retain(|visit, _| keep(*visit));
}

/// What a row is called while the page changes around it.
pub(super) fn identity(item: &Item) -> String {
    match item {
        Item::Heading(name) => format!("h:{name}"),
        Item::Artist(a) => format!("artist:{}", a.name),
        Item::Album(a) => format!("album:{}", a.id),
        Item::Track { row, .. } => format!("track:{}", row.id),
        Item::Hit { source, title, detail, .. } => format!("hit:{source}:{title}:{detail}"),
        Item::Source { row: chilpa_api::FoundRow::Remote(r), .. } => format!("source:{}:{}:{}", r.source, r.entity, r.id),
        Item::More { group, .. } => format!("more:{group}"),
        other => format!("{other:?}"),
    }
}

pub(super) fn candidate(item: &Item, library: bool) -> Option<Candidate> {
    // A source can send anything: only the first 512 characters of each text are looked at.
    let cut = |text: &str| -> String { text.chars().take(chilpa_chiltuipa_rank::LONGEST).collect() };
    let make = |kind, title: &str, by: &str, album: &str, top| Some(Candidate { kind, title: cut(title), by: cut(by), album: cut(album), top, library, ..Default::default() });
    let timed = |mut c: Candidate, ms: u64, grade: u64| { c.secs = u32::try_from(ms / 1000).unwrap_or(u32::MAX); c.grade = grade; Some(c) };
    match item {
        Item::Artist(a) => { let mut c = make(Kind::Artist, &a.name, "", "", false)?; c.weight = u32::try_from(a.album_count + a.track_count).unwrap_or(u32::MAX); Some(c) }
        Item::Album(a) => make(Kind::Album, &a.title, &a.artist, "", false),
        Item::Track { row, .. } => {
            // What the row holds of its file: how long it runs and how good it is.
            let q = &row.quality;
            let tier = match q.tier { chilpa_api::Tier::Unknown => 0, chilpa_api::Tier::Lossy => 1, chilpa_api::Tier::Lossless => 2, chilpa_api::Tier::HiRes => 3, chilpa_api::Tier::Dsd => 4 };
            timed(make(Kind::Song, &row.title, &row.artist, &row.album, false)?, row.duration_ms, chilpa_chiltuipa_rank::grade(tier, q.bits.or(row.bit_depth), q.rate_hz))
        }
        Item::Hit { title, detail, .. } => make(Kind::Song, title, detail, "", false),
        Item::Playlist { name, .. } | Item::Smart { name, .. } => make(Kind::Playlist, name, "", "", false),
        Item::Source { row: chilpa_api::FoundRow::Remote(r), title, detail, .. } => {
            let kind = match r.entity.as_str() { "artist" => Kind::Artist, "album" => Kind::Album, "playlist" => Kind::Playlist, _ => Kind::Song };
            let by = r.item.as_ref().and_then(|i| i["artist"].as_str()).unwrap_or(if kind == Kind::Album || kind == Kind::Song { detail.split(" · ").find(|p| *p != "Album").unwrap_or_default() } else { "" });
            let album = r.item.as_ref().and_then(|i| i["album"].as_str()).unwrap_or_default();
            // A service's row says its quality when it knows: {"codec": "flac", "bits": 24, "rate": 96000}.
            let said = r.item.as_ref().map(|i| &i["quality"]).filter(|q| q.is_object());
            let grade = said.map_or(0, |q| chilpa_chiltuipa_rank::grade_of_codec(q["codec"].as_str().unwrap_or_default(), q["bits"].as_u64().and_then(|b| u8::try_from(b).ok()), q["rate"].as_u64().and_then(|r| u32::try_from(r).ok())));
            timed(make(kind, title, by, album, r.item.as_ref().is_some_and(|i| i["top"] == true))?, r.duration_ms, grade)
        }
        _ => None,
    }
}

/// The rows of a service (not the library, not an own server, not a station) that fit none of the typed words are
/// left out as soon as some row fits well: a service fills up with "similar" sounds. Records of "Various
/// Artists" stay. With nothing fitting at all, everything stays.
pub(super) fn without_strangers(line: &Parsed, rows: Vec<(Item, bool)>, own: &dyn Fn(&Item) -> bool) -> Vec<(Item, bool)> {
    if !rows.iter().filter_map(|(i, l)| candidate(i, *l)).any(|c| shown_for(line, &c)) {
        return rows;
    }
    let text = line.ranked();
    rows.into_iter().filter(|(item, library)| {
        let service = !*library && !own(item) && match item {
            Item::Hit { .. } => true,
            Item::Source { row: chilpa_api::FoundRow::Remote(r), .. } => matches!(r.entity.as_str(), "track" | "song" | "album" | "artist" | "playlist"),
            _ => false,
        };
        !service || candidate(item, false).is_none_or(|c| chilpa_chiltuipa_rank::fits_any(&text, &c) || c.by.to_lowercase().contains("various"))
    }).collect()
}

/// Whether the library's song `own` is the same song as the service's `service`: the same title once what is
/// added in brackets or after " - " (remaster, live, take, mono) is dropped, or with words in front of it that are
/// the artist's own name or a possessive of it ("John L's House Rent Boogie" for "House Rent Boogie" by John Lee
/// Hooker). Words after the title ("Yesterday Once More" for "Yesterday") make another song.
fn same_song(service: &str, own: &str, artist: &[String]) -> bool {
    let core = |t: &str| { let end = [t.find('('), t.find('['), t.find(" - "), t.find(" \u{2013} ")].into_iter().flatten().min().unwrap_or(t.len()); chilpa_chiltuipa_rank::words(&t[..end]) };
    let (service, own) = (core(service), core(own));
    if service.is_empty() || own.len() < service.len() || !own.ends_with(&service) {
        return false;
    }
    let named = |w: &String| artist.iter().any(|a| a.starts_with(w.as_str()) || w.strip_suffix('s').is_some_and(|s| !s.is_empty() && a.starts_with(s)));
    own[..own.len() - service.len()].iter().all(named)
}

/// The page, from rows of the library and rows of the sources: headings in Chilpa's own words.
pub(super) fn compose(line: &Parsed, note: &str, rows: Vec<(Item, bool)>, opened: &HashSet<usize>, name: &dyn Fn(&str) -> String, all: &dyn Fn(usize, usize) -> String) -> Vec<Item> {
    let kept: Vec<(Candidate, Item)> = rows.into_iter().filter_map(|(item, library)| Some((candidate(&item, library)?, item))).collect();
    // A word for a kind was typed: what the line finds nothing of (the word "artist" in "Various Artists") is not shown.
    let kept: Vec<(Candidate, Item)> = if line.wanted().is_some() { kept.into_iter().filter(|(c, _)| line.worth(c) > 0).collect() } else { kept };
    let found: Vec<Candidate> = kept.iter().map(|(c, _)| c.clone()).collect();
    // A song whose whole title was typed but which is only there as a live or remastered recording is the best
    // result all the same, when no other row is.
    let text = line.ranked();
    let lift = !found.iter().any(|c| line.worth(c) >= 70);
    let order = arrange_for(&text, &found, |c| { let w = line.worth(c); if lift && w > 0 && c.kind == Kind::Song && chilpa_chiltuipa_rank::is_title(&text, &c.title) { w + 70 } else { w } });
    let mut order = order;
    // The best result is a service's song and the library has a song of the same artist that holds all the words
    // typed ("John L's House Rent Boogie" for "House Rent Boogie"): the library's is the best, the service's
    // stands first among the songs.
    if let Some(best) = order.best.filter(|&b| !found[b].library && found[b].kind == Kind::Song) {
        let artist = chilpa_chiltuipa_rank::words(&found[best].by);
        let own = order.groups[1].iter().position(|&i| found[i].library && chilpa_chiltuipa_rank::words(&found[i].by) == artist && line.worth(&found[i]) >= 30 && same_song(&found[best].title, &found[i].title, &artist));
        if let Some(at) = own.filter(|_| !artist.is_empty()) {
            let own = order.groups[1].remove(at);
            order.groups[1].insert(0, best);
            order.best = Some(own);
        }
    }
    let mut items = Vec::new();
    if !note.is_empty() {
        items.push(Item::Heading(note.to_string()));
    }
    if let Some(best) = order.best {
        items.push(Item::Heading(name("Top result")));
        items.push(kept[best].1.clone());
    }
    // The kind the line asked for stands first, the others follow in their usual order.
    let asked = line.wanted().map(|k| match k { Kind::Artist => 0, Kind::Song => 1, Kind::Album => 2, Kind::Playlist => 3 });
    let mut groups: Vec<(usize, &str)> = ["Artists", "Songs", "Albums", "Playlists"].into_iter().enumerate().collect();
    groups.sort_by_key(|(at, _)| Some(*at) != asked);
    for (at, label) in groups {
        let mut group = order.groups[at].clone();
        // Rows that stand in the five: the repeats of a recording (other editions, other records) wait behind "All songs".
        let mut standing: Vec<usize> = group.clone();
        if at == 1 {
            // One recording is one row: the best edition of it stands once (the order puts the best quality first),
            // the same song on eight records or in five qualities follows behind "All songs".
            let same = editions(&found);
            let mut seen: Vec<usize> = order.best.map(|b| same[b]).into_iter().collect();
            let (mut first, mut repeats, mut discs) = (Vec::new(), Vec::new(), Vec::new());
            let image = images(&found);
            for &i in &group {
                if image[i] { discs.push(i) } else if seen.contains(&same[i]) { repeats.push(i) } else { seen.push(same[i]); first.push(i) }
            }
            standing = first.iter().chain(&discs).copied().collect();
            first.append(&mut repeats);
            first.append(&mut discs);
            group = first;
        }
        if group.is_empty() {
            continue;
        }
        let label = name(label);
        items.push(Item::Heading(label.clone()));
        let mut shown: Vec<usize> = if opened.contains(&at) { group.clone() } else { standing.iter().copied().take(SHOWN).collect() };
        // A service never takes all the places: the library's best row that fits stands in the last one.
        if !opened.contains(&at) && shown.len() == SHOWN && !shown.iter().any(|&i| found[i].library) {
            if let Some(&own) = standing.iter().skip(SHOWN).find(|&&i| found[i].library && line.worth(&found[i]) >= 30) {
                shown[SHOWN - 1] = own;
            }
        }
        let limit = shown.len();
        items.extend(shown.iter().map(|&i| kept[i].1.clone()));
        if group.len() > limit {
            items.push(Item::More { group: at, label: all(at, group.len()), hidden: group.len() - limit });
        }
    }
    items
}

/// Where the cursor and the first row on screen go when the page is made again: the row that was under the
/// cursor stays under it, on the same line of the screen. A row that is gone (the "All songs" row just opened,
/// or nothing yet) leaves them where they were.
pub(super) fn keep_cursor(old: &[Item], cursor: usize, top: usize, new: &[Item]) -> (usize, usize) {
    let Some(was) = old.get(cursor).filter(|_| !old.iter().all(|i| matches!(i, Item::Heading(_)))).map(identity) else { return (cursor, top) };
    match new.iter().position(|i| identity(i) == was) {
        Some(at) => (at, at.saturating_sub(cursor.saturating_sub(top))),
        None => (cursor, top),
    }
}

/// The group a row is in, its place there and how many the group has, for a screen reader.
pub fn place(items: &[Item], at: usize) -> Option<(String, usize, usize)> {
    let head = items[..=at].iter().rposition(|i| matches!(i, Item::Heading(_)))?;
    let Item::Heading(name) = &items[head] else { return None };
    let end = items[head + 1..].iter().position(|i| matches!(i, Item::Heading(_))).map_or(items.len(), |n| head + 1 + n);
    let hidden = items[head + 1..end].iter().map(|i| if let Item::More { hidden, .. } = i { *hidden } else { 0 }).sum::<usize>();
    let shown = items[head + 1..end].iter().filter(|i| !matches!(i, Item::More { .. })).count();
    Some((name.clone(), at - head, shown + hidden))
}

impl App {
    /// A new search page: nothing is known of what the library finds yet. Each page keeps its own.
    pub(super) fn begin_search(&mut self, visit: u64, parsed: Parsed, target: &str, mended: Arc<Mutex<Option<String>>>, library: bool) {
        let sent = parsed.text();
        let playlists = if library && parsed.wants_playlists() { self.search_playlists(&parsed.ranked()) } else { Vec::new() };
        self.searched.insert(visit, View { library: (!library).then(Vec::new), parsed: parsed.clone(), ranked: parsed, target: target.to_string(), sent, asked_at: Some(Instant::now()), mended, playlists, ..Default::default() });
        self.asked_last = visit;
    }

    /// What the library found, in place of the rows it was asked for: the page is made from it.
    /// None when the page was made before: it is then arranged again from its old rows, with the cursor kept.
    pub(super) fn take_library(&mut self, visit: u64, rows: Rows) -> Option<Rows> {
        match (rows, self.searched.get_mut(&visit)) {
            (Rows::Mixed(items), Some(view)) => {
                let again = view.library.is_some();
                view.library = Some(items);
                (!again).then(|| Rows::Mixed(Vec::new()))
            }
            (other, _) => Some(other),
        }
    }

    /// Makes the page again from the library's rows and the sources', and keeps the cursor on its row.
    pub(super) fn arrange_search(&mut self) {
        let visit = self.tabs.visit();
        if self.tabs.current().screen == Screen::Search {
            self.arrange_page(visit);
        }
    }

    /// The same for the search page of one visit, which need not be the one on screen.
    pub(super) fn arrange_page(&mut self, visit: u64) {
        // The sources answer the search asked last; a page asked earlier keeps what it had.
        if self.asked_last == visit && self.tabs.visit() == visit {
            let found = self.source_rows();
            if let Some(view) = self.searched.get_mut(&visit) { view.sources = found; }
        }
        let _ = self.server_origin(crate::source_sign::Origin::Named { name: String::new(), id: String::new(), icon: String::new() });
        let Some(view) = self.searched.get(&visit) else { return };
        let Some(library) = view.library.clone() else { return };
        let rows: Vec<(Item, bool)> = library.into_iter().map(|i| (i, true)).chain(view.stash.iter().cloned().map(|i| (i, false))).chain(view.sources.iter().cloned().map(|i| (i, false)))
            // Last: of the same worth, a song, a record or a source's row goes before a playlist.
            .chain(view.playlists.iter().cloned().map(|i| (i, false)))
            .collect();
        let rows = dedupe(rows);
        let own: Vec<(i64, String, String)> = self.signs.servers.as_ref().map(|(_, l)| l.iter().map(|s| (s.id, s.provider.clone(), s.name.clone())).collect()).unwrap_or_default();
        let rows = without_strangers(&view.ranked, rows, &|item| match item {
            Item::Source { source, id, .. } | Item::Hit { source, id, .. } => own.iter().any(|(n, p, name)| *id == format!("{p}:{n}") || (!source.is_empty() && name == source)),
            _ => false,
        });
        let api = &self.api;
        let items = compose(&view.ranked, &view.note, rows, &view.opened, &|label| api.t(label), &|group, count| Self::all_of(api, group, count));
        let Some(page) = self.pages.get_mut(&visit) else { return };
        let Rows::Mixed(old) = &page.rows else { return };
        let untouched = !view.touched && view.placed.is_none_or(|placed| placed == (page.cursor, page.top));
        if untouched {
            (page.cursor, page.top) = (0, 0);
        } else {
            (page.cursor, page.top) = keep_cursor(old, page.cursor, page.top, &items);
        }
        page.rows = Rows::Mixed(items);
        page.cursor = page.cursor.min(page.rows.len().saturating_sub(1));
        page.top = page.top.min(page.cursor);
        Page::settle(page, 1);
        let placed = (page.cursor, page.top);
        if let Some(view) = self.searched.get_mut(&visit) { view.placed = Some(placed); }
    }

    /// "All songs (43)": the row that opens a group, in the user's language.
    fn all_of(api: &chilpa_api::Chilpa, group: usize, count: usize) -> String {
        let n = count.to_string();
        match group {
            0 => api.tf("All artists ({})", "All artists ({})", 1, &[&n]),
            1 => api.tf("All songs ({})", "All songs ({})", 1, &[&n]),
            2 => api.tf("All albums ({})", "All albums ({})", 1, &[&n]),
            _ => api.tf("All playlists ({})", "All playlists ({})", 1, &[&n]),
        }
    }

    /// Enter on "All songs (43)": the group opens where it is, the cursor on its first new row.
    pub(super) fn open_group(&mut self, group: usize) {
        let visit = self.tabs.visit();
        if let Some(view) = self.searched.get_mut(&visit) { view.opened.insert(group); view.touched = true; }
        let (cursor, top) = { let page = self.page(); (page.cursor, page.top) };
        self.arrange_search();
        let page = self.page();
        (page.cursor, page.top) = (cursor, top);
        page.settle(1);
    }
}



/// A row that makes the answer something: a song or record that is near the words, or an artist, record or
/// playlist the words are the beginning of (one word of "Anna Bell", "bel" of it) or that scores at all. Only a
/// page with nothing of that says "Nothing for", and only then are the sources asked once more.
fn shown_for(parsed: &Parsed, c: &Candidate) -> bool {
    let worth = parsed.worth(c);
    worth >= 30 || (c.kind == Kind::Song && worth > 0 && chilpa_chiltuipa_rank::is_title(&parsed.ranked(), &c.title)) || (c.kind != Kind::Song && (worth > 0 || chilpa_chiltuipa_rank::name_matches(&parsed.ranked(), &c.title)))
}

/// What the library finds for the line: for the words without the keywords, and for the whole line when the
/// keyword was a guess; when nothing near comes back, the library's own words mend a slip, and what they
/// mend it to is left in `mended` for the sources to be asked once more.
pub(super) fn library_rows(reader: &chilpa_api::Reader, parsed: &Parsed, mended: &Mutex<Option<String>>) -> Rows {
    let items_of = |found: chilpa_api::Found| -> Vec<Item> {
        let mut items: Vec<Item> = found.artists.into_iter().map(Item::Artist).collect();
        items.extend(crate::copies::collapse(found.albums).into_iter().map(Item::Album));
        items.extend(found.tracks.into_iter().map(|row| Item::Track { row, key: String::new() }));
        items
    };
    let mut items = items_of(reader.find(&parsed.text(), 100));
    if parsed.guess && parsed.whole != parsed.text() {
        items.extend(items_of(reader.find(&parsed.whole, 100)));
    }
    let mut seen = HashSet::new();
    items.retain(|i| seen.insert(identity(i)));
    let mut near = items.iter().filter_map(|i| candidate(i, true)).any(|c| shown_for(parsed, &c));
    let typed = chilpa_chiltuipa_rank::words(&parsed.ranked());
    if !near {
        // The library's index cuts "one's" into "one" and "s": a word typed without the apostrophe, two words
        // typed as one or one as two find nothing there. Only when nothing near came back.
        let more = loose(reader, &typed, &items_of);
        near = more.iter().filter_map(|i| candidate(i, true)).any(|c| shown_for(parsed, &c));
        items.extend(more);
    }
    if !near && typed.iter().any(|w| w.chars().count() >= 4) {
        let mut vocab: Vec<String> = Vec::new();
        for word in typed.iter().filter(|w| w.chars().count() >= 4) {
            let start: String = word.chars().take(4).collect();
            for item in items_of(reader.find(&start, 60)) {
                if let Some(c) = candidate(&item, true) {
                    vocab.extend([c.title, c.by, c.album].iter().flat_map(|t| chilpa_chiltuipa_rank::words(t)));
                }
            }
        }
        vocab.sort();
        vocab.dedup();
        if let Some(fixed) = chilpa_chiltuipa_rank::mend(&typed, &vocab) {
            let fixed = fixed.join(" ");
            let more = items_of(reader.find(&fixed, 100));
            items.extend(more);
            items.retain({ let mut seen = HashSet::new(); move |i| seen.insert(identity(i)) });
            if let Ok(mut slot) = mended.lock() { *slot = Some(fixed); }
            near = true;
        }
    }
    if !near && (3..=8).contains(&typed.len()) {
        // Nothing fits all the words: the most of them that a record of the library fits, in a row.
        for len in (2..typed.len()).rev() {
            // Of the runs of this length the one that fits best; a record of a live version fits a little, and is shown.
            let mut best: Option<(i32, usize, Vec<Item>)> = None;
            for at in 0..=typed.len() - len {
                let found = loose(reader, &typed[at..at + len], &items_of);
                let ranked = chilpa_chiltuipa_rank::parse(&typed[at..at + len].join(" "), &[]);
                let fit = found.iter().filter_map(|i| candidate(i, true)).map(|c| ranked.worth(&c)).max().unwrap_or(0);
                if fit > 0 && best.as_ref().is_none_or(|b| fit > b.0) {
                    best = Some((fit, at, found));
                }
            }
            if let Some((_, at, found)) = best {
                items.extend(found);
                for rest in [&typed[..at], &typed[at + len..]] {
                    if !rest.is_empty() {
                        items.extend(loose(reader, rest, &items_of));
                    }
                }
                items.retain({ let mut seen = HashSet::new(); move |i| seen.insert(identity(i)) });
                if let Ok(mut slot) = mended.lock() { *slot = Some(typed[at..at + len].join(" ")); }
                break;
            }
        }
    }
    Rows::Mixed(items)
}

/// What the library finds for the words when its index and the typing disagree about where words end: an
/// apostrophe left out ("ones" for "one's"), two words typed as one ("daytripper"), one as two ("day tripper").
/// Empty when none of these finds anything.
fn loose(reader: &chilpa_api::Reader, words: &[String], items_of: &dyn Fn(chilpa_api::Found) -> Vec<Item>) -> Vec<Item> {
    let count = |f: &chilpa_api::Found| f.artists.len() + f.albums.len() + f.tracks.len();
    let ask = |w: &[String], limit: usize| reader.find(&w.join(" "), limit);
    // What the plain words find may be only a fragment of the line (an artist called "DJ"): the cuts are tried
    // all the same, and the plain rows are what is left when they find nothing.
    let plain = ask(words, 100);
    // A pasted text is not a title: more than 8 words or a word of more than 24 letters is searched as it is.
    if words.len() > 8 || words.iter().any(|w| w.chars().count() > 24) {
        return if count(&plain) > 0 { items_of(plain) } else { Vec::new() };
    }
    let tails = ["s", "t", "d", "m", "ll", "re", "ve"];
    // The index's own cut first: "lifes" as "life s".
    for (i, word) in words.iter().enumerate() {
        for tail in tails.iter().filter(|t| word.len() > t.len() + 1 && word.ends_with(**t)) {
            let mut w = words.to_vec();
            w[i] = format!("{} {tail}", &word[..word.len() - tail.len()]);
            let found = ask(&w, 100);
            if count(&found) > 0 {
                return items_of(found);
            }
        }
    }
    // Two typed words that are one word of a name.
    for i in 0..words.len().saturating_sub(1) {
        let mut w = words.to_vec();
        let joined = format!("{}{}", w[i], w[i + 1]);
        w.splice(i..i + 2, [joined]);
        let found = ask(&w, 100);
        if count(&found) > 0 {
            return items_of(found);
        }
    }
    // One typed word that is two words of a name: the cut that finds the most.
    let mut w = words.to_vec();
    let mut changed = false;
    for slot in w.iter_mut() {
        if slot.chars().count() < 4 || count(&reader.find(&*slot, 1)) > 0 {
            continue;
        }
        let best = chilpa_chiltuipa_rank::splits(&*slot).into_iter().map(|(a, b)| { let n = count(&reader.find(&format!("{a} {b}"), 20)); (n, format!("{a} {b}")) }).filter(|(n, _)| *n > 0).fold(None, |best: Option<(usize, String)>, c| if best.as_ref().is_none_or(|b| c.0 > b.0) { Some(c) } else { best });
        if let Some((_, cut)) = best {
            *slot = cut;
            changed = true;
        }
    }
    if changed {
        let found = ask(&w, 100);
        if count(&found) > 0 {
            return items_of(found);
        }
    }
    if count(&plain) > 0 { items_of(plain) } else { Vec::new() }
}

/// The same row asked twice (the whole line after the words, the answers of a second try) stands once.
fn dedupe(rows: Vec<(Item, bool)>) -> Vec<(Item, bool)> {
    let mut seen = HashSet::new();
    rows.into_iter().filter(|(item, _)| matches!(item, Item::Heading(_)) || seen.insert(identity(item))).collect()
}

/// "mississippi queen" as a title.
fn proper(text: &str) -> String {
    text.split(' ').map(|w| { let mut c = w.chars(); c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default() }).collect::<Vec<_>>().join(" ")
}

impl App {
    /// `?` names the words that narrow a search.
    pub(super) fn search_help(&mut self, lines: &mut Vec<(String, String)>) {
        lines.push((self.api.t("Words before a search"), self.api.t("Narrow it: artist:  song:  album:  genre:  year:  or a source's name, then the words. Tab completes")));
    }
}

impl App {
    /// The sources have answered the line: when it was a guess the whole line is asked as well, and when
    /// nothing near what was typed came back the line is mended and asked once more (a slip: "Missippi
    /// Queen"). Each source is asked at most twice more, never silently: the page says what it showed.
    pub(super) fn follow_search(&mut self) -> bool {
        let visit = self.asked_last;
        if self.tabs.visit() != visit || self.tabs.current().screen != Screen::Search {
            return false;
        }
        let running = self.api.search_running();
        let Some(view) = self.searched.get_mut(&visit) else { return false };
        if view.stage >= 3 || view.library.is_none() {
            return false;
        }
        if running {
            view.running_seen = true;
            return false;
        }
        if !view.running_seen && view.asked_at.is_none_or(|t| t.elapsed() < Duration::from_millis(2500)) {
            return false;
        }
        let live = self.source_rows();
        let api = &mut self.api;
        let Some(view) = self.searched.get_mut(&visit) else { return false };
        let everything: Vec<Item> = view.library.clone().unwrap_or_default().into_iter().chain(view.stash.clone()).chain(live.clone()).collect();
        let found: Vec<Candidate> = everything.iter().filter_map(|i| candidate(i, false)).collect();
        let near = found.iter().any(|c| shown_for(&view.parsed, c));
        let native: Vec<Item> = live.into_iter().filter(|i| matches!(i, Item::Source { .. })).collect();
        let typed = chilpa_chiltuipa_rank::words(&view.parsed.ranked());
        fn ask(api: &mut chilpa_api::Chilpa, view: &mut View, native: &[Item], text: &str) {
            view.stash.extend(native.iter().cloned());
            api.search_in(text, 200, &view.target);
            view.asked_at = Some(Instant::now());
            view.running_seen = false;
        }
        let line = view.parsed.text();
        if view.stage == 0 && view.parsed.guess && view.parsed.whole != view.sent {
            // Typed without a colon: the keyword may be the first word of a title; its exact hits come first.
            view.stage = 1;
            let whole = view.parsed.whole.clone();
            ask(api, view, &native, &whole);
        } else if view.stage <= 1 && !near && !view.mend_tried && typed.iter().any(|w| w.chars().count() >= 4) {
            view.mend_tried = true;
            view.stage = 2;
            let fixed = view.mended.lock().ok().and_then(|m| m.clone());
            let text = match fixed {
                Some(fixed) => {
                    view.note = api.tf("Nothing for {}. Showing {}", "Nothing for {}. Showing {}", 1, &[&line, &proper(&fixed)]);
                    view.ranked = chilpa_chiltuipa_rank::parse(&fixed, &[]);
                    fixed
                }
                None => {
                    // Without the word that is probably misspelt (the longest): the others, and what comes
                    // back is ranked by nearness to the typed ones.
                    let drop = (0..typed.len()).max_by_key(|&i| typed[i].chars().count()).unwrap_or(0);
                    typed.iter().enumerate().filter(|(i, _)| *i != drop || typed.len() == 1).map(|(_, w)| w.as_str()).collect::<Vec<_>>().join(" ")
                }
            };
            ask(api, view, &native, &text);
        } else {
            if view.stage == 2 && view.note.is_empty() {
                match chilpa_chiltuipa_rank::meant(&typed, &found) {
                    Some(meant) => {
                        view.note = api.tf("Nothing for {}. Showing {}", "Nothing for {}. Showing {}", 1, &[&line, &proper(&meant)]);
                        view.ranked = chilpa_chiltuipa_rank::parse(&meant, &[]);
                    }
                    None => view.note = api.tf("Nothing for {}", "Nothing for {}", 1, &[&line]),
                }
            } else if !near && view.note.is_empty() && !found.iter().any(|c| view.parsed.worth(c) > 0) {
                view.note = api.tf("Nothing for {}", "Nothing for {}", 1, &[&line]);
            }
            view.stage = 3;
        }
        let noted = self.searched.get(&visit).is_some_and(|v| !v.note.is_empty());
        self.arrange_page(visit);
        if noted {
            // The line that says what was searched in place of what was typed is the top of the page.
            if let Some(page) = self.pages.get_mut(&visit) {
                page.top = 0;
                page.settle(1);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_of_a_closed_search_tab_are_freed_and_the_open_one_keeps_its_own() {
        let mut searched = std::collections::HashMap::new();
        for visit in [1, 2, 3] { searched.insert(visit, View { target: format!("search {visit}"), library: Some(vec![artist("a")]), ..Default::default() }); }
        forget_closed(&mut searched, |visit| visit == 2);
        assert_eq!(searched.len(), 1, "two tabs were closed");
        assert_eq!(searched[&2].target, "search 2");
        assert!(searched[&2].library.is_some(), "the open tab keeps what it found");
    }

    fn heading(name: &str) -> Item { Item::Heading(name.into()) }
    fn artist(name: &str) -> Item { Item::Artist(chilpa_api::Artist { name: name.into(), album_count: 1, track_count: 1, artwork_path: String::new(), sort_key: String::new() }) }

    #[test]
    fn a_row_that_arrives_late_above_the_cursor_moves_the_page_and_not_the_row_under_the_cursor() {
        let old = [heading("Artists"), artist("a"), artist("b"), artist("c")];
        let new = [heading("Top result"), artist("z"), heading("Artists"), artist("a"), artist("b"), artist("c")];
        let (cursor, top) = keep_cursor(&old, 2, 0, &new);
        assert_eq!((identity(&new[cursor]), top), ("artist:b".to_string(), 2), "b is on the same line of the screen as before");
    }

    #[test]
    fn nothing_moves_when_the_page_was_empty_or_the_row_is_gone() {
        assert_eq!(keep_cursor(&[heading("Artists")], 0, 0, &[heading("Artists"), artist("a")]), (0, 0));
        assert_eq!(keep_cursor(&[artist("a")], 0, 0, &[artist("b")]), (0, 0));
    }

    #[test]
    fn a_group_says_its_name_the_place_and_how_many_there_are_with_the_rest_behind() {
        let items = [heading("Songs"), artist("a"), artist("b"), Item::More { group: 1, label: "All songs (43)".into(), hidden: 41 }];
        assert_eq!(place(&items, 2), Some(("Songs".to_string(), 2, 43)));
        assert_eq!(place(&[artist("a")], 0), None);
    }

    #[test]
    fn five_of_a_group_show_and_the_rest_are_counted() {
        let rows: Vec<(Item, bool)> = (0..8).map(|n| (artist(&format!("Blue {n}")), true)).collect();
        let shown = compose(&chilpa_chiltuipa_rank::parse("blue", &[]), "", rows.clone(), &HashSet::new(), &|s| s.to_string(), &|_, n| format!("All artists ({n})"));
        assert_eq!(shown.len(), 1 + 5 + 1);
        assert!(matches!(shown.last(), Some(Item::More { hidden: 3, label, .. }) if label == "All artists (8)"));
        assert_eq!(compose(&chilpa_chiltuipa_rank::parse("blue", &[]), "", rows, &HashSet::from([0]), &|s| s.to_string(), &|_, n| format!("All artists ({n})")).len(), 9);
    }

    #[test]
    fn a_source_cannot_make_the_ranking_slow_with_a_long_text() {
        let long = "a".repeat(100_000);
        let found = candidate(&artist(&long), false).unwrap();
        assert_eq!(found.title.chars().count(), 512);
    }
}

#[cfg(test)]
mod found_something {
    use super::*;

    fn kind_of(kind: Kind, title: &str) -> Candidate { Candidate { kind, title: title.into(), ..Default::default() } }

    #[test]
    fn an_artist_a_record_or_a_playlist_found_by_part_of_its_name_counts_as_found_and_a_stray_song_does_not() {
        // The cause: a partial name scores below 30 for its own artist, so "near" (worth >= 30) was false and the page said "Nothing for".
        assert!(chilpa_chiltuipa_rank::parse("anna", &[]).worth(&kind_of(Kind::Artist, "Anna Bell")) < 30);
        for typed in ["anna", "an", "bell"] {
            assert!(shown_for(&chilpa_chiltuipa_rank::parse(typed, &[]), &kind_of(Kind::Artist, "Anna Bell")), "{typed}: the artist");
        }
        assert!(shown_for(&chilpa_chiltuipa_rank::parse("road", &[]), &kind_of(Kind::Playlist, "Road Trip Mix")), "a playlist found alone");
        assert!(shown_for(&chilpa_chiltuipa_rank::parse("moth", &[]), &kind_of(Kind::Album, "Moth")));
        let song = Candidate { kind: Kind::Song, title: "Quiet Night".into(), by: "Anna Bell".into(), ..Default::default() };
        assert!(!shown_for(&chilpa_chiltuipa_rank::parse("anna", &[]), &song), "a song found through its artist is not near: the artist's row is what counts");
        assert!(!shown_for(&chilpa_chiltuipa_rank::parse("zebra", &[]), &kind_of(Kind::Artist, "Anna Bell")));
    }
}

#[cfg(test)]
mod one_row {
    use super::*;

    #[test]
    fn rows_of_a_service_that_fit_nothing_typed_are_left_out_when_others_fit_and_the_rest_is_kept() {
        let rows = |extra: Vec<(Item, bool)>| { let mut r = vec![(hit(9, "Zebra Song", "Zebra Brothers").0, true), hit(0, "Zebra Song", "Zebra Brothers"), hit(1, "Quiet Stuff", "Piemaster"), hit(2, "Other", "Chamber Choir"), hit(3, "Zebra Rarities", "Various Artists")]; r.extend(extra); r };
        let shown = |line: &str, rows: Vec<(Item, bool)>| without_strangers(&chilpa_chiltuipa_rank::parse(line, &[]), rows, &|_| false).into_iter().filter_map(|(i, _)| if let Item::Hit { title, .. } = i { Some(title) } else { None }).collect::<Vec<_>>();
        let kept = shown("zebra song", rows(vec![hit(4, "Zebra Beatels", "Beatels")]));
        assert_eq!(kept, ["Zebra Song", "Zebra Song", "Zebra Rarities", "Zebra Beatels"], "{kept:?}");
        let own = without_strangers(&chilpa_chiltuipa_rank::parse("zebra song", &[]), rows(vec![]), &|_| true);
        assert_eq!(own.len(), 5, "an own server is never touched");
        let none = shown("xylophone quartet", rows(vec![]));
        assert_eq!(none.len(), 5, "nothing fits: everything stays {none:?}");
    }

    fn hit(at: usize, title: &str, by: &str) -> (Item, bool) {
        (Item::Hit { at, title: title.into(), detail: by.into(), source: "Fixture".into(), id: "fixture".into(), icon: String::new(), playable: true }, false)
    }

    #[test]
    fn the_same_song_on_many_records_stands_once_and_the_repeats_wait_behind_all_songs() {
        let mut rows: Vec<(Item, bool)> = (0..8).map(|n| hit(n, if n % 2 == 0 { "Delta Dawn Road" } else { "Delta Dawn Road (Album Version)" }, "Ridgeline")).collect();
        for (n, by) in ["Cover Kings", "Bar Band", "Hit Factory", "Jam Session", "Garage Heroes", "Lounge Trio", "Rock Revival"].iter().enumerate() { rows.push(hit(8 + n, "Delta Dawn Road", by)); }
        let shown = compose(&chilpa_chiltuipa_rank::parse("delta dawn road", &[]), "", rows, &HashSet::new(), &|s| s.to_string(), &|_, n| format!("All songs ({n})"));
        let titles: Vec<String> = shown.iter().filter_map(|i| if let Item::Hit { detail, .. } = i { Some(detail.clone()) } else { None }).collect();
        assert_eq!(titles.iter().filter(|d| *d == "Ridgeline").count(), 1, "the song once among the first rows: {titles:?}");
        assert!(titles.contains(&"Cover Kings".to_string()) && titles.contains(&"Bar Band".to_string()), "{titles:?}");
        assert!(shown.iter().any(|i| matches!(i, Item::More { .. })), "the other seven are behind All songs");
    }

    fn file(id: i64, title: &str, album: &str, secs: u64, tier: chilpa_api::Tier, bits: Option<u8>, rate: u32) -> (Item, bool) {
        let quality = chilpa_api::Quality { format: String::new(), bits, rate_hz: Some(rate), kbps: None, tier };
        let row = chilpa_api::TrackRow { id, path: format!("/m/{id}.flac"), title: title.into(), artist: "Moth Band".into(), album: album.into(), album_id: 0, disc: 1, number: 1, duration_ms: secs * 1000, plays: 0, quality, bit_depth: bits, artwork_path: String::new(), available: true, composer: String::new(), disc_subtitle: String::new(), work: String::new(), composer_target: String::new(), groups: None, explicit: None, ai_generated: None, credits: None, position: String::new(), root_work_id: 0, section: String::new() };
        (Item::Track { row, key: String::new() }, true)
    }

    fn albums_titles(shown: &[Item]) -> Vec<String> {
        shown.iter().map(|i| match i { Item::Track { row, .. } => format!("{}#{}", row.title, row.id), Item::Album(a) => format!("album {}", a.title), Item::Heading(h) => format!("[{h}]"), Item::More { label, .. } => label.clone(), _ => String::new() }).collect()
    }

    #[test]
    fn the_kind_the_line_asks_for_stands_first_the_best_one_on_top_and_what_was_not_asked_for_is_left_out() {
        use chilpa_api::Tier::Lossless;
        let album = |id, title: &str| (Item::Album(chilpa_api::Album { id, title: title.into(), artist: "Moth Band".into(), year: None, track_count: 0, artwork_path: String::new(), play_count: 0, explicit: None, ai_generated: None }), true);
        let mut rows: Vec<(Item, bool)> = (1..=5).map(|n| file(n, &format!("Track {n}"), "Alone In Quenby Harbor", 200, Lossless, Some(16), 44_100)).collect();
        rows.extend([album(1, "Alone In Quenby Harbor"), album(2, "Alone In Quenby Harbor Revisited")]);
        for line in ["album alone quenby harbor", "alone quenby harbor album"] {
            let shown = albums_titles(&compose(&chilpa_chiltuipa_rank::parse(line, &[]), "", rows.clone(), &HashSet::new(), &|s| s.to_string(), &|_, n| format!("All songs ({n})")));
            assert_eq!(shown, ["[Top result]", "album Alone In Quenby Harbor", "[Albums]", "album Alone In Quenby Harbor Revisited"], "{line}: {shown:?}");
            assert!(!shown.iter().any(|s| s == "[Songs]"), "{line}: songs that only sit on the record are not what was asked: {shown:?}");
        }
    }

    #[test]
    fn editions_of_one_recording_stand_once_best_quality_first_and_a_disc_image_is_not_the_top_result() {
        use chilpa_api::Tier::{Dsd, HiRes, Lossless};
        let album = (Item::Album(chilpa_api::Album { id: 1, title: "Moth".into(), artist: "Moth Band".into(), year: None, track_count: 0, artwork_path: String::new(), play_count: 0, explicit: None, ai_generated: None }), true);
        let rows = vec![
            file(1, "Ball and Biscuit", "Moth", 241, Lossless, Some(16), 44_100), file(2, "Ball and Biscuit", "Moth DSD", 242, Dsd, None, 2_822_400), file(3, "Ball and Biscuit", "Moth 24", 241, HiRes, Some(24), 96_000),
            file(4, "Moth [X1AB 20]", "Moth", 3453, Lossless, Some(16), 44_100), album,
        ];
        let compose_for = |typed: &str, rows: Vec<(Item, bool)>| albums_titles(&compose(&chilpa_chiltuipa_rank::parse(typed, &[]), "", rows, &HashSet::new(), &|s| s.to_string(), &|_, n| format!("All songs ({n})")));
        let shown = compose_for("ball and biscuit", rows.clone());
        assert_eq!(&shown[..5], ["[Top result]", "Ball and Biscuit#2", "[Songs]", "Moth [X1AB 20]#4", "All songs (3)"], "the DSD edition on top, the disc image the only other song in the five, the other editions behind All songs: {shown:?}");
        let shown = compose_for("moth", rows);
        assert_eq!(&shown[..2], ["[Top result]", "album Moth"], "the record is meant, not the disc image: {shown:?}");
        assert_eq!(shown[shown.len() - 2], "Moth [X1AB 20]#4", "the image is the last song in the five, the editions of one song behind All songs: {shown:?}");
    }

    #[test]
    fn a_song_of_the_library_that_fits_stands_among_the_five_whatever_a_service_brings() {
        use chilpa_api::Tier::Lossless;
        // A service has six songs with exactly the words typed; the library has one with a word in front.
        let mut rows: Vec<(Item, bool)> = ["Cover Kings", "Bar Band", "Hit Factory", "Jam Session", "Garage Heroes", "Lounge Trio"].iter().enumerate().map(|(n, by)| hit(n, "House Rent Boogie", by)).collect();
        rows.push(file(77, "John L's House Rent Boogie", "Alone", 180, Lossless, Some(16), 44_100));
        let shown = albums_titles(&compose(&chilpa_chiltuipa_rank::parse("house rent boogie", &[]), "", rows, &HashSet::new(), &|s| s.to_string(), &|_, n| format!("All songs ({n})")));
        assert!(shown.iter().any(|s| s == "John L's House Rent Boogie#77"), "the library's song is shown: {shown:?}");
    }

    #[test]
    fn a_library_song_with_more_words_after_the_title_does_not_take_the_top_from_the_services_exact_title() {
        use chilpa_api::Tier::Lossless;
        let mut own = file(78, "Yesterday Once More", "Alone", 180, Lossless, Some(16), 44_100);
        if let Item::Track { row, .. } = &mut own.0 { row.artist = "Carol Bright".into(); }
        let rows = vec![hit(0, "Yesterday", "Carol Bright"), own];
        let shown = albums_titles(&compose(&chilpa_chiltuipa_rank::parse("yesterday", &[]), "", rows, &HashSet::new(), &|s| s.to_string(), &|_, n| format!("All songs ({n})")));
        assert_eq!(&shown[..2], ["[Top result]", ""], "the service's exact title is on top: {shown:?}");
        assert!(shown.iter().any(|s| s == "Yesterday Once More#78"), "the library's song stays in its group: {shown:?}");
    }

    #[test]
    fn the_same_song_is_the_title_with_the_artists_own_words_in_front_or_text_in_brackets_and_no_more() {
        let hooker: Vec<String> = chilpa_chiltuipa_rank::words("John Lee Hooker");
        let table = [
            ("House Rent Boogie", "John L's House Rent Boogie", true),
            ("House Rent Boogie", "Hooker's House Rent Boogie", true),
            ("House Rent Boogie", "John Lee Hooker House Rent Boogie", true),
            ("House Rent Boogie", "House Rent Boogie (Remastered 2009)", true),
            ("House Rent Boogie", "House Rent Boogie - Mono", true),
            ("House Rent Boogie", "House Rent Boogie [Live]", true),
            ("House Rent Boogie (Album Version)", "House Rent Boogie", true),
            ("Yesterday", "Yesterday Once More", false),
            ("Yesterday", "Once More Yesterday", false),
            ("Yesterday", "Big Yesterday", false),
            ("Yesterday", "John's Other Yesterday", false),
            ("Boogie", "House Rent Boogie", false),
            ("", "House Rent Boogie", false),
        ];
        for (service, own, same) in table {
            assert_eq!(same_song(service, own, &hooker), same, "{service} / {own}");
        }
    }

    #[test]
    fn artist_and_title_typed_together_are_found_though_the_title_has_a_word_more() {
        let song = Candidate { kind: Kind::Song, title: "John L's House Rent Boogie".into(), by: "John Lee Hooker".into(), library: true, ..Default::default() };
        let line = chilpa_chiltuipa_rank::parse("john lee hooker house rent boogie", &[]);
        assert!(shown_for(&line, &song), "the page does not say Nothing for");
    }

    #[test]
    fn the_library_song_of_the_artist_of_the_best_result_is_the_best_result() {
        use chilpa_api::Tier::Lossless;
        let mut own = file(77, "John L's House Rent Boogie", "Alone", 180, Lossless, Some(16), 44_100);
        if let Item::Track { row, .. } = &mut own.0 { row.artist = "John Lee Hooker".into(); }
        let rows = vec![hit(0, "House Rent Boogie (Album Version)", "John Lee Hooker"), hit(1, "House Rent Boogie", "Sammy Price"), own];
        let shown = albums_titles(&compose(&chilpa_chiltuipa_rank::parse("house rent boogie", &[]), "", rows, &HashSet::new(), &|s| s.to_string(), &|_, n| format!("All songs ({n})")));
        assert_eq!(&shown[..2], ["[Top result]", "John L's House Rent Boogie#77"], "{shown:?}");
    }
}
