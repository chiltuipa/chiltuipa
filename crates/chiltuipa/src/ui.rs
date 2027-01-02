//! What is drawn. Text in the terminal's own colors unless a theme (`ui/theme.rs`) says otherwise.

use crate::app::{App, Item, Rows};
pub mod theme;
pub mod theme_file;

use chilpa_api::format::clock;
use chilpa_api::navigation::Screen;
use chilpa_api::Repeat;
use crate::page_icons::{self, PageIcon};
use crate::source_sign::Origin;
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

pub mod big_radio;
mod blacklist;
mod dj;
mod folders;
mod radio;
mod signs;
pub mod source_label;
mod playlists;
mod shelves;

/// Under this many columns there is no room beside the list.
const BESIDE_FROM: u16 = 64;
/// The cover next to what plays, in cells.
const THUMB: (u16, u16) = (8, 4);

/// Puts the terminal cursor at the start of a row. A screen reader follows the cursor, so it must sit
/// on the selected row of a list (#99). The one place that does this.
fn focus(frame: &mut Frame, row: Rect) {
    let x = (row.x + 2).min(row.right().saturating_sub(1));
    frame.set_cursor_position((x, row.y));
}

struct Look {
    accent: Style,
    dim: Style,
    chosen: Style,
    good: Style,
    changed: Style,
    bad: Style,
}

impl Look {
    fn of(app: &App) -> Look {
        theme::look_with_palette(app.config.theme, app.terminal.colors, app.theme_palette(app.terminal.colors))
    }
}

pub(crate) fn cube(v: u8) -> u8 {
    if v < 48 { 0 } else if v < 115 { 1 } else { (v - 35) / 40 }
}

/// The characters that draw nothing and change the order text reads in or hide text. The two joiners stay: Persian and emoji need them.
pub(crate) fn is_format(c: char) -> bool {
    chilpa_chiltuipa_playlists::is_invisible(c) && !matches!(c, '\u{200c}' | '\u{200d}')
}

/// `text` in exactly `width` columns, cut with an ellipsis. Columns are counted for each grapheme, as ratatui's buffer
/// and the terminals do: an emoji with a variation selector or joined from several is two columns, whatever its parts add up to.
pub fn fit(text: &str, width: usize) -> String {
    let pieces = pieces(text);
    let whole = pieces.iter().map(|(_, wide)| wide).sum::<usize>() <= width;
    let room = width.saturating_sub(usize::from(!whole));
    let mut out = String::new();
    let mut used = 0;
    for (piece, wide) in pieces {
        if used + wide > room {
            break;
        }
        out.push_str(&piece);
        used += wide;
    }
    if !whole && width > 0 {
        out.push('…');
        used += 1;
    }
    out.push_str(&" ".repeat(width.saturating_sub(used)));
    out
}

/// What a list says of a song that cannot be played now. Only a path of this computer can be a file that is gone; for a
/// song of a music server or a plugin the same mark says that its source is off or does not offer it.
fn not_playable(path: &str) -> String {
    crate::lang::translate(&if path.starts_with("remote:") { chilpa_i18n::t("unavailable") } else { chilpa_i18n::t("File not found") })
}

/// Kitty's placeholder for a picture: only our own picture code may put it in a cell, so text from outside never holds it
/// (it would make the terminal draw one of our pictures in a place of the text's choosing).
pub(crate) fn is_placeholder(c: char) -> bool {
    c == '\u{10EEEE}'
}

/// The graphemes of `text` without what must not reach the terminal, each with the columns it takes there.
/// A joiner at the end of one joins nothing here, but a terminal could join the next one to it and shift the row.
pub(crate) fn pieces(text: &str) -> Vec<(String, usize)> {
    chilpa_chiltuipa_plugins::pieces(text)
}

/// Draws the window. The one place every frame passes: no text from outside (a tag, a playlist, a notice) gets a
/// character to the terminal that moves its cursor, starts a sequence or turns the order of the text round; and a
/// question counts as seen from here on.
pub fn draw(frame: &mut Frame, app: &mut App) {
    app.icons.begin(frame.area(), app.gallery.generation);
    app.radio_art.begin(frame.area(), app.gallery.generation);
    if app.reader.on { crate::reader::draw(frame, app) } else { paint(frame, app) }
    // The commands that send pictures leave the page for the cleaning and come back after it (`shield`).
    let mut held = crate::shield::take(frame.buffer_mut());
    clean(frame.buffer_mut(), &app.drawn);
    app.icons.finish(&*frame.buffer_mut(), &mut held);
    app.radio_art.finish(&*frame.buffer_mut(), &mut held);
    crate::shield::give(held, frame.buffer_mut());
    app.question_seen = app.asks();
}

/// Takes such characters out of every cell but those of the pictures, which are sequences by design.
fn clean(cells: &mut ratatui::buffer::Buffer, pictures: &[(String, Rect)]) {
    let area = cells.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut cells[(x, y)];
            if !cell.symbol().chars().any(|c| c.is_control() || is_format(c)) || pictures.iter().any(|(_, at)| at.contains((x, y).into())) {
                continue;
            }
            let kept: String = cell.symbol().chars().filter(|c| !c.is_control() && !is_format(*c)).collect();
            cell.set_symbol(if kept.is_empty() { " " } else { &kept });
        }
    }
}

#[cfg(test)]
pub(crate) fn clean_for_tests(cells: &mut ratatui::buffer::Buffer) {
    clean(cells, &[]);
}

