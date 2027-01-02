//! The picker that chooses a playlist for tracks, and the question before a
//! delete, drawn over the page.
//!
//! The terminal cursor stands on the selected row of the picker, and on the
//! question while it is open, so a screen reader follows it (#26, #99).

use super::{fit, focus, Look};
use crate::app::App;
use chilpa_chiltuipa_playlists::{marked, Row, Why};
use ratatui::{
    layout::Rect,
    style::Style,
    text::Line,
    widgets::{Block, Clear, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

pub fn draw(frame: &mut Frame, app: &App, look: &Look, area: Rect) {
    if let Some((picker, ids)) = &app.picker {
        let rows = picker.rows();
        // The screen reader mode has it over the whole width: a row there is only the row, and starts at the edge.
        let width = if app.reader.on { area.width } else { area.width.min(60) };
        let height = (u16::try_from(rows.len()).unwrap_or(u16::MAX).saturating_add(3)).clamp(4, area.height.max(4)).min(area.height);
        let at = Rect::new(area.x + (area.width - width) / 2, area.y + (area.height.saturating_sub(height)) / 2, width, height);
        frame.render_widget(Clear, at);
        let title = crate::lang::tf("Add {} track to a playlist", "Add {} tracks to a playlist", ids.len() as i64, &[&ids.len().to_string()]);
        let block = Block::bordered().border_style(look.accent).title(format!(" {title} "));
        let inside = block.inner(at);
        frame.render_widget(block, at);
        let width = usize::from(inside.width);
        frame.render_widget(Line::styled(fit(&format!(" {}: {}", crate::lang::t("Name"), picker.text()), width), look.dim), Rect::new(inside.x, inside.y, inside.width, 1));
        let room = usize::from(inside.height).saturating_sub(1);
        let first = picker.cursor().saturating_sub(room.saturating_sub(1));
        for (at, row) in rows.iter().enumerate().skip(first).take(room) {
            let text = match row {
                Row::Target(target) if !target.accepts => format!(" {} · {}", marked(&target.name, &target.origin), app.why_not(target.why.unwrap_or(Why::ReadOnly))),
                Row::Target(target) if target.present > 0 => format!(" {} · {}", marked(&target.name, &target.origin), crate::lang::tf("{} already in it", "{} already in it", target.present as i64, &[&target.present.to_string()])),
                Row::Target(target) => format!(" {}", marked(&target.name, &target.origin)),
                Row::Create(name) => format!(" {}", crate::lang::tf("Make a playlist named {}", "Make a playlist named {}", 1, &[name])),
            };
            let line = Rect::new(inside.x, inside.y.saturating_add(1).saturating_add(u16::try_from(at - first).unwrap_or(u16::MAX)), inside.width, 1);
            let chosen = at == picker.cursor();
            if chosen {
                focus(frame, line);
            }
            frame.render_widget(Line::styled(fit(&text, width), if chosen { look.chosen } else if matches!(row, Row::Target(t) if !t.accepts) { look.dim } else { Style::new() }), line);
        }
        if rows.is_empty() {
            frame.render_widget(Paragraph::new(Line::styled(fit(&format!(" {}", crate::lang::t("No playlist yet; type a name to make one")), width), look.dim)), Rect::new(inside.x, inside.y + 1, inside.width, 1));
        }
        return;
    }
    if let Some(ask) = &app.confirm {
        // The name is cut, never the answer: "y deletes, n keeps it" is always on the line.
        let wide = |name: &str| if ask.smart {
            crate::lang::tf("Delete the smart playlist {}? y deletes, n keeps it", "Delete the smart playlist {}? y deletes, n keeps it", 1, &[name])
        } else if !ask.origin.is_empty() {
            crate::lang::t_args("Delete {} on {}? y deletes it there, n keeps it", &[name, &ask.origin])
        } else {
            crate::lang::tf("Delete the playlist {}? y deletes, n keeps it", "Delete the playlist {}? y deletes, n keeps it", 1, &[name])
        };
        let short = |name: &str| crate::lang::tf("Delete {}? y/n", "Delete {}? y/n", 1, &[name]);
        // Where the whole question does not fit beside a name, the short one does.
        let ask_with = |name: &str| if usize::from(area.width) >= wide("").width() + 8 { wide(name) } else { short(name) };
        let room = usize::from(area.width).saturating_sub(2 + ask_with("").width());
        let said = ask_with(fit(&ask.name, room.max(1)).trim_end());
        let line = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
        frame.render_widget(Clear, line);
        frame.render_widget(Line::styled(fit(&format!(" {said}"), usize::from(area.width)), look.changed), line);
        let column = u16::try_from(1 + said.width()).unwrap_or(u16::MAX).min(area.width.saturating_sub(1));
        frame.set_cursor_position((area.x + column, line.y));
    }
}
