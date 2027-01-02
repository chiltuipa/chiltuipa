//! The home page as shelves of covers.
//!
//! The rows are the page's own flat list; `chilpa-chiltuipa-home` decides where each tile
//! goes (plain arithmetic, tested there) and this draws it: a cover, the title
//! and the artist under it, a heading over each shelf. A cover that is not
//! ready, or that does not exist, is a frame of thin lines with the first
//! letter of the title, so the layout never shifts while covers come in.
//!
//! The cursor tile is drawn bold in reverse video with a marker, and has a bar in the
//! blank cells at either side of its cover, so it is not told by colour alone. The heading of a shelf
//! that goes on says where the window is ("‹ 3-10 of 24 ›"); on sixel and iTerm2 the shelves
//! move by whole pages.
//!
//! Invariants: nothing is drawn outside the body; only pictures made of text cells
//! (kitty, characters) are cut by its lower edge, sixel and iTerm2 pictures lie over the text
//! and are drawn whole or not at all; nothing is drawn in screen reader mode or with
//! no art, where the page is the list of lines.

use super::{fit, picture_top, Look};
use crate::app::{App, Item, Rows};
use chilpa_api::navigation::Screen;
use crate::shelf_layout::Tile;
use crate::views::View;
use ratatui::{
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

/// The tile size if the page is to be drawn as shelves in `body`.
pub(super) fn wanted(app: &App, body: Rect) -> Option<Tile> {
    if app.tabs.current().screen != Screen::Home || app.lyrics || app.queue.is_some() || app.reader.on || app.home_view() != View::Shelves {
        return None;
    }
    if matches!(app.gallery.kind(), crate::art::Kind::Off) {
        return None;
    }
    let rows = app.pages.get(&app.tabs.visit())?;
    if !matches!(&rows.rows, Rows::Mixed(items) if items.iter().any(|i| !matches!(i, Item::Heading(_)))) {
        return None;
    }
    if matches!(&rows.rows, Rows::Mixed(items) if items.iter().any(|i| matches!(i, Item::Begin { .. }))) {
        return None;
    }
    // The last line of the body is the line of the cursor's tile (`more_of`).
    crate::shelf_layout::tile_for(body.width, body.height.saturating_sub(1), app.gallery.kind().cell(), !app.gallery.kind().lingers())
}

/// The reason of a Discover tile: a third small line under it.
fn note_of(item: &Item) -> &str {
    match item {
        Item::Found { why, .. } => why,
        _ => "",
    }
}

/// The line of the tile under the cursor: what the tile cannot show. The title and the artist when they were cut
/// there, the year and the number of songs of a record, the record and the quality of a song, the reason of a
/// Discover tile. The screen reader mode has the page as lines and does not come here.
fn more_of(app: &App, item: &Item, tile: Tile, width: usize) -> String {
    let (_, title, under) = named(app, item);
    let songs = |count: usize| crate::lang::tf("{} song", "{} songs", count as i64, &[&count.to_string()]);
    let mut parts: Vec<String> = Vec::new();
    let first = if tile.text > 2 { split_title(&title, width) } else { (title.clone(), String::new()) };
    if [&first.0, &first.1].iter().any(|line| Span::raw(line.as_str()).width() > width) {
        parts.push(title);
    }
    if Span::raw(under.as_str()).width() > width {
        parts.push(under);
    }
    match item {
        Item::Album(album) | Item::Found { album, .. } => {
            parts.extend(album.year.map(|year| year.to_string()));
            if album.track_count > 0 {
                parts.push(songs(album.track_count));
            }
        }
        Item::Track { row, .. } | Item::Pick { row, .. } => parts.extend([row.album.clone(), row.quality.brief()]),
        _ => {}
    }
    parts.push(note_of(item).to_string());
    parts.iter().map(|part| part.trim()).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The most characters of a title that are split (the search page cuts at the same length): a service may send
/// a title of any size, and the width of each prefix is counted below.
const LONGEST: usize = 512;

/// A title cut into two lines of `width` columns: at a space when there is one in the first line.
fn split_title(title: &str, width: usize) -> (String, String) {
    let cut: String;
    let title = match title.char_indices().nth(LONGEST) {
        Some((at, _)) => { cut = title[..at].to_string(); cut.as_str() }
        None => title,
    };
    if Span::raw(title).width() <= width {
        return (title.to_string(), String::new());
    }
    // Where the first line is full, counted in columns: some letters take two.
    let mut full = title.len();
    for (at, letter) in title.char_indices() {
        if Span::raw(&title[..at + letter.len_utf8()]).width() > width {
            full = at;
            break;
        }
    }
    // A space right after a full line ends a word as well.
    let space = if title[full..].starts_with(' ') { Some(full) } else { title[..full].rfind(' ') };
    let cut = space.filter(|at| *at > 0).unwrap_or(full);
    (title[..cut].to_string(), title[cut..].trim_start().to_string())
}

/// What a tile shows: the cover's file, the title and the line under it. The sign of the source a record comes from,
/// when that is not the library, belongs before the artist in that line.
fn words(item: &Item) -> (String, String, String) {
    match item {
        Item::Album(album) | Item::Found { album, .. } => (album.artwork_path.clone(), album.title.clone(), album.artist.clone()),
        Item::Track { row, .. } | Item::Pick { row, .. } => {
            (row.artwork_path.clone(), crate::untitled::instead(&row.title, &row.path).unwrap_or_else(|| row.title.clone()), row.artist.clone())
        }
        Item::Artist(artist) => (artist.artwork_path.clone(), artist.name.clone(), String::new()),
        Item::Playlist { name, detail, .. } | Item::Smart { name, detail, .. } => (String::new(), name.clone(), detail.clone()),
        Item::Weekly { name, detail, cover, .. } => (cover.clone(), name.clone(), detail.clone()),
        Item::Heading(name) | Item::Waiting(name) => (String::new(), name.clone(), String::new()),
        Item::Source { title, detail, .. } | Item::Hit { title, detail, .. } => (String::new(), title.clone(), detail.clone()),
        Item::Silent(_) | Item::Edition { .. } | Item::More { .. } | Item::Begin { .. } => (String::new(), String::new(), String::new()),
    }
}

/// The same for the screen: a record without a title or an artist says so, in Chilpa's words.
fn named(app: &App, item: &Item) -> (String, String, String) {
    let (path, mut title, mut under) = words(item);
    if matches!(item, Item::Album(_) | Item::Found { .. }) {
        if title.trim().is_empty() {
            title = app.api.t("Unknown album");
        }
        if under.trim().is_empty() {
            under = app.api.t("Unknown artist");
        }
    }
    (path, title, under)
}

/// The frame for a cover that is not there: thin lines, the first letter in the middle.
fn frame_of(title: &str, columns: u16, rows: u16) -> Vec<Line<'static>> {
    let letter = title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect::<String>()).unwrap_or_else(|| "?".into());
    let inner = usize::from(columns.saturating_sub(2));
    (0..rows).map(|line| {
        if line == 0 || line + 1 == rows {
            let (left, right) = if line == 0 { ('┌', '┐') } else { ('└', '┘') };
            return Line::raw(format!("{left}{}{right}", "─".repeat(inner)));
        }
        let middle = line == rows / 2;
        let body = if middle { format!("{letter:^inner$}") } else { " ".repeat(inner) };
        Line::raw(format!("│{body}│"))
    }).collect()
}