/// The page as it is drawn; in the screen reader mode `reader::draw` takes it from here.
pub(crate) fn paint(frame: &mut Frame, app: &mut App) {
    if let Some(boss) = &app.boss {
        app.drawn.clear();
        app.intro_slots.clear();
        app.pointer.map.clear();
        app.pointer.plugins_right = None;
        app.shelf.tile = None;
        app.shelf.stale = false;
        crate::boss::draw(frame, boss, app.terminal.colors, app.command.as_ref().map(|c| c.text.as_str()));
        return;
    }
    let look = Look::of(app);
    if let Some(base) = theme::base_with_palette(app.config.theme, app.terminal.colors, app.theme_palette(app.terminal.colors)) {
        frame.render_widget(ratatui::widgets::Block::new().style(base), frame.area());
    }
    app.drawn.clear();
    app.intro_slots.clear();
    app.pointer.map.clear();
    app.pointer.plugins_right = None;
    app.pointer.menu_area = None;
    app.pointer.menu_inside = None;
    app.shelf.tile = None;
    app.shelf.stale = false;
    let area = frame.area();
    app.columns = usize::from(area.width);
    if area.width < 20 || area.height < 8 {
        frame.render_widget(Paragraph::new(crate::lang::translate("chiltuipa needs 20x8")), area);
        return;
    }
    let input = u16::from(app.command.is_some());
    // The line with the keys needs room to be worth its row.
    let keyline = u16::from(app.config.keyline && area.height >= 14);
    // The screen reader mode has no rule over what plays. It has the command line's row always, so opening it
    // moves nothing, and under everything else the place where it says what happened.
    let said = if app.reader.on { crate::reader::place_lines(app, area.height, area.width) } else { 0 };
    let rule = u16::from(!app.reader.on);
    let input = if app.reader.on { 1 } else { input };
    let [top, body, bar, hint, line, place] = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(rule + THUMB.1), Constraint::Length(keyline), Constraint::Length(input), Constraint::Length(said)]).areas(area);
    app.reader.place = Rect { x: place.x + 1, width: place.width.saturating_sub(2), ..place };
    app.reader.under = body.bottom();
    let area = Rect { height: area.height.saturating_sub(said), ..area };
    if cover_view(app) {
        let cover_area = Rect { height: area.height.saturating_sub(keyline), ..area };
        immersive(frame, app, &look, cover_area);
        if keyline > 0 {
            let text = app.hints();
            let text = if app.reader.on { crate::reader::keys(&text) } else { text };
            let key_row = Rect { y: cover_area.bottom(), height: keyline, ..area };
            frame.render_widget(Line::styled(fit(&format!(" {text}"), usize::from(key_row.width)), look.dim), key_row);
        }
        return;
    }
    tabs(frame, app, &look, top);
    if app.sheet.is_some() {
        sheet(frame, app, &look, body);
    } else if app.page_over() {
        page_over(frame, app, &look, body);
    } else if app.active_full_page().is_some() && app.menu.is_some() {
        page_over(frame, app, &look, body);
        menu(frame, app, &look, body);
    } else {
        page(frame, app, &look, body);
    }
    playlists::draw(frame, app, &look, body);
    if let Some(playing) = &app.intro {
        if (playing.animation.full_screen() || !app.intro_slots.is_empty())
            && app.tabs.current().screen == Screen::Home
            && app.queue.is_none()
            && app.sheet.is_none()
            && app.menu.is_none()
            && !app.immersive
            && !app.page_over()
            && !app.playlist_asks()
        {
            let target = frame.buffer_mut().clone();
            let is_pictures = matches!(app.gallery.kind(), crate::art::Kind::Pictures(_));
            let shapes = match app.gallery.kind() {
                crate::art::Kind::Cells { shapes, .. } => *shapes,
                _ => crate::cells::Shapes::Quadrants,
            };
            let covers: Vec<crate::intro::CoverSlot<'_>> = app.intro_slots.iter().map(|slot| crate::intro::CoverSlot {
                area: slot.area,
                lines: slot.lines,
                cells: app.gallery.peek_preview(&slot.path, slot.area.width, slot.area.height),
            }).collect();
            let ctx = crate::intro::Context {
                elapsed: playing.elapsed(),
                area: body,
                depth: app.terminal.colors,
                shapes,
                dark: app.terminal.dark,
                is_pictures,
                covers: &covers,
            };
            playing.animation.draw(&ctx, &target, frame.buffer_mut());
        }
    }
    player(frame, app, &look, bar);
    if keyline > 0 {
        let text = app.hints();
        let text = if app.reader.on { crate::reader::keys(&text) } else { text };
        frame.render_widget(Line::styled(fit(&format!(" {text}"), usize::from(hint.width)), look.dim), hint);
    }
    if app.command.is_some() {
        command(frame, app, &look, line, body);
    }
}

/// Whether the cover view is what is drawn: the cover and what plays, with nothing open over it.
pub(crate) fn cover_view(app: &App) -> bool {
    app.immersive && app.sheet.is_none() && app.command.is_none() && !app.playlist_asks()
}

/// The page that lies over the tab, and where its list is, so that the mouse reaches it and not the list under it.
fn page_over(frame: &mut Frame, app: &mut App, look: &Look, body: Rect) {
    let icons = app.icons_on();
    let list = if let Some(outputs) = &mut app.outputs {
        let looks = chilpa_chiltuipa_tui_outputs::Looks { accent: look.accent, dim: look.dim, chosen: look.chosen };
        chilpa_chiltuipa_tui_outputs::draw_with_icon(frame, body, outputs, &looks, fit, icons.then_some(page_icons::sign(PageIcon::Outputs)))
    } else if let Some(settings) = &mut app.settings {
        let looks = chilpa_chiltuipa_tui_settings::Looks { accent: look.accent, dim: look.dim, chosen: look.chosen, details: !app.reader.on };
        chilpa_chiltuipa_tui_settings::draw(frame, body, settings, &looks, fit)
    } else if let Some(line) = app.plugins_loading_line() {
        // Not "0 installed" and "No plugin is installed" before the plugins were read, and not an empty page either.
        app.reader.message = true;
        let row = Rect { height: body.height.min(1), ..body };
        frame.render_widget(Line::styled(format!(" {}", fit(&line, usize::from(row.width).saturating_sub(1)).trim_end()), look.dim), row);
        if row.width > 0 && row.height > 0 {
            focus(frame, row);
        }
        Rect::default()
    } else if let Some(plugins) = &mut app.plugins {
        let looks = chilpa_chiltuipa_tui_plugins::Looks { accent: look.accent, dim: look.dim, chosen: look.chosen };
        plugins.set_reader(app.reader.on);
        let (list, right) = chilpa_chiltuipa_tui_plugins::draw_panes_with_icon(frame, body, plugins, &looks, fit, icons.then_some(page_icons::sign(PageIcon::Plugins)));
        if right.width > 0 && right.height > 0 {
            app.pointer.plugins_right = Some(crate::app::area_of(right));
        }
        list
    } else if let Some(servers) = &app.servers_page {
        let looks = chilpa_chiltuipa_tui_serverlist::Looks { accent: look.accent, dim: look.dim, chosen: look.chosen };
        let (list, lines) = chilpa_chiltuipa_tui_serverlist::draw_with_icon(frame, body, servers, &looks, fit, icons.then_some(page_icons::sign(PageIcon::Servers)));
        app.servers_lines = lines;
        list
    } else if app.folders.is_some() {
        folders::draw(frame, app, look, body)
    } else if app.blocklist.is_some() {
        blacklist::draw(frame, app, look, body)
    } else if app.radio_page.is_some() {
        radio::draw(frame, app, look, body)
    } else if app.dj_page.is_some() {
        dj::draw(frame, app, look, body)
    } else {
        return;
    };
    if app.page_is_empty() {
        app.reader.message = true;
    }
    app.room = usize::from(body.height.saturating_sub(2));
    app.pointer.map.list = Some(chilpa_chiltuipa_mouse::List { area: crate::app::area_of(list), first: 0, count: usize::from(list.height) });
}

