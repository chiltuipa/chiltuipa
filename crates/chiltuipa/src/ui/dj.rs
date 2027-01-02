//! Draws the page of DJ mode: what plays, what comes, when and why, each as a line with the terminal cursor on the chosen one
//! (a screen reader follows it). The room below the lines stays free for a picture.

use super::{fit, focus, Look};
use crate::app::App;
use ratatui::{
    layout::Rect,
    text::Line,
    widgets::{Block, Borders, Paragraph},
    Frame,
};

/// Draws the page into `area`; gives back where its lines are, for the mouse.
pub fn draw(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) -> Rect {
    let (icons_on, said) = (app.icons_on(), app.dj_sentences());
    let Some(page) = &mut app.dj_page else { return Rect::default() };
    let title = crate::page_icons::prefix_if_fits(crate::page_icons::PageIcon::Dj, icons_on, &chilpa_i18n::t("DJ mode"), usize::from(area.width).saturating_sub(2));
    let block = Block::new().borders(Borders::TOP).border_style(look.dim).title(format!(" {title} "));
    let list = block.inner(area);
    frame.render_widget(block, area);
    let (width, height) = (usize::from(list.width), usize::from(list.height));
    if width < 4 || height == 0 {
        return Rect::default();
    }
    page.lines = said.iter().flat_map(|text| crate::reader::wrap(text, width - 2, usize::MAX)).collect();
    page.cursor = page.cursor.min(page.lines.len().saturating_sub(1));
    page.top = page.top.min(page.cursor).max((page.cursor + 1).saturating_sub(height));
    let chosen = page.cursor - page.top;
    let lines = page.lines.iter().skip(page.top).take(height).enumerate().map(|(at, text)| {
        let text = fit(&format!("{} {text}", if at == chosen { ">" } else { " " }), width);
        if at == chosen { Line::styled(text, look.chosen) } else { Line::raw(text) }
    });
    let lines: Vec<Line> = lines.collect();
    focus(frame, Rect { y: list.y + chosen as u16, height: 1, ..list });
    frame.render_widget(Paragraph::new(lines), list);
    list
}