/// The right end of a heading: where the window of the shelf is, "‹ 3-10 of 24 ›". The arrows tell
/// that more is on that side; the numbers do it without them (and without colour). Nothing when the
/// whole shelf is shown.
fn where_in(shelf: &crate::shelf_layout::Shelf, offset: usize, across: usize) -> String {
    let at = crate::shelf_layout::position(shelf, offset, across);
    if !at.more_left && !at.more_right {
        return String::new();
    }
    let (first, last, total) = (at.first.to_string(), at.last.to_string(), at.total.to_string());
    // Two literal texts, so that the extractor sees both.
    let range = if at.first == at.last { crate::lang::t_args("{} of {}", &[&first, &total]) } else { crate::lang::t_args("{}-{} of {}", &[&first, &last, &total]) };
    format!("{} {range} {}", if at.more_left { "‹" } else { " " }, if at.more_right { "›" } else { " " })
}

/// Marks the cursor's tile with a bar along each side of its cover, in the columns between the tiles, which hold
/// nothing else. Nothing is drawn over the cover, so pictures stay whole and the layout does not move.
fn mark(frame: &mut Frame, look: &Look, body: Rect, cover: Rect) {
    let style = look.accent.add_modifier(Modifier::BOLD);
    for y in cover.top()..cover.bottom() {
        if cover.right() < body.right() {
            frame.render_widget(Line::styled("▌", style), Rect::new(cover.right(), y, 1, 1));
        }
        if cover.x > body.x {
            frame.render_widget(Line::styled("▐", style), Rect::new(cover.x - 1, y, 1, 1));
        }
    }
}