fn tabs(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) {
    let brand = Span::styled(" Chiltuipa ", look.accent.add_modifier(Modifier::BOLD));
    let active = app.tabs.active();
    let routes = app.tabs.routes().to_vec();
    let raw_names: Vec<(String, Option<PageIcon>, bool)> = routes.iter().enumerate().map(|(at, route)| {
        let name = app.tab_name(route);
        let icon = page_icons::for_screen(route.screen, app.is_mix_route(route));
        let shown = at == active && app.queue.is_none();
        (name, icon, shown)
    }).collect();
    let selected_word = app.reader.on.then(|| crate::lang::translate(&app.api.t("selected")));
    let format_tabs = |use_icons: bool| -> Vec<(String, bool)> {
        raw_names.iter().map(|(raw, icon, shown)| {
            // The sign drops before a word is cut to the 24-column cap.
            let name = match (use_icons, icon) {
                (true, Some(page)) => page_icons::prefix_if_fits(*page, true, raw, 24),
                _ => raw.clone(),
            };
            let name = fit(&name, name.width().min(24));
            // The active tab is told by brackets as well as by colour (#101).
            let name = if *shown {
                match &selected_word {
                    Some(word) => format!(" {name} {word} "),
                    None => format!("[{name}]"),
                }
            } else {
                format!(" {name} ")
            };
            (name, *shown)
        }).collect()
    };
    let queue_word = crate::lang::translate("Queue");
    let queue = app.queue.is_some().then(|| if app.reader.on { format!(" {queue_word} {} ", crate::lang::translate(&app.api.t("selected"))) } else { format!("[{queue_word}]") });
    // A row too narrow for every tab is cut where a tab ends, never in one, and the chosen tab keeps its place; a
    // mark at either end says that more tabs are on that side (#149). The name of the program gives way only when
    // the chosen tab does not fit beside it. On a narrow window, page signs drop before any tab or word is cut (#333).
    let (width, queued) = (usize::from(area.width), queue.as_ref().map_or(0, |name| name.width()));
    let room = width.saturating_sub(queued);
    let mut names = format_tabs(app.icons_on());
    let mut widths: Vec<usize> = names.iter().map(|(name, _)| name.width()).collect();
    let chosen = names.iter().position(|(_, shown)| *shown);
    let pick_window = |widths: &[usize]| match tab_window(widths, chosen, room.saturating_sub(brand.content.width())) {
        Some(window) => (true, Some(window)),
        None => (false, tab_window(widths, chosen, room)),
    };
    let (mut named, mut window) = pick_window(&widths);
    if app.icons_on() {
        let plain = format_tabs(false);
        let plain_widths: Vec<usize> = plain.iter().map(|(name, _)| name.width()).collect();
        let (plain_named, plain_window) = pick_window(&plain_widths);
        let all_plain = plain_window == Some((0, plain_widths.len()));
        let all_icons = window == Some((0, widths.len()));
        if (all_plain && !all_icons) || (window.is_none() && plain_window.is_some()) {
            names = plain;
            widths = plain_widths;
            named = plain_named;
            window = plain_window;
        }
    }
    let mut spans = if named { vec![brand] } else { Vec::new() };
    let mut places = Vec::new();
    let mut x = area.x.saturating_add(spans.iter().map(|span| span.content.width() as u16).sum());
    let (first, end) = window.unwrap_or_else(|| chosen.map_or((0, 0), |at| (at, at + 1)));
    if first > 0 && window.is_some() {
        spans.push(Span::styled("‹", look.dim));
        x = x.saturating_add(1);
    }
    for (at, (name, shown)) in names.into_iter().enumerate().take(end).skip(first) {
        // Not even the chosen tab alone fits: its name is cut, as any text that is too long.
        let name = if window.is_none() { fit(&name, room) } else { name };
        places.push((Rect::new(x, area.y, name.width() as u16, 1), at));
        x = x.saturating_add(name.width() as u16);
        spans.push(Span::styled(name, if shown { look.chosen } else { look.dim }));
    }
    if end < widths.len() && window.is_some() {
        spans.push(Span::styled("›", look.dim));
    }
    app.pointer.map.tabs = places.into_iter().map(|(rect, at)| (crate::app::area_of(rect), at)).collect();
    if let Some(name) = queue {
        spans.push(Span::styled(name, look.chosen));
        let total = app.queue_total();
        if !total.is_empty() {
            spans.push(Span::styled(format!("  {total}"), look.dim));
        }
    }
    if !app.filter_text.is_empty() {
        spans.push(Span::styled(format!("  {}", crate::lang::translate(&format!("filter {}", app.filter_text))), look.accent));
    }
    frame.render_widget(Line::from(spans), area);
}

fn page(frame: &mut Frame, app: &mut App, look: &Look, body: Rect) {
    if let Some(tile) = shelves::wanted(app, body) {
        shelves::draw(frame, app, look, body, tile);
        return menu(frame, app, look, body);
    }
    let mut list = body;
    // The cover is as tall as the page and never more than half of it.
    let (cell_w, cell_h) = app.gallery.kind().cell();
    let rows = body.height.saturating_sub(2);
    let square = (u32::from(rows) * u32::from(cell_h) / u32::from(cell_w.max(1))) as u16;
    let columns = square.min(body.width / 2 - 2);
    let art = !matches!(app.gallery.kind(), crate::art::Kind::Off);
    // `:source word` names where each row comes from in a column of its own; under 100 cells that column, the
    // title and the artist need the whole width, so the cover is left out there. An icon takes three cells
    // and gives the cover back at every width.
    let crowded = !app.lyrics && body.width < 100 && app.tabs.current().screen == Screen::Search && app.source_show() == crate::config::SourceShow::Word;
    let side_empty = app.is_mix_page() && !app.lyrics && app.beside().0.is_empty();
    if body.width >= BESIDE_FROM && rows >= 6 && (art || app.lyrics) && !crowded && !side_empty {
        list.width = body.width - columns - 2;
        let side = Rect::new(list.right() + 1, body.y, columns, body.height);
        if app.lyrics { lyrics(frame, app, look, side) } else { cover(frame, app, look, side, rows) }
    } else if app.lyrics {
        return lyrics(frame, app, look, body);
    }
    rows_of(frame, app, look, list);
    menu(frame, app, look, list);
}

fn picture(frame: &mut Frame, app: &mut App, path: &str, area: Rect) -> Option<Rect> {
    picture_top(frame, app, path, area, area.height)
}

/// The upper `lines` of the picture that fills `area`: a cover that the lower edge of the page cuts.
fn picture_top(frame: &mut Frame, app: &mut App, path: &str, area: Rect, lines: u16) -> Option<Rect> {
    let at = app.gallery.get(path, area.width, area.height)?.draw_top(area, lines, frame.buffer_mut());
    app.drawn.push((path.to_string(), at));
    Some(at)
}

fn cover(frame: &mut Frame, app: &mut App, look: &Look, area: Rect, rows: u16) {
    let (path, title, under) = app.beside();
    let room = Rect { height: rows, ..area };
    // What stands here belongs to a live station, not to a record.
    let station = app.now.live && (app.queue.is_some() || app.lyrics);
    let bottom = match picture(frame, app, &path, room) {
        Some(at) => at.bottom(),
        None if path.is_empty() && station => {
            big_radio::draw(frame, app, look, room);
            room.bottom()
        }
        None => {
            // A file that turned out to be no picture says so too: the place is not kept for something on its way.
            let none = path.is_empty() || !station && app.gallery.missing(&path, room.width, room.height);
            let word = if none && !title.is_empty() { crate::lang::translate("no cover") } else { String::new() };
            frame.render_widget(Line::styled(word, look.dim).centered(), Rect { y: room.y + room.height / 2, height: 1, ..room });
            room.bottom()
        }
    };
    let text = Rect { y: bottom, height: (area.bottom() - bottom).min(2), ..area };
    // On a record's own page the sign of its source stands before the artist (#244).
    let at = app.tabs.current();
    let origin = (app.source_show() == crate::config::SourceShow::Icon && at.screen == Screen::Album && app.queue.is_none() && !app.lyrics && !under.is_empty() && area.width >= 12).then(|| app.album_from(at.id));
    let taken = if origin.is_some() { signs::WIDTH } else { 0 };
    // A screen reader gets the word, once, and no sign.
    let under = if app.reader.on && at.screen == Screen::Album && app.queue.is_none() && !app.lyrics && !under.is_empty() {
        let origin = app.album_from(at.id);
        format!("{under} · {}", word_of(&origin, &app.api.t("Library").to_lowercase()))
    } else { under };
    let under = fit(&under, under.width().min(usize::from(area.width) - taken));
    let left = (usize::from(area.width) / 2).saturating_sub((taken + under.width()) / 2);
    let lines = vec![Line::styled(fit(&title, title.width().min(area.width.into())), Modifier::BOLD).centered(), Line::styled(format!("{}{under}", " ".repeat(left + taken)), look.dim)];
    frame.render_widget(Paragraph::new(lines), text);
    if let (Some(origin), true) = (origin, text.height > 1) { signs::draw(frame, app, &origin, text.x + left as u16, text.y + 1, false); }
}

/// Whether the songs of an album page have more than one artist.
fn several_artists(rows: &Rows) -> bool {
    let Rows::Mixed(items) = rows else { return false };
    let mut artists = items.iter().filter_map(|i| if let Item::Track { row, .. } = i { Some(row.artist.as_str()) } else { None });
    artists.next().is_some_and(|first| artists.any(|a| a != first))
}

