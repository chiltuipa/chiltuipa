//! Draws the blacklist page: its title with the three counts and the switch, one line for each entry with
//! the terminal cursor on the chosen one (a screen reader follows it), and under them what was asked or said.

use super::{fit, focus, Look};
use crate::app::App;
use ratatui::{
    layout::Rect,
    text::Line,
    widgets::{Block, Borders, Paragraph, Wrap},
    Frame,
};
use unicode_width::UnicodeWidthStr;

/// Draws the page into `area`; gives back where its lines are, for the mouse.
pub fn draw(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) -> Rect {
    let icons_on = app.icons_on();
    let Some(mut page) = app.blocklist.take() else { return Rect::default() };
    let search = if page.typing || !page.query.is_empty() { format!(" · /{}", page.query) } else { String::new() };
    let raw_title = format!("{}{search}", crate::lang::translate_parts(&page.title()));
    let title = crate::page_icons::prefix_if_fits(crate::page_icons::PageIcon::Blacklist, icons_on, &raw_title, usize::from(area.width).saturating_sub(2));
    let block = Block::new().borders(Borders::TOP).border_style(look.dim).title(format!(" {title} "));
    let mut list = block.inner(area);
    frame.render_widget(block, area);
    let (said, style) = if page.asking() { (crate::lang::translate(&page.question()), look.accent) } else { (crate::lang::translate(&page.notice), look.dim) };
    if !said.is_empty() && list.height > 1 && list.width > 0 {
        // Whole when it fits in half of the page: a question that is cut off cannot be answered.
        let wanted = (said.width() as u16).div_ceil(list.width.max(1)).saturating_add(u16::from(said.width() > usize::from(list.width)));
        let height = wanted.clamp(1, (list.height / 2).max(1));
        list.height -= height;
        frame.render_widget(Paragraph::new(said).style(style).wrap(Wrap { trim: true }), Rect { y: list.bottom(), height, ..list });
    }
    let height = usize::from(list.height).max(1);
    page.top = page.top.min(page.cursor).max((page.cursor + 1).saturating_sub(height)).min(page.rows.len().saturating_sub(height));
    let width = usize::from(list.width);
    if page.rows.is_empty() {
        frame.render_widget(Paragraph::new(Line::styled(fit(&format!("  {}", crate::lang::translate(&page.empty())), width), look.dim)), Rect { height: 1, ..list });
        focus(frame, Rect { height: 1, ..list });
    }
    let lines: Vec<Line> = page
        .rows
        .iter()
        .enumerate()
        .skip(page.top)
        .take(height)
        .map(|(at, entry)| {
            let chosen = at == page.cursor;
            let text = fit(&format!("{} {}", if chosen { ">" } else { " " }, entry.text()), width);
            if chosen { Line::styled(text, look.chosen) } else { Line::raw(text) }
        })
        .collect();
    if !lines.is_empty() {
        focus(frame, Rect { y: list.y + (page.cursor - page.top) as u16, height: 1, ..list });
        frame.render_widget(Paragraph::new(lines), list);
    }
    app.blocklist = Some(page);
    list
}
