//! Draws the outputs page and reads its keys. What the page means is in
//! `chilpa-chiltuipa-outputs`; this only puts it in cells.
//!
//! Invariants: the terminal cursor sits on the selected output (a screen
//! reader follows it); every text comes through the caller's `fit`, which
//! strips control characters; the meaning of a row never rests on colour
//! alone (the marks are words).

use chilpa_chiltuipa_outputs::{Input, Line, Model};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line as Text, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

/// The three looks the page uses.
pub struct Looks {
    pub accent: Style,
    pub dim: Style,
    pub chosen: Style,
}

/// A terminal key as the page's input; `None` for a key it does not use.
pub fn input(event: KeyEvent) -> Option<Input> {
    if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
        return None;
    }
    Some(match event.code {
        KeyCode::Up | KeyCode::Char('k') => Input::Up,
        KeyCode::Down | KeyCode::Char('j') => Input::Down,
        KeyCode::PageUp => Input::PageUp,
        KeyCode::PageDown => Input::PageDown,
        KeyCode::Home => Input::Home,
        KeyCode::End => Input::End,
        KeyCode::Enter => Input::Enter,
        KeyCode::Esc => Input::Esc,
        _ => return None,
    })
}

/// Draws the page in `area`: what is in use, the stacks with their outputs, and what was said last. Gives back where the list is, for the mouse.
pub fn draw(frame: &mut Frame, area: Rect, model: &mut Model, looks: &Looks, fit: fn(&str, usize) -> String) -> Rect {
    draw_with_icon(frame, area, model, looks, fit, None)
}

/// Like [`draw`], with an optional heading sign placed before the title when it fits.
pub fn draw_with_icon(frame: &mut Frame, area: Rect, model: &mut Model, looks: &Looks, fit: fn(&str, usize) -> String, icon: Option<&str>) -> Rect {
    let width = usize::from(area.width);
    let notice = fit(&model.notice, width.saturating_sub(1)).trim_end().to_string();
    let [head, list, said] = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(u16::from(!notice.is_empty()))]).areas(area);
    let label = chilpa_chiltuipa_lang::t("Outputs");
    let title = match icon.filter(|s| s.width() + 1 + label.width() + 2 <= width) {
        Some(s) => format!(" {s} {label} "),
        None => format!(" {label} "),
    };
    let summary = fit(&model.summary(), width.saturating_sub(title.width() + 1)).trim_end().to_string();
    frame.render_widget(Text::from(vec![Span::styled(title, looks.accent), Span::styled(format!(" {summary}"), looks.dim)]), head);
    let (lines, at) = model.lines(usize::from(list.height));
    let rows: Vec<Text> = lines
        .iter()
        .map(|line| match line {
            Line::Heading(text) => Text::styled(format!(" {}", fit(text, width.saturating_sub(1))), looks.accent),
            Line::Note(text) => Text::styled(format!("   {}", fit(text, width.saturating_sub(3))), looks.dim),
            Line::Row { selected, text, marks } => {
                let style = if *selected { looks.chosen } else { Style::new() };
                let room = width.saturating_sub(3 + marks.width() + 2);
                Text::from(vec![
                    Span::styled(if *selected { "> " } else { "  " }, style),
                    Span::styled(fit(text, room), style),
                    Span::styled(format!("  {} ", fit(marks, marks.width())), if *selected { looks.chosen } else { looks.dim }),
                ])
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(rows), list);
    if let Some(at) = at {
        frame.set_cursor_position((list.x + 2, list.y + at as u16));
    }
    frame.render_widget(Text::styled(format!(" {notice}"), looks.accent), said);
    list
}