/// What a record's row on the page of the artist `own` says under its title: nothing for their own name, the rest of
/// it ("2 folders") when the copies were joined, another artist's name whole (a guest, a compilation).
fn other_artist(shown: &str, own: &str) -> String {
    if shown == own {
        return String::new();
    }
    shown.strip_prefix(own).and_then(|rest| rest.strip_prefix(" · ")).unwrap_or(shown).to_string()
}

fn rows_of(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) {
    app.room = usize::from(area.height);
    app.remote_queue_follow();
    let (height, width) = (usize::from(area.height), usize::from(area.width));
    let numbered = app.queue.is_none() && app.tabs.current().screen == Screen::Album;
    let playing = app.now.path.clone();
    let (scanning, screen) = (app.scan.clone(), app.tabs.current().screen);
    let no_playlists = crate::lang::translate(&app.api.t("No playlists yet. Press c, or type :playlist new and a name, to make one."));
    // The queue lies over the page of the tab: that page's own sentence is not about it.
    let no_queue = app.queue.is_some().then(|| crate::lang::translate(&app.api.t("The queue is empty. Press a on a song or a record to add it.")));
    let still = app.pointer.still;
    let reads = app.reader.on;
    let icons_on = app.icons_on();
    let playing_word = crate::lang::translate(&app.api.t("Playing"));
    let discover_word = crate::lang::translate(&app.api.t("Discover"));
    let favorite_word = crate::lang::translate(&app.api.t("Favorite"));
    // On an artist's page their name is said once, by the tab, and not on every row (#307).
    let artist = if screen == Screen::Artist && app.queue.is_none() { app.tabs.current().key.clone() } else { String::new() };
    let page = app.page();
    let count = page.rows.len();
    // A record whose songs have several artists names the artist on each row (#204).
    let several = numbered && several_artists(&page.rows);
    let said = match &page.rows {
        Rows::Loading => Some(crate::lang::translate("Reading the library…")),
        Rows::Failed(why) => Some(crate::lang::translate(why)),
        rows if rows.is_empty() && no_queue.is_some() => no_queue,
        rows if rows.is_empty() && !scanning.is_empty() => Some(crate::lang::translate(&format!("Reading your music: {scanning}"))),
        rows if rows.is_empty() && matches!(screen, Screen::Albums | Screen::Artists | Screen::Tracks | Screen::Library) =>
            Some(crate::lang::translate(&chilpa_i18n::t("No music yet. Four ways to start: add a folder (:add ~/Music), add a server (:servers), add a plugin (:plugins), or play a radio (:radio)."))),
        rows if rows.is_empty() && screen == Screen::PlaylistManager => Some(no_playlists.clone()),
        rows if rows.is_empty() => Some(crate::lang::translate("Nothing here")),
        _ => None,
    };
    if let Some(said) = said {
        app.reader.message = true;
        // The sentence says what to do next, so it goes on in the next line and is not cut.
        let place = Rect { x: area.x + 1, width: area.width.saturating_sub(1), height: area.height.min(4), ..area };
        frame.render_widget(Paragraph::new(said).style(look.dim).wrap(ratatui::widgets::Wrap { trim: true }), place);
        if place.width > 0 && place.height > 0 {
            focus(frame, Rect { height: 1, ..area });
        }
        return;
    }
    // The cursor stays two rows off the edges, and a heading over the first
    // row stays with it.
    let margin = if still { 0 } else { 2.min(height.saturating_sub(1) / 2) };
    // Told as text, every scrolled line would be read again: the screen reader mode turns whole pages.
    let top = if reads { page.cursor / height.max(1) * height.max(1) } else { page.top.min(page.cursor.saturating_sub(margin)).max((page.cursor + margin + 1).min(count).saturating_sub(height)) };
    page.top = top;
    let cursor = page.cursor;
    app.pointer.map.list = Some(chilpa_chiltuipa_mouse::List { area: crate::app::area_of(area), first: top, count });
    // A search says where each row comes from, in a column of its own: the library or the source's name (#244).
    let library_word = app.api.t("Library").to_lowercase();
    let show = app.source_show();
    let names: Vec<String> = if screen == Screen::Search && show == crate::config::SourceShow::Word {
        let items = match &app.page().rows { Rows::Mixed(items) => items.clone(), _ => Vec::new() };
        items.iter().filter_map(|item| origin_of(app, item)).map(|origin| word_of(&origin, &library_word)).collect()
    } else { Vec::new() };
    let (shown, label_width) = if show == crate::config::SourceShow::Word { self::source_label::column(&names, width) } else { (Vec::new(), 0) };
    // `:source icon`: two cells and a space before the title of every row of a search that has a source.
    let signs = show == crate::config::SourceShow::Icon && screen == Screen::Search;
    let mut labels = shown.into_iter();
    let by_name: Vec<(String, String)> = names.iter().cloned().zip(labels.by_ref()).collect();
    let marked = app.marked_rows();
    let marked_word = crate::lang::translate(&app.api.t("Marked"));
    for line in 0..height.min(count - top) {
        let at = top + line;
        let Some(item) = app.item(at) else { continue };
        let label = if label_width > 0 { origin_of(app, &item).map(|origin| word_of(&origin, &library_word)).and_then(|name| by_name.iter().find(|(n, _)| *n == name).map(|(_, s)| s.clone())) } else { None };
        let row = Rect::new(area.x, area.y.saturating_add(line as u16), area.width, 1);
        let left;
        let (mut mark, mut under, mut right) = (" ", String::new(), String::new());
        let mut explained = false;
        let mut sourced = false;
        let origin = if show == crate::config::SourceShow::Word || screen != Screen::Search { None } else { origin_of(app, &item) };
        let mut style = Style::new();
        match item {
            Item::Heading(name) => {
                let name = crate::lang::translate(&name);
                let heading = if screen == Screen::Home && name == discover_word {
                    page_icons::prefix_if_fits(PageIcon::Discover, icons_on, &name, width.saturating_sub(1))
                } else {
                    name
                };
                frame.render_widget(Line::styled(fit(&format!(" {heading}"), width), look.accent.add_modifier(Modifier::BOLD)), row);
                continue;
            }
            Item::Album(album) => {
                let word = crate::lang::translate(&app.block_word(&album.artist, Some(&album.title)));
                let year = album.year.map(|y| y.to_string()).unwrap_or_default();
                if artist.is_empty() {
                    (left, under) = (album.title, album.artist);
                    right = year;
                } else {
                    // The number of songs stands where the other lists have their numbers; it is what the library
                    // has read with the record, so no row reads more for it.
                    let count = album.track_count;
                    let songs = if count > 0 { crate::lang::translate(&app.api.tf("{} song", "{} songs", count as i64, &[&count.to_string()])) } else { String::new() };
                    (left, under) = (album.title, other_artist(&album.artist, &artist));
                    right = [songs, year].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  ");
                }
                if !word.is_empty() { right = format!("{word}  {right}"); }
            }
            Item::Found { album, why } => {
                // Told as one sentence in the screen reader mode: "Discover. Title, Artist. Why."
                if reads {
                    let artist = if album.artist.trim().is_empty() { crate::lang::t("Unknown artist") } else { album.artist };
                    left = format!("{}. {}, {artist}. {}.", discover_word, album.title, why);
                } else {
                    (left, under) = (album.title, if album.artist.is_empty() { why } else { format!("{} · {why}", album.artist) });
                    explained = true;
                    right = album.year.map(|y| y.to_string()).unwrap_or_default();
                }
            }
            Item::Artist(artist) => {
                left = artist.name;
                right = crate::lang::translate(&app.api.tf("{} album", "{} albums", artist.album_count as i64, &[&artist.album_count.to_string()]));
                let word = crate::lang::translate(&app.block_word(&left, None));
                if !word.is_empty() { right = format!("{word}  {right}"); }
            }
            Item::Track { .. } | Item::Pick { .. } => {
                let (track, why) = match item {
                    Item::Pick { row, why } => (row, why),
                    Item::Track { row, .. } => (row, String::new()),
                    _ => continue,
                };
                if track.path == playing { mark = "▶"; }
                left = if numbered && track.number > 0 { format!("{:>2}  {}", track.number, track.title) } else { track.title };
                if !numbered || several { under = track.artist; }
                // Why the song is in a Song Swarm, in words beside the artist; the format gives way to it.
                explained = !why.is_empty();
                if explained { under = if under.is_empty() { why } else { format!("{under} · {why}") }; }
                // Why it does not play comes first, and the format gives way to it too: a narrow window cuts off the end.
                if !track.available {
                    style = look.dim;
                    let missing = not_playable(&track.path);
                    under = if under.is_empty() { missing } else { format!("{missing} · {under}") };
                    explained = true;
                }
                let heart = if app.favorite(track.id) { if reads { "♥, " } else { "♥ " } } else { "" };
                let stars = if reads { app.stars_said(track.id) } else { app.stars(track.id).compact() };
                let stars = if stars.is_empty() { stars } else { format!("{stars} ") };
                right = format!("{stars}{heart}{}  {:>5}", if width >= 44 && !explained { track.quality.brief() } else { String::new() }, clock(track.duration_ms));
                if reads {
                    right = right.replace('♥', &favorite_word);
                    if track.path == playing { right = format!("{playing_word}  {right}"); }
                    if marked.contains(&at) { right = format!("{marked_word}  {right}"); }
                }
            }
            Item::Playlist { name, detail, .. } | Item::Smart { name, detail, .. } | Item::Weekly { name, detail, .. } => {
                left = name;
                right = detail;
            }
            Item::Silent(rows) => {
                left = format!("▸ {}", app.silent_label(&rows));
                right = clock(rows.iter().map(|row| row.duration_ms).sum());
            }
            Item::Waiting(text) => {
                left = crate::lang::translate(&text);
                style = look.dim;
            }
            Item::More { label, .. } => {
                left = format!("  {}", crate::lang::translate(&label));
                style = look.accent.add_modifier(Modifier::BOLD);
            }
            Item::Edition { label, detail, .. } => {
                left = label;
                right = detail;
            }
            Item::Begin { key, label } => {
                left = format!("{key}  {}", crate::lang::translate(&label));
            }
            Item::Source { title, detail, playable, .. } => {
                sourced = true;
                (left, under) = (title, detail);
                if !playable { style = look.dim; }
            }
            Item::Hit { title, detail, playable, .. } => {
                sourced = true;
                (left, under) = (title, detail);
                if !playable { style = look.dim; }
            }
        }
        // A screen reader hears where the row is: its group, its place in it and how many the group has.
        if reads && screen == Screen::Search {
            if let Rows::Mixed(items) = &app.page().rows {
                if let Some((group, place, of)) = crate::app::found_place(items, at) {
                    right = format!("{}  {right}", crate::lang::tf("{} {} of {}", "{} {} of {}", 1, &[&group, &place.to_string(), &of.to_string()]));
                }
            }
        }
        // No word at the right: the row under the cursor names its source in its own detail.
        if let (true, Some(origin)) = (at == cursor, &origin) {
            let name = word_of(origin, &library_word);
            under = if under.is_empty() { name } else { format!("{under} · {name}") };
        }
        let sign_width = if signs && origin.is_some() { signs::WIDTH } else { 0 };
        let room = width.saturating_sub(3 + right.width() + 1 + label_width + sign_width);
        // On such a page the artist keeps a third of the room (at least 10 cells) while the title is longer.
        let kept = if explained && room >= 24 { (under.width() + 2).min(room / 2) } else if (several || sourced) && !under.is_empty() && room >= 24 { (under.width() + 2).min((room / 3).max(10)) } else { 0 };
        let name = left.width().min(room - kept);
        let rest = room.saturating_sub(name);
        let under = if rest > 6 && !under.is_empty() { format!("  {}", fit(&under, rest - 2)) } else { " ".repeat(rest) };
        let (style, dim) = if at == cursor { (look.chosen, look.chosen) } else { (style, look.dim) };
        // The terminal's cursor stands on the title and never covers the sign.
        if at == cursor { focus(frame, Rect { x: row.x + sign_width as u16, width: row.width.saturating_sub(sign_width as u16), ..row }); }
        let pad = " ".repeat(sign_width);
        frame.render_widget(Line::from(vec![
            Span::styled(format!("{mark}{}", if marked.contains(&at) { "*" } else { " " }), if at == cursor { style } else { look.accent }),
            Span::styled(pad, style),
            Span::styled(fit(&left, name), style),
            Span::styled(under, dim),
            Span::styled(format!(" {right} "), dim),
            Span::styled(if label_width > 0 { fit(&label.unwrap_or_default(), label_width) } else { String::new() }, dim),
        ]), row);
        if let (true, Some(origin)) = (signs, &origin) { signs::draw(frame, app, origin, row.x + 2, row.y, at == cursor); }
    }
}

