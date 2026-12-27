//! Draws the plugins page and reads its keys. What the page means is in
//! `chilpa-plugins`; this only puts it in cells.
//!
//! Invariants: the terminal cursor sits on the selected plugin (a screen
//! reader follows it); every text, plugin text above all, comes through the
//! caller's `fit`, which strips control characters; the meaning of a row
//! never rests on colour alone (on and off are words).

use chilpa_plugins::{Input, Line, Model};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line as Text, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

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
    let press = event.kind == KeyEventKind::Press;
    Some(match event.code {
        KeyCode::Up | KeyCode::Char('k') => Input::Up,
        KeyCode::Down | KeyCode::Char('j') => Input::Down,
        KeyCode::PageUp => Input::PageUp,
        KeyCode::PageDown => Input::PageDown,
        KeyCode::Home => Input::Home,
        KeyCode::End => Input::End,
        KeyCode::Enter | KeyCode::Char('e') if press => Input::Toggle,
        KeyCode::Char('u') | KeyCode::Delete if press => Input::Remove,
        KeyCode::Char('y') if press => Input::Yes,
        KeyCode::Char('n') if press => Input::No,
        KeyCode::Esc if press => Input::Esc,
        _ => return None,
    })
}

/// Draws the page in `area`: how many plugins, each with on or off, what the one under the cursor asks, and what was said last. Gives back where the list is, for the mouse.
pub fn draw(frame: &mut Frame, area: Rect, model: &mut Model, looks: &Looks, fit: fn(&str, usize) -> String) -> Rect {
    let width = usize::from(area.width);
    let notice = fit(&model.notice, width.saturating_sub(1)).trim_end().to_string();
    let [head, list, said] = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(u16::from(!notice.is_empty()))]).areas(area);
    let summary = fit(&model.summary(), width.saturating_sub(1)).trim_end().to_string();
    frame.render_widget(Text::from(vec![Span::styled(format!(" {} ", chilpa_i18n::t("Plugins")), looks.accent), Span::styled(format!(" {summary}"), looks.dim)]), head);
    if let Some(question) = model.question(width.saturating_sub(4), usize::from(list.height)) {
        let mut rows: Vec<Text> = question.head.iter().map(|l| Text::styled(format!(" {}", fit(l, width.saturating_sub(2))), looks.accent)).collect();
        rows.extend(question.body.iter().map(|l| Text::styled(format!("   {}", fit(l, width.saturating_sub(3))), looks.dim)));
        rows.push(Text::styled(format!(" {}", fit(&question.foot, width.saturating_sub(2))), looks.accent));
        frame.render_widget(Paragraph::new(rows), list);
        frame.set_cursor_position((list.x + 1, list.y));
        frame.render_widget(Text::styled(format!(" {notice}"), looks.accent), said);
        return list;
    }
    let (lines, at) = model.lines(usize::from(list.height));
    let rows: Vec<Text> = lines
        .iter()
        .map(|line| match line {
            Line::Heading(text) => Text::styled(format!("   {}", fit(text, width.saturating_sub(4))), looks.accent),
            Line::Note(text) => Text::styled(format!("     {}", fit(text, width.saturating_sub(6))), looks.dim),
            Line::Row { selected, text, marks } => {
                let style = if *selected { looks.chosen } else { Style::new() };
                let marks = fit(marks, 12).trim_end().to_string();
                let room = width.saturating_sub(3 + marks.chars().count() + 3);
                Text::from(vec![
                    Span::styled(if *selected { "> " } else { "  " }, style),
                    Span::styled(fit(text, room), style),
                    Span::styled(format!("  [{marks}]"), if *selected { looks.chosen } else { looks.dim }),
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