/// Columns for the text of a tile that starts `x` columns into the body: the cover's and the gap's but for the last,
/// so it never touches the text of the next tile.
fn room_of(tile: Tile, body: Rect, x: u16) -> usize {
    usize::from(tile.width().min(body.width.saturating_sub(x)).saturating_sub(1).max(1))
}

pub(super) fn draw(frame: &mut Frame, app: &mut App, look: &Look, body: Rect, tile: Tile) {
    let items: Vec<Item> = match app.pages.get(&app.tabs.visit()).map(|page| &page.rows) {
        Some(Rows::Mixed(items)) => items.clone(),
        _ => return,
    };
    let cursor = app.page().cursor;
    // The last line of the body is for the line of the cursor's tile; the shelves have the rest.
    let note_at = body.bottom().saturating_sub(1);
    let body = Rect::new(body.x, body.y, body.width, body.height.saturating_sub(1));
    // A picture that is text cells coloured to carry its number shows nothing without colour: a lettered frame then.
    let pictures = !(app.gallery.kind().in_colour() && app.config.theme.shown(app.terminal.colors) == crate::ui::theme::Theme::None);
    let kinds: Vec<crate::shelf_layout::RowKind> = items.iter().map(|i| if matches!(i, Item::Heading(_)) { crate::shelf_layout::RowKind::Heading } else { crate::shelf_layout::RowKind::Tile }).collect();
    let shelves = crate::shelf_layout::shelves(&kinds);
    // Sixel and iTerm2 pictures are sent again whenever the page moves: those move by whole pages.
    let paged = app.gallery.kind().lingers();
    let placed = crate::shelf_layout::layout(&shelves, &tile, cursor, body.width, body.height, paged, &mut app.shelf.scroll);
    let across = usize::from(tile.across);
    app.room = tile.visible(body.height);
    app.shelf.tile = Some(tile);
    app.shelf.placed = placed.clone();
    app.shelf.area = body;
    // The mouse map knows lists of lines; tiles are reached through a virtual one (see `shelf_pointer`).
    let count = items.len().min(usize::from(u16::MAX));
    app.pointer.map.list = Some(chilpa_chiltuipa_mouse::List { area: chilpa_chiltuipa_mouse::Area::new(crate::app::VIRTUAL_X, 0, 1, count as u16), first: 0, count });
    if app.intro_armed {
        if pictures {
            let paths: Vec<String> = placed.iter().filter(|p| !p.heading).filter_map(|p| items.get(p.row)).map(|item| {
                let (path, _, _) = named(app, item);
                match item {
                    Item::Album(album) | Item::Found { album, .. } => app.standin(album.id, path),
                    Item::Track { row, .. } | Item::Pick { row, .. } => app.standin(row.album_id, path),
                    _ => path,
                }
            }).collect();
            let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
            app.intro_maybe_start_on_home(&refs);
        } else {
            app.intro_armed = false;
        }
    }
    // An animation over the whole page keeps the covers and draws around them; the others show them in steps.
    let intro_running = app.intro.as_ref().is_some_and(|playing| !playing.animation.full_screen());
    let icons_on = app.icons_on();
    let discover_word = crate::lang::t("Discover");
    for p in &placed {
        let Some(item) = items.get(p.row) else { continue };
        let (x, y) = (body.x + p.x, body.y + p.y);
        if p.heading {
            if let Item::Heading(name) = item {
                let place = shelves.iter().position(|s| s.heading == p.row).map(|n| where_in(&shelves[n], app.shelf.scroll.offsets.get(n).copied().unwrap_or(0), across)).unwrap_or_default();
                let area = Rect::new(body.x + tile.left, y, body.width.saturating_sub(2 * tile.left), 1);
                let room = usize::from(area.width).saturating_sub(Span::raw(place.as_str()).width() + usize::from(!place.is_empty()));
                let shown = crate::lang::translate(name);
                let heading = if shown == discover_word {
                    crate::page_icons::prefix_if_fits(crate::page_icons::PageIcon::Discover, icons_on, &shown, room)
                } else {
                    shown
                };
                let line = Line::from(vec![
                    Span::styled(fit(&heading, room), look.accent.add_modifier(Modifier::BOLD)),
                    Span::styled(if place.is_empty() { String::new() } else { format!(" {place}") }, look.dim),
                ]);
                frame.render_widget(line, area);
            }
            continue;
        }
        let (path, title, under) = named(app, item);
        let path = match item {
            Item::Album(album) | Item::Found { album, .. } => app.standin(album.id, path),
            Item::Track { row, .. } | Item::Pick { row, .. } => app.standin(row.album_id, path),
            Item::Artist(artist) => app.artist_picture(&artist.name, &artist.artwork_path),
            _ => path,
        };
        let cover = Rect::new(x, y, tile.cover_cols, tile.cover_rows);
        // A shelf the lower edge cuts shows the upper part of its covers.
        let seen = Rect { height: tile.cover_rows.min(p.lines), ..cover };
        if intro_running && pictures && !path.is_empty() && !app.gallery.missing(&path, cover.width, cover.height) {
            let _ = app.gallery.get_preview(&path, cover.width, cover.height);
            app.intro_slots.push(crate::app::intro::IntroSlot { path: path.clone(), area: cover, lines: seen.height });
        } else if !pictures || picture_top(frame, app, &path, cover, seen.height).is_none() {
            frame.render_widget(Paragraph::new(frame_of(&title, tile.cover_cols, tile.cover_rows)).style(look.dim), seen);
        }
        let chosen = p.row == cursor;
        let width = room_of(tile, body, p.x);
        // The title in as many lines as there are for it, the artist right under it; the reason is in the line at the bottom.
        let (first, rest) = if tile.text > 2 { split_title(&title, width) } else { (title.clone(), String::new()) };
        let (bold, dim) = if chosen { (look.chosen.add_modifier(Modifier::BOLD), look.chosen) } else { (ratatui::style::Style::new().add_modifier(Modifier::BOLD), look.dim) };
        let texts = [(first, bold), (rest, bold), (under, dim)];
        let left = p.lines.saturating_sub(tile.cover_rows).min(tile.text);
        let texts: Vec<_> = texts.into_iter().filter(|(text, _)| !text.is_empty()).map(|(text, style)| (fit(&text, width).trim_end().to_string(), style)).collect();
        // The mark of the cursor is as wide as the cover, or as a text that goes on into the gap.
        let wide = texts.iter().map(|(text, _)| u16::try_from(Span::raw(text.as_str()).width()).unwrap_or(0)).max().unwrap_or(0).max(tile.cover_cols);
        for (line, (text, style)) in (0..left).zip(texts) {
            frame.render_widget(Line::styled(text, style), Rect::new(x, y + tile.cover_rows + line, wide, 1));
        }
        if chosen {
            mark(frame, look, body, seen);
            if x > body.x {
                frame.render_widget(Line::styled("▸", look.accent.add_modifier(Modifier::BOLD)), Rect::new(x - 1, y + tile.cover_rows, 1, 1));
            }
        }
    }
    if let (Some(item), Some(p)) = (items.get(cursor), placed.iter().find(|p| p.row == cursor)) {
        let line = Rect::new(body.x + tile.left, note_at, body.width.saturating_sub(tile.left), 1);
        let more = more_of(app, item, tile, room_of(tile, body, p.x));
        frame.render_widget(Line::styled(fit(&more, usize::from(line.width)), Modifier::BOLD), line);
        // The screen reader mode uses the list of lines, not shelves, so the terminal cursor stays hidden here (#301).
    }
}

#[cfg(test)]
mod tests {
    use super::split_title;

    #[test]
    fn a_title_goes_on_at_a_word_and_wide_letters_count_two_columns() {
        let two = |title: &str, width| { let (a, b) = split_title(title, width); [a, b] };
        assert_eq!(two("Short", 14), ["Short", ""]);
        assert_eq!(two("A record with a long name", 14), ["A record with", "a long name"]);
        assert_eq!(two("Fourteen chars here", 14), ["Fourteen chars", "here"]);
        assert_eq!(two("海辺の静かな午後", 9), ["海辺の静", "かな午後"]);
        assert_eq!(two("Unbroken", 3), ["Unb", "roken"]);
        assert_eq!(two("海", 1), ["", "海"], "nothing fails where not one letter fits");
    }

    #[test]
    fn a_title_of_a_million_letters_is_cut_before_it_is_split() {
        let started = std::time::Instant::now();
        let (first, rest) = split_title(&"ab ".repeat(400_000), 14);
        assert_eq!(first, "ab ab ab ab ab");
        assert!(first.chars().count() + rest.chars().count() <= 512, "the rest is cut too");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }
}