fn lyrics(frame: &mut Frame, app: &App, look: &Look, area: Rect) {
    let height = usize::from(area.height);
    if app.lyric_lines.is_empty() {
        frame.render_widget(Line::styled(crate::lang::translate("No lyrics"), look.dim).centered(), Rect { y: area.y + area.height / 2, height: 1, ..area });
        return;
    }
    let at = app.lyric_at.max(0) as usize;
    let top = at.saturating_sub(height / 2);
    let lines: Vec<Line> = app.lyric_lines.iter().enumerate().skip(top).take(height)
        .map(|(i, text)| Line::styled(fit(text, area.width.into()), if i as i32 == app.lyric_at { look.accent.add_modifier(Modifier::BOLD) } else { look.dim })).collect();
    frame.render_widget(Paragraph::new(lines), area);
}

/// Where the line of the progress starts in the text of the player, and how many cells it has.
fn bar_columns(app: &App, width: usize) -> (usize, usize) {
    let (at, end) = (clock((app.now.seconds * 1000.0) as u64), clock((app.now.total * 1000.0) as u64));
    (at.width() + 1, width.saturating_sub(at.width() + end.width() + 2))
}

fn progress(app: &App, look: &Look, width: usize) -> Line<'static> {
    if app.now.live {
        return Line::styled(crate::lang::translate(&chilpa_i18n::t("Live")), look.accent);
    }
    if app.reader.on {
        return Line::raw(format!("{} / {}", clock((app.reader.seconds * 1000.0) as u64), clock((app.now.total * 1000.0) as u64)));
    }
    let (at, end) = (clock((app.now.seconds * 1000.0) as u64), clock((app.now.total * 1000.0) as u64));
    let (_, room) = bar_columns(app, width);
    // Half a cell is the finest step both ends of the line can draw.
    let halves = if app.now.total > 0.0 { ((app.now.seconds / app.now.total).clamp(0.0, 1.0) * (room * 2) as f64) as usize } else { 0 };
    let mut done = "━".repeat(halves / 2);
    if halves % 2 == 1 { done.push('╸'); }
    let left = room.saturating_sub(done.width());
    Line::from(vec![Span::raw(format!("{at} ")), Span::styled(done, look.accent), Span::styled("─".repeat(left), look.dim), Span::raw(format!(" {end}"))])
}

