//! Draws the radio stations page. What the page means is in the caller;
//! this only puts it in cells.
//!
//! Invariants: the terminal cursor sits on the selected row or in the field
//! being typed in (a screen reader follows it); every text comes through the
//! caller's `fit`; the playing station is named in words when a screen
//! reader is on, never by a sign alone.

use chilpa_chiltuipa_radio::Station;
use ratatui::{
    layout::Rect,
    style::Style,
    text::Line,
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

/// The three looks the page uses.
pub struct Looks {
    pub accent: Style,
    pub dim: Style,
    pub chosen: Style,
}

/// Which part of the page is drawn.
pub enum Mode<'a> {
    List,
    ConfirmRemove,
    Rename { text: &'a str, at: usize },
    AddUrl { text: &'a str, at: usize },
    SearchForm { name: &'a str, country: &'a str, genre: &'a str, field: usize, at: usize },
    SearchResults { head: &'a str, rows: &'a [Station], cursor: usize, top: usize, busy: bool },
}

/// Everything the drawing needs that is not a look.
pub struct View<'a> {
    pub title: &'a str,
    pub notice: &'a str,
    pub question: &'a str,
    pub asking: bool,
    pub mode: Mode<'a>,
    pub stations: &'a [Station],
    pub cursor: usize,
    pub top: usize,
    pub active_url: Option<&'a str>,
    pub reader: bool,
    pub directory_host: &'a str,
}

/// Draws the page into `area`; returns the list area for mouse hit testing.
pub fn draw(frame: &mut Frame, area: Rect, view: &View<'_>, looks: &Looks, fit: fn(&str, usize) -> String) -> Rect {
    let block = Block::new().borders(Borders::TOP).border_style(looks.dim).title(format!(" {} ", view.title));
    let mut list = block.inner(area);
    frame.render_widget(block, area);

    let (said, style) = if view.asking {
        (view.question, looks.accent)
    } else {
        (view.notice, looks.dim)
    };
    if !said.is_empty() && list.height > 1 && list.width > 0 {
        let lines = wrap_lines(said, usize::from(list.width), style, fit);
        let height = (lines.len() as u16).clamp(1, (list.height / 2).max(1));
        list.height -= height;
        frame.render_widget(Paragraph::new(lines), Rect { y: list.bottom(), height, ..list });
    }

    match view.mode {
        Mode::SearchForm { .. } => {
            draw_search_form(frame, looks, list, view, fit);
            list
        }
        Mode::SearchResults { .. } => draw_search_results(frame, looks, list, view, fit),
        Mode::Rename { text, at } => {
            draw_prompt(frame, looks, list, &chilpa_chiltuipa_lang::t("Rename station:"), text, at, fit);
            list
        }
        Mode::AddUrl { text, at } => {
            draw_prompt(frame, looks, list, &chilpa_chiltuipa_lang::t("Add station address (http or https):"), text, at, fit);
            list
        }
        Mode::List | Mode::ConfirmRemove => {
            draw_saved_list(frame, looks, list, view, view.stations, fit, true);
            list
        }
    }
}

fn draw_prompt(frame: &mut Frame, looks: &Looks, area: Rect, label: &str, text: &str, at: usize, fit: fn(&str, usize) -> String) {
    let width = usize::from(area.width);
    if area.height == 0 {
        return;
    }
    frame.render_widget(Line::styled(fit(&format!(" {label}"), width), looks.accent), Rect { height: 1, ..area });
    if area.height > 1 {
        let line_area = Rect { y: area.y + 1, height: 1, ..area };
        frame.render_widget(Line::raw(fit(&format!(" {text}"), width)), line_area);
        let col = text[..at.min(text.len())].width().min(width.saturating_sub(2)) as u16;
        frame.set_cursor_position((line_area.x + 1 + col, line_area.y));
    }
}

/// Computes the first visible row index for a station list or search results list.
/// Screen reader mode turns whole pages (`cursor / height * height`) so scrolled lines are not re-read.
pub fn list_top(cursor: usize, top: usize, count: usize, height: usize, reader: bool) -> usize {
    let height = height.max(1);
    if count == 0 {
        return 0;
    }
    let cursor = cursor.min(count - 1);
    if reader {
        cursor / height * height
    } else {
        top.min(cursor).max((cursor + 1).saturating_sub(height)).min(count.saturating_sub(height))
    }
}

fn draw_search_form(frame: &mut Frame, looks: &Looks, area: Rect, view: &View<'_>, fit: fn(&str, usize) -> String) {
    let Mode::SearchForm { name, country, genre, field, at } = view.mode else { return };
    let width = usize::from(area.width);
    let who = chilpa_chiltuipa_lang::t_args(" Search asks Radio Browser ({}) only when you press Enter.", &[view.directory_host]);
    let lines = [
        (chilpa_chiltuipa_lang::t("Name"), name),
        (chilpa_chiltuipa_lang::t("Country"), country),
        (chilpa_chiltuipa_lang::t("Kind / tag"), genre),
    ];
    let labels: Vec<String> = lines.iter().map(|(label, _)| format!("{label}:")).collect();
    let label_width = labels.iter().map(|label| label.width()).max().unwrap_or(0);
    if area.height > 0 {
        frame.render_widget(Line::styled(fit(&who, width), looks.dim), Rect { height: 1, ..area });
    }
    for (idx, (lbl, (_, val))) in labels.iter().zip(lines.iter()).enumerate() {
        let y = area.y.saturating_add(2 + idx as u16);
        if y >= area.bottom() {
            break;
        }
        let chosen = idx == field;
        let row = Rect::new(area.x, y, area.width, 1);
        let pad = " ".repeat(label_width.saturating_sub(lbl.width()));
        let prefix_text = format!("{} {lbl}{pad} ", if chosen { ">" } else { " " });
        let prefix = prefix_text.width();
        let text = format!("{prefix_text}{val}");
        frame.render_widget(Line::styled(fit(&text, width), if chosen { looks.chosen } else { Style::new() }), row);
        if chosen {
            let col = (prefix + val[..at.min(val.len())].width()).min(width.saturating_sub(1)) as u16;
            frame.set_cursor_position((row.x + col, row.y));
        }
    }
    let help_y = area.y.saturating_add(6);
    if help_y < area.bottom() {
        frame.render_widget(Line::styled(fit(&format!(" {}", chilpa_chiltuipa_lang::t("Tab next field · Enter search · Esc back")), width), looks.dim), Rect::new(area.x, help_y, area.width, 1));
    }
}

fn draw_search_results(frame: &mut Frame, looks: &Looks, mut area: Rect, view: &View<'_>, fit: fn(&str, usize) -> String) -> Rect {
    let Mode::SearchResults { head, rows, busy, .. } = view.mode else { return area };
    let width = usize::from(area.width);
    if area.height > 1 {
        frame.render_widget(Line::styled(fit(head, width), looks.dim), Rect { height: 1, ..area });
        area.y += 1;
        area.height -= 1;
    }
    if busy {
        if area.height > 0 && area.width > 0 {
            frame.set_cursor_position((area.x, area.y));
        }
        frame.render_widget(Line::styled(fit(&format!(" {}", chilpa_chiltuipa_lang::t("Searching…")), width), looks.dim), Rect { height: 1, ..area });
        return area;
    }
    draw_saved_list(frame, looks, area, view, rows, fit, false);
    area
}

fn draw_saved_list(
    frame: &mut Frame,
    looks: &Looks,
    list: Rect,
    view: &View<'_>,
    items: &[Station],
    fit: fn(&str, usize) -> String,
    saved: bool,
) {
    let height = usize::from(list.height).max(1);
    let width = usize::from(list.width);
    if items.is_empty() {
        let empty = if saved {
            chilpa_chiltuipa_lang::t("No saved stations yet. Press A to add an address, a to save the playing station, or s to search.")
        } else {
            chilpa_chiltuipa_lang::t("No stations found. Press s to search again or Esc to go back.")
        };
        if list.height > 0 && list.width > 0 {
            let lead = if empty.is_empty() { String::new() } else { format!(" {empty}") };
            let lines = wrap_lines(&lead, width, looks.dim, fit);
            frame.set_cursor_position((list.x, list.y));
            frame.render_widget(Paragraph::new(lines), list);
        }
        return;
    }
    let cursor = if saved { view.cursor } else if let Mode::SearchResults { cursor, .. } = view.mode { cursor } else { 0 };
    let top = if saved { view.top } else if let Mode::SearchResults { top, .. } = view.mode { top } else { 0 };
    let active_url = if saved { view.active_url } else { None };
    let cursor = cursor.min(items.len().saturating_sub(1));
    let top = list_top(cursor, top, items.len(), height, view.reader);
    let playing = chilpa_chiltuipa_lang::t("Playing");
    let lines: Vec<Line> = items
        .iter()
        .enumerate()
        .skip(top)
        .take(height)
        .map(|(at, station)| {
            let chosen = at == cursor;
            let active = active_url == Some(station.url.as_str());
            let mark = if active && !view.reader { "▶" } else if chosen { ">" } else { " " };
            let detail = station.detail();
            let host = if !saved && !station.name.is_empty() {
                chilpa_chiltuipa_radio::station_host(&station.url)
            } else {
                String::new()
            };
            let extra = [detail.as_str(), host.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut text = if extra.is_empty() {
                format!("{mark} {}", station.display_name())
            } else {
                format!("{mark} {}  {extra}", station.display_name())
            };
            if active && view.reader {
                text = format!("{text}  {playing}");
            }
            let fitted = fit(&text, width);
            if chosen { Line::styled(fitted, looks.chosen) } else { Line::raw(fitted) }
        })
        .collect();
    if list.height > 0 {
        let row = (cursor.saturating_sub(top) as u16).min(list.height.saturating_sub(1));
        frame.set_cursor_position((list.x, list.y + row));
    }
    frame.render_widget(Paragraph::new(lines), list);
}

fn wrap_lines(text: &str, width: usize, style: Style, fit: fn(&str, usize) -> String) -> Vec<Line<'static>> {
    let width = width.max(1);
    let mut out = Vec::new();
    let indent = usize::from(text.starts_with(' '));
    let mut line = if indent > 0 { String::from(" ") } else { String::new() };
    for word in text.split_whitespace() {
        let w = word.width();
        let cur = line.width();
        let sep = usize::from(cur > indent);
        if cur > indent && cur + sep + w > width {
            out.push(Line::styled(fit(&line, width), style));
            line.clear();
            line.push_str(word);
        } else {
            if sep > 0 {
                line.push(' ');
            }
            line.push_str(word);
        }
        while line.width() > width {
            let mut take = 0;
            let mut acc = 0;
            for (idx, ch) in line.char_indices() {
                let cw = ch.to_string().width();
                if acc + cw > width && idx > 0 {
                    break;
                }
                acc += cw;
                take = idx + ch.len_utf8();
            }
            if take == 0 {
                break;
            }
            out.push(Line::styled(fit(&line[..take], width), style));
            line = line[take..].to_string();
        }
    }
    if !line.trim_end().is_empty() || out.is_empty() {
        out.push(Line::styled(fit(&line, width), style));
    }
    out
}

#[cfg(test)]
mod tests;
