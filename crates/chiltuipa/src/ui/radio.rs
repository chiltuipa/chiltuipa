//! Draws the `:radio` page: saved stations, rename and add-address prompts, and open-directory
//! search with a line stating who is asked. The terminal cursor stays on the selected row or
//! active input field so a screen reader follows it.

use super::{fit, focus, Look};
use crate::app::{radio::RadioMode, App};
use crate::radio;
use ratatui::{
    layout::Rect,
    text::Line,
    widgets::{Block, Borders, Paragraph, Wrap},
    Frame,
};
use unicode_width::UnicodeWidthStr;

/// Draws the `:radio` page into `area`; returns the list area for mouse hit testing.
pub fn draw(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) -> Rect {
    let Some(mut page) = app.radio_page.take() else { return Rect::default() };
    let block = Block::new().borders(Borders::TOP).border_style(look.dim).title(format!(" {} ", page.title()));
    let mut list = block.inner(area);
    frame.render_widget(block, area);

    let (said, style) = if page.asking() {
        (page.question(), look.accent)
    } else {
        (page.notice.clone(), look.dim)
    };
    if !said.is_empty() && list.height > 1 && list.width > 0 {
        let wanted = (said.width() as u16).div_ceil(list.width.max(1)).saturating_add(u16::from(said.width() > usize::from(list.width)));
        let height = wanted.clamp(1, (list.height / 2).max(1));
        list.height -= height;
        frame.render_widget(Paragraph::new(said).style(style).wrap(Wrap { trim: true }), Rect { y: list.bottom(), height, ..list });
    }

    match &mut page.mode {
        RadioMode::SearchForm { name, country, genre, field } => {
            draw_search_form(frame, look, list, name, country, genre, *field);
        }
        RadioMode::SearchResults { .. } => {
            draw_search_results(frame, look, list, &mut page.mode);
        }
        RadioMode::Rename { text, at } => {
            draw_prompt(frame, look, list, "Rename station:", text, *at);
        }
        RadioMode::AddUrl { text, at } => {
            draw_prompt(frame, look, list, "Add station address (http or https):", text, *at);
        }
        RadioMode::List | RadioMode::ConfirmRemove => {
            let active_url = app.radio_active_url();
            draw_saved_list(frame, look, list, &app.stations.items, &mut page.cursor, &mut page.top, active_url.as_deref());
        }
    }

    app.radio_page = Some(page);
    list
}

fn draw_prompt(frame: &mut Frame, look: &Look, area: Rect, label: &str, text: &str, at: usize) {
    let width = usize::from(area.width);
    if area.height == 0 {
        return;
    }
    frame.render_widget(Line::styled(fit(&format!(" {label}"), width), look.accent), Rect { height: 1, ..area });
    if area.height > 1 {
        let line_area = Rect { y: area.y + 1, height: 1, ..area };
        frame.render_widget(Line::raw(fit(&format!(" {text}"), width)), line_area);
        let col = text[..at.min(text.len())].width().min(width.saturating_sub(2)) as u16;
        frame.set_cursor_position((line_area.x + 1 + col, line_area.y));
    }
}

fn draw_search_form(frame: &mut Frame, look: &Look, area: Rect, name: &str, country: &str, genre: &str, field: usize) {
    let width = usize::from(area.width);
    let host = radio::directory_host();
    let who = format!(" Search asks Radio Browser ({host}) only when you press Enter.");
    let lines = [
        ("Name", name),
        ("Country", country),
        ("Kind / tag", genre),
    ];
    if area.height > 0 {
        frame.render_widget(Line::styled(fit(&who, width), look.dim), Rect { height: 1, ..area });
    }
    for (idx, (label, val)) in lines.iter().enumerate() {
        let y = area.y.saturating_add(2 + idx as u16);
        if y >= area.bottom() {
            break;
        }
        let chosen = idx == field;
        let row = Rect::new(area.x, y, area.width, 1);
        let text = format!("{} {:<10} {}", if chosen { ">" } else { " " }, format!("{label}:"), val);
        frame.render_widget(Line::styled(fit(&text, width), if chosen { look.chosen } else { ratatui::style::Style::new() }), row);
        if chosen {
            let col = (14 + val.width()).min(width.saturating_sub(1)) as u16;
            frame.set_cursor_position((row.x + col, row.y));
        }
    }
    let help_y = area.y.saturating_add(6);
    if help_y < area.bottom() {
        frame.render_widget(Line::styled(fit(" Tab next field · Enter search · Esc back", width), look.dim), Rect::new(area.x, help_y, area.width, 1));
    }
}

fn draw_search_results(frame: &mut Frame, look: &Look, mut area: Rect, mode: &mut RadioMode) {
    let RadioMode::SearchResults { query, rows, cursor, top, busy } = mode else { return };
    let width = usize::from(area.width);
    let host = radio::directory_host();
    if area.height > 1 {
        let head = format!(" Radio Browser ({host}) · {}", query.summary());
        frame.render_widget(Line::styled(fit(&head, width), look.dim), Rect { height: 1, ..area });
        area.y += 1;
        area.height -= 1;
    }
    if *busy {
        frame.render_widget(Line::styled(fit(" Searching…", width), look.dim), Rect { height: 1, ..area });
        focus(frame, Rect { height: 1, ..area });
        return;
    }
    if rows.is_empty() {
        frame.render_widget(Line::styled(fit(" No stations found. Press s to search again or Esc to go back.", width), look.dim), Rect { height: 1, ..area });
        focus(frame, Rect { height: 1, ..area });
        return;
    }
    draw_saved_list(frame, look, area, rows, cursor, top, None);
}

fn draw_saved_list(
    frame: &mut Frame,
    look: &Look,
    list: Rect,
    items: &[radio::Station],
    cursor: &mut usize,
    top: &mut usize,
    active_url: Option<&str>,
) {
    let height = usize::from(list.height).max(1);
    let width = usize::from(list.width);
    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::styled(fit(" No saved stations yet. Press A to add an address, a to save the playing station, or s to search.", width), look.dim)),
            Rect { height: 1, ..list },
        );
        focus(frame, Rect { height: 1, ..list });
        return;
    }
    *cursor = (*cursor).min(items.len().saturating_sub(1));
    *top = (*top).min(*cursor).max((*cursor + 1).saturating_sub(height)).min(items.len().saturating_sub(height));
    let lines: Vec<Line> = items
        .iter()
        .enumerate()
        .skip(*top)
        .take(height)
        .map(|(at, station)| {
            let chosen = at == *cursor;
            let mark = if active_url == Some(station.url.as_str()) { "▶" } else if chosen { ">" } else { " " };
            let detail = station.detail();
            let text = if detail.is_empty() {
                format!("{mark} {}", station.display_name())
            } else {
                format!("{mark} {}  {}", station.display_name(), detail)
            };
            let fitted = fit(&text, width);
            if chosen { Line::styled(fitted, look.chosen) } else { Line::raw(fitted) }
        })
        .collect();
    focus(frame, Rect { y: list.y + (*cursor - *top) as u16, height: 1, ..list });
    frame.render_widget(Paragraph::new(lines), list);
}