/// The facade's verdict on the samples, with a sign that needs no color.
fn verdict(app: &App, look: &Look) -> Span<'static> {
    let v = &app.verdict;
    match v.status.as_str() {
        "unchanged" => Span::styled(format!("● {}", v.summary), look.good),
        "processed" => Span::styled(format!("◐ {}: {}", v.summary, v.processing), look.changed),
        "" | "idle" => Span::raw(""),
        _ => Span::styled(format!("○ {}", v.summary), look.dim),
    }
}

fn transport(app: &App) -> String {
    let volume = if app.volume.locked { crate::lang::translate("volume fixed") } else if app.volume.muted { crate::lang::translate("muted") } else { crate::lang::translate(&format!("volume {}%", app.volume.percent)) };
    // The timers come before the switches: on a narrow line the end is cut off.
    let mut parts = vec![volume];
    if app.now.loading { parts.push(crate::lang::translate(&chilpa_i18n::t("Loading…"))); }
    parts.extend(app.timers_text().into_iter().map(|s| crate::lang::translate(&s)));
    if app.shuffle { parts.push(crate::lang::translate("shuffle")); }
    if app.infinite_on() { parts.push(crate::lang::translate("infinite")); }
    match app.repeat {
        Repeat::Off => {}
        Repeat::All => parts.push(crate::lang::translate("repeat all")),
        Repeat::One => parts.push(crate::lang::translate("repeat one")),
    }
    let (place, songs) = app.queue_place();
    if app.now.count > 0 && songs > 0 { parts.push(format!("{place}/{songs}")); }
    if app.is_client() { parts.push(crate::lang::translate(&app.api.t("in the background"))); }
    parts.join(" · ")
}

fn sign(app: &App) -> &'static str {
    if !app.now.playing { "■" } else if app.now.paused { "‖" } else { "▶" }
}

fn player(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) {
    let rule = u16::from(!app.reader.on);
    if rule > 0 {
        frame.render_widget(Block::new().borders(Borders::TOP).border_style(look.dim), Rect { height: 1, ..area });
    }
    let mut text = Rect { y: area.y + rule, height: area.height - rule, ..area };
    let path = app.playing_artwork();
    if !app.reader.on && area.width >= 50 && !matches!(app.gallery.kind(), crate::art::Kind::Off) && !path.is_empty() {
        // A sixel picture that ends on the last line scrolls the screen.
        let height = THUMB.1 - u16::from(app.gallery.kind().lingers());
        picture(frame, app, &path, Rect { width: THUMB.0, height, ..text });
        text = Rect { x: text.x + THUMB.0, width: text.width - THUMB.0, ..text };
    }
    text = Rect { x: text.x + 1, width: text.width - 2, ..text };
    let width = usize::from(text.width);
    // Only the player's error and the trouble of an output are known to be errors. A notice may say that something went
    // well, so it has the plain colour, and says in words when something did not work (#223).
    let failed = if app.question_waits() { "" } else { app.now.error.as_str() };
    let said = [(failed, look.bad), (app.outputs_trouble.as_str(), look.bad), (app.notice.as_str(), Style::new()), (app.scan.as_str(), Style::new())];
    // The screen reader mode says these in a place of their own, once.
    let said = if app.reader.on { &said[3..] } else { &said[..] };
    let trouble = said.iter().find(|(words, _)| !words.is_empty()).map(|(words, style)| (words.to_string(), *style));
    let mut lines = vec![];
    let mut played = None;
    if app.now.path.is_empty() {
        lines.push(Line::styled(crate::lang::translate("Nothing playing"), look.dim));
        lines.push(Line::raw(""));
    } else {
        let radio_is = app.radio_active() || app.now.live;
        let radio_mark = if radio_is {
            if app.reader.on {
                crate::lang::translate(&chilpa_i18n::t("Radio, "))
            } else if app.icons_on() {
                format!("{} ", page_icons::sign(PageIcon::Radio))
            } else {
                "R ".to_string()
            }
        } else if app.play_running() && app.icons_on() {
            format!("{} ", page_icons::sign(PageIcon::SongSwarm))
        } else {
            String::new()
        };
        let title = if app.reader.on { format!("{}: {radio_mark}{}", crate::reader::state(app), app.now.title) } else { format!("{} {radio_mark}{}", sign(app), app.now.title) };
        let spoken = if app.reader.on && !radio_is { word_of(&app.playing_from(), &app.api.t("Library").to_lowercase()) } else { String::new() };
        let by = [&app.now.artist, &app.now.album, &spoken].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        // The sign of the source before the artist, where the line has room for both.
        let signed = !radio_is && app.source_show() == crate::config::SourceShow::Icon && title.width() + 2 + signs::WIDTH + 6 <= width;
        let taken = if signed { signs::WIDTH } else { 0 };
        if signed { played = Some((text.x + (title.width() + 2) as u16, text.y)); }
        let rest = width.saturating_sub(title.width() + 2 + taken);
        lines.push(Line::from(vec![
            Span::styled(fit(&title, title.width().min(width)), Modifier::BOLD),
            Span::styled(format!("  {}{}", " ".repeat(taken), fit(&by, rest)), look.dim),
        ]));
        lines.push(progress(app, look, width));
        if !app.now.live {
            let (start, room) = bar_columns(app, width);
            app.pointer.map.progress = Some(crate::app::area_of(Rect::new(text.x.saturating_add(start as u16), text.y.saturating_add(1), room as u16, 1))).filter(|bar| bar.width > 0);
        }
    }
    let (device, route) = app.device.clone();
    let device = if !app.casting_active() {
        chilpa_chiltuipa_outputs::output_label(&app.active_output_id(), &device)
    } else {
        device
    };
    let mut path = Vec::new();
    if app.now.playing {
        // Most important first: what is cut off on a narrow line is the route.
        let said = verdict(app, look);
        let source = format!("  {}", app.now.source);
        let left = width.saturating_sub(said.content.width() + source.width());
        path.push(said);
        path.push(Span::raw(source));
        path.push(Span::styled(fit(&format!(" → {}", if app.now.output.is_empty() { &route } else { &app.now.output }), left), look.dim));
    }
    lines.push(Line::from(path));
    let state = [transport(app), app.playing_marks()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    let rest = width.saturating_sub(state.width() + 2);
    let has_trouble = trouble.is_some();
    let (last, style) = trouble.map(|(w, s)| (crate::lang::translate_parts(&w), s)).unwrap_or_else(|| (format!("{device} · {}", crate::lang::translate_parts(&route)), look.dim));
    if app.question_waits() && !app.reader.on {
        // A question that waits comes first and alone: the rest of the line gives way, so it fits in 40 columns.
        lines.push(Line::styled(fit(&crate::lang::translate_parts(&app.notice), width), look.accent.add_modifier(Modifier::BOLD)));
    } else if !app.reader.on && !app.intro_line.is_empty() && !has_trouble {
        lines.push(Line::styled(fit(&crate::lang::translate_parts(&app.intro_line), width), look.accent));
    } else {
        lines.push(Line::from(vec![Span::raw(state), Span::styled(format!("  {}", fit(&last, rest)), style)]));
    }
    let at = lines.len().saturating_sub(1) as u16;
    frame.render_widget(Paragraph::new(lines), text);
    if let Some((x, y)) = played {
        let origin = app.playing_from();
        // Not known yet, or not to be told apart: nothing, not a question mark.
        if !matches!(&origin, Origin::Named { name, .. } if name.is_empty()) {
            signs::draw(frame, app, &origin, x, y, false);
        }
    }
    if app.question_waits() && !app.reader.on {
        // The prompt is what the listener is on; the next frame puts the cursor back on the row.
        frame.set_cursor_position((text.x, text.y + at.min(text.height.saturating_sub(1))));
    }
}

/// The cover as large as the window allows, and what plays.
fn immersive(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) {
    let (cell_w, cell_h) = app.gallery.kind().cell();
    let path = app.now.artwork.clone();
    let wide = u32::from(area.width) * u32::from(cell_w) * 10 > u32::from(area.height) * u32::from(cell_h) * 13;
    let can_draw_radio = app.now.live && path.is_empty() && !app.reader.on && {
        let probe = if wide {
            let columns = ((u32::from(area.height) * u32::from(cell_h) / u32::from(cell_w.max(1))) as u16).min(area.width.saturating_sub(26));
            Rect { width: columns, ..area }
        } else {
            let [art, _] = Layout::vertical([Constraint::Min(1), Constraint::Length(7)]).areas(area);
            art
        };
        big_radio::can_draw(app.gallery.kind(), app.config.theme, app.terminal.colors, probe)
    };
    let no_picture_live = app.now.live && path.is_empty() && !can_draw_radio;
    let (art, text) = if no_picture_live {
        (Rect::default(), Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area })
    } else if wide {
        let columns = ((u32::from(area.height) * u32::from(cell_h) / u32::from(cell_w.max(1))) as u16).min(area.width.saturating_sub(26));
        (Rect { width: columns, ..area }, Rect { x: area.x + columns + 2, width: area.width.saturating_sub(columns + 3), ..area })
    } else {
        let [art, text] = Layout::vertical([Constraint::Min(1), Constraint::Length(7)]).areas(area);
        (art, Rect { x: text.x + 1, width: text.width.saturating_sub(2), ..text })
    };
    let art = if !art.is_empty() && app.gallery.kind().lingers() { Rect { height: art.height - 1, ..art } } else { art };
    let drew_picture = !art.is_empty() && picture(frame, app, &path, art).is_some();
    if !drew_picture && !art.is_empty() && app.now.live && path.is_empty() {
        big_radio::draw(frame, app, look, art);
    }
    let width = usize::from(text.width);
    let one = |s: &str| fit(s, width);
    let route = match (app.now.source.is_empty(), app.now.output.is_empty()) {
        (true, true) => String::new(),
        (false, true) => app.now.source.clone(),
        (true, false) => app.now.output.clone(),
        (false, false) => format!("{} → {}", app.now.source, app.now.output),
    };
    let mut lines = vec![
        Line::styled(one(&app.now.title), Modifier::BOLD),
        Line::raw(one(&app.now.artist)),
    ];
    if !app.now.live || !app.now.album.is_empty() {
        lines.push(Line::styled(one(&app.now.album), look.dim));
    }
    if wide || no_picture_live {
        lines.push(Line::raw(""));
    }
    lines.push(progress(app, look, width));
    let verdict_span = verdict(app, look);
    if !verdict_span.content.is_empty() || !app.now.live {
        if wide || no_picture_live {
            lines.push(Line::raw(""));
        }
        lines.push(Line::from(verdict_span));
    }
    if !route.is_empty() || !app.now.live {
        lines.push(Line::styled(one(&route), look.dim));
    }
    lines.push(Line::styled(one(&transport(app)), look.dim));
    if wide || no_picture_live {
        let height = (lines.len() as u16).min(text.height);
        let text = Rect { y: text.y + (text.height - height) / 2, height, ..text };
        frame.render_widget(Paragraph::new(lines), text);
    } else {
        frame.render_widget(Paragraph::new(lines), text);
    }
}

fn sheet(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) {
    let Some(sheet) = &app.sheet else { return };
    let is_lyrics = app.lyricpage.as_ref().is_some_and(|l| l.is_title(&sheet.title));
    // Without words the page is a sentence and no list, which a screen reader reads with the page (#210).
    app.reader.message |= is_lyrics && app.lyricpage.as_ref().is_some_and(|l| l.is_message());
    let title = if is_lyrics {
        page_icons::prefix_if_fits(PageIcon::Lyrics, app.icons_on(), &sheet.title, usize::from(area.width).saturating_sub(2))
    } else {
        crate::lang::translate(&sheet.title)
    };
    let block = Block::new().borders(Borders::TOP).border_style(look.dim).title(format!(" {title} "));
    let inside = block.inner(area);
    frame.render_widget(block, area);
    let wide = sheet.lines.iter().map(|(key, _)| key.width()).max().unwrap_or(0).min(usize::from(area.width) / 2);
    let lines: Vec<Line> = sheet.lines.iter().skip(sheet.top).take(inside.height.into())
        .map(|(key, said)| {
            if key.is_empty() && sheet.lines.iter().any(|(k, _)| k.is_empty()) && !said.contains("  ") && !said.contains(':') {
                Line::styled(format!(" {said}"), look.accent.add_modifier(Modifier::BOLD))
            } else {
                Line::from(vec![Span::styled(format!("   {}", fit(key, wide)), look.accent), Span::raw(format!("  {said}"))])
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inside);
    // A screen reader follows the cursor: it sits on the sung line while one is marked.
    if let Some(at) = sheet.mark.and_then(|m| m.checked_sub(sheet.top)).filter(|at| *at < usize::from(inside.height)) {
        focus(frame, Rect::new(inside.x + 1, inside.y + at as u16, inside.width.saturating_sub(1), 1));
    } else if app.reader.on {
        // Without a sung line the cursor stands on the first visible line, so j and the arrows are spoken as a list.
        focus(frame, Rect::new(inside.x + 1, inside.y, inside.width.saturating_sub(1), 1));
    }
    app.room = usize::from(inside.height);
    app.columns = usize::from(inside.width);
}

fn menu(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) {
    let Some(menu) = &app.menu else { return };
    let key_width = menu.keys.iter().map(|k| k.width()).max().unwrap_or(0);
    let gap = if key_width > 0 { 2 } else { 0 };
    let icons_on = app.icons_on();
    let label = |act: &str, text: &str| {
        let text = crate::lang::translate(text);
        if act == "swarm" && icons_on {
            format!("{} {text}", page_icons::sign(PageIcon::SongSwarm))
        } else {
            text
        }
    };
    let width = (menu.entries.iter().map(|(act, text)| label(act, text).width()).max().unwrap_or(0) as u16 + 4 + (key_width + gap) as u16).min(area.width);
    let height = (menu.entries.len() as u16 + 2).min(area.height);
    // At the edge in the screen reader mode, where a row starts; at the pointer for a right click, clamped inside `area`.
    let at = if app.reader.on {
        Rect::new(area.x, area.y + (area.height - height) / 2, width, height)
    } else if let Some((px, py)) = menu.at {
        let x = px.clamp(area.x, area.right().saturating_sub(width));
        let y = py.clamp(area.y, area.bottom().saturating_sub(height));
        Rect::new(x, y, width, height)
    } else {
        Rect::new(area.x + (area.width - width) / 2, area.y + (area.height - height) / 2, width, height)
    };
    frame.render_widget(Clear, at);
    let block = Block::bordered().border_style(look.accent);
    let inside = block.inner(at);
    app.pointer.menu_area = Some(crate::app::area_of(at));
    app.pointer.menu_inside = Some(crate::app::area_of(inside));
    frame.render_widget(block, at);
    if app.reader.on {
        focus(frame, Rect { y: inside.y + menu.cursor as u16, height: 1, ..inside });
    }
    let lines: Vec<Line> = menu.entries.iter().enumerate()
        .map(|(i, (act, text))| {
            // The key stands at the right edge, after the words: a screen reader reads the name and then the key.
            let key = menu.keys.get(i).map_or("", String::as_str);
            let room = usize::from(inside.width).saturating_sub(key.width() + 1);
            let shown_text = if act == "swarm" && icons_on && label(act, text).width() < room.saturating_sub(1).max(1) {
                label(act, text)
            } else {
                crate::lang::translate(text)
            };
            let line = if key.is_empty() {
                format!(" {shown_text}")
            } else {
                let left = fit(&format!(" {shown_text}"), room.saturating_sub(1).max(1));
                format!("{left}{} {key}", " ".repeat(room.saturating_sub(1).saturating_sub(left.width())))
            };
            Line::styled(fit(&line, inside.width.into()), if i == menu.cursor { look.chosen } else { Style::new() })
        }).collect();
    frame.render_widget(Paragraph::new(lines), inside);
}

fn command(frame: &mut Frame, app: &App, look: &Look, area: Rect, over: Rect) {
    let Some(line) = &app.command else { return };
    let before = app.focus().command_column.unwrap_or(0);
    let mut spans = vec![Span::styled(":", look.accent), Span::raw(line.text.clone())];
    if !line.error.is_empty() {
        spans.push(Span::styled(format!("  {}", crate::lang::translate(&line.error)), look.bad));
    } else if !line.hint.is_empty() {
        spans.push(Span::styled(format!("  {}", crate::lang::translate(&line.hint)), look.dim));
    }
    frame.render_widget(Line::from(spans), area);
    frame.set_cursor_position((area.x + 1 + before.min(area.width.saturating_sub(2)), area.y));
    // The first few times a search is typed, one quiet line names the words that narrow it.
    let hint = line.error.is_empty() && app.search_hints <= 3 && line.text.trim_start_matches(':').starts_with("search") && area.y > over.y;
    if hint {
        let at = Rect { y: area.y - 1, height: 1, ..area };
        frame.render_widget(Clear, at);
        frame.render_widget(Line::styled(fit(&crate::lang::translate(&app.api.t("Narrow it: artist:  song:  album:  genre:  year:  or a source's name, then the words. Tab completes")), at.width.into()), look.dim), at);
    }
    // Six, as the desktop shows, over the list and never over a cover.
    let first = line.choice.map_or(0, |at| at.saturating_sub(5));
    let choices: Vec<Line> = line.choices.iter().enumerate().skip(first).take(6)
        .map(|(i, text)| Line::styled(fit(&format!(" :{text}"), 36), if Some(i) == line.choice { look.chosen } else { look.dim })).collect();
    let height = (choices.len() as u16).min(over.height.saturating_sub(u16::from(hint)));
    if line.error.is_empty() && height > 0 && !app.reader.on {
        let at = Rect { y: over.bottom() - height - u16::from(hint), height, width: 36.min(over.width), x: over.x };
        frame.render_widget(Clear, at);
        frame.render_widget(Paragraph::new(choices), at);
    }
}

/// Where a row of a search comes from; None for a heading and for what stands under another row.
fn origin_of(app: &mut App, item: &Item) -> Option<Origin> {
    match item {
        Item::Source { source, id, icon, .. } | Item::Hit { source, id, icon, .. } => (!source.is_empty()).then(|| app.server_origin(Origin::Named { name: source.clone(), id: id.clone(), icon: icon.clone() })),
        Item::Playlist { from: Some((name, id)), .. } => Some(app.server_origin(Origin::Named { name: name.clone(), id: id.clone(), icon: String::new() })),
        Item::Heading(_) | Item::More { .. } | Item::Silent(_) | Item::Edition { .. } | Item::Begin { .. } => None,
        Item::Album(album) => Some(app.album_from(album.id)),
        Item::Track { row, .. } => Some(app.album_from(row.album_id)),
        _ => Some(Origin::Library),
    }
}

/// The same as a word: the library's, or the source's name.
fn word_of(origin: &Origin, library: &str) -> String {
    match origin { Origin::Library => library.to_string(), Origin::Named { name, .. } => name.clone() }
}

/// What the terminal can show of a sign.
pub(crate) fn signs_can(app: &App) -> crate::source_sign::Can { signs::can(app) }

/// The tabs `first..end` that fit in `room` cells with the mark of each end that has more (one cell each): as many as
/// fit from the first tab, or, when the chosen one is not among them, the chosen one last with as many before it as
/// fit. None when the chosen tab and its marks do not fit at all.
fn tab_window(widths: &[usize], chosen: Option<usize>, room: usize) -> Option<(usize, usize)> {
    let count = widths.len();
    let cost = |first: usize, end: usize| widths[first..end].iter().sum::<usize>() + usize::from(first > 0) + usize::from(end < count);
    let mut end = 0;
    while end < count && cost(0, end + 1) <= room {
        end += 1;
    }
    match chosen.filter(|at| *at >= end && *at < count) {
        Some(at) => {
            let mut first = at;
            while first > 0 && cost(first - 1, at + 1) <= room {
                first -= 1;
            }
            (cost(first, at + 1) <= room).then_some((first, at + 1))
        }
        None => (cost(0, end) <= room).then_some((0, end)),
    }
}

#[cfg(test)]
mod tests {
    use super::{fit, other_artist, pieces, tab_window};

    #[test]
    fn an_artists_page_names_only_another_artist_on_a_row() {
        assert_eq!(other_artist("Both Band", "Both Band"), "");
        assert_eq!(other_artist("Both Band · 2 folders", "Both Band"), "2 folders", "what is said of the copies stays");
        assert_eq!(other_artist("Various Artists", "Both Band"), "Various Artists");
        assert_eq!(other_artist("Both Band and Guest", "Both Band"), "Both Band and Guest", "a duo is another artist");
    }

    #[test]
    fn a_row_of_tabs_keeps_whole_tabs_and_the_chosen_one() {
        let widths = [6, 8, 9, 8];
        assert_eq!(tab_window(&widths, Some(0), 31), Some((0, 4)), "all of them, no marks");
        assert_eq!(tab_window(&widths, Some(0), 29), Some((0, 3)), "three and the mark on the right");
        assert_eq!(tab_window(&widths, Some(3), 29), Some((1, 4)), "the chosen last, a mark on the left");
        assert_eq!(tab_window(&widths, Some(2), 9), None, "the chosen tab and its two marks need 11");
        assert_eq!(tab_window(&widths, Some(2), 11), Some((2, 3)));
        assert_eq!(tab_window(&widths, None, 15), Some((0, 2)), "the queue is chosen: from the first tab");
        assert_eq!(tab_window(&[], None, 0), Some((0, 0)));
    }

    #[test]
    fn the_placeholder_of_a_picture_is_not_text_from_outside() {
        assert_eq!(fit("a\u{10EEEE}b", 4), "ab  ", "a title cannot carry a picture's cell");
        assert_eq!(pieces("\u{10EEEE}\u{10EEEE}").len(), 0);
    }

    #[test]
    fn text_fills_its_columns_whatever_its_width() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("夜の庭園", 5), "夜の…", "two columns a sign");
        assert_eq!(fit("夜の庭園", 6), "夜の… ");
        assert_eq!(fit("가나다라마", 5), "가나…", "Hangul syllables take two columns each");
        assert_eq!(fit("가나다라마", 6), "가나… ", "an even cut leaves a single trailing space");
        assert_eq!(fit("가나다", 8), "가나다  ", "padding counts display columns, not chars");
        assert_eq!(fit("a\u{1b}[31mb", 8), "a[31mb  ", "a tag cannot steer the terminal");
    }
}

