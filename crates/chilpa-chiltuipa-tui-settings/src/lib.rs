//! Draws the settings page and reads its keys. What the page means is in
//! `chilpa-chiltuipa-settings`; this only puts it in cells.
//!
//! Invariants: the terminal cursor sits on the selected row (a screen reader
//! follows it), at the end of the search text or the line while it is typed,
//! and on the question while one waits; every text comes through the caller's `fit`,
//! which strips control characters; the meaning of a row never rests on
//! colour alone (the marks are words).

use chilpa_chiltuipa_settings::{Input, Line, Mode, Model};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line as Text, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// How the page looks.
pub struct Looks {
    pub accent: Style,
    pub dim: Style,
    pub chosen: Style,
    /// Whether what a setting is and does stands under the list. A screen reader would be told all of it, before
    /// the setting itself, at every step; there the caller says it.
    pub details: bool,
}

/// A terminal key as the page's input; `None` for a key it does not use.
pub fn input(event: KeyEvent) -> Option<Input> {
    if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
        return None;
    }
    // A held key repeats: that must not switch a setting or answer a question twice.
    if event.kind == KeyEventKind::Release || (event.kind == KeyEventKind::Repeat && matches!(event.code, KeyCode::Enter | KeyCode::Char('y' | 'Y'))) {
        return None;
    }
    Some(match event.code {
        KeyCode::Up => Input::Up,
        KeyCode::Down => Input::Down,
        KeyCode::PageUp => Input::PageUp,
        KeyCode::PageDown => Input::PageDown,
        KeyCode::Home => Input::Home,
        KeyCode::End => Input::End,
        KeyCode::Left => Input::Left,
        KeyCode::Right => Input::Right,
        KeyCode::Enter => Input::Enter,
        KeyCode::Esc => Input::Esc,
        KeyCode::Backspace => Input::Backspace,
        KeyCode::Char(c) => Input::Char(c),
        _ => return None,
    })
}

/// `text` over as many lines of `width` cells as it needs, cut at spaces.
fn wrap(text: &str, width: usize, fit: fn(&str, usize) -> String) -> Vec<String> {
    let clean = fit(text, 4096);
    let mut lines = vec![String::new()];
    for word in clean.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.width() + 1 + word.width() > width {
            lines.push(word.to_string());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

/// `text` over as many lines of `width` cells as it needs, cut anywhere: an address has no spaces, and none of it may be lost.
fn broken(text: &str, width: usize) -> Vec<String> {
    let (mut lines, mut used) = (vec![String::new()], 0);
    for c in text.chars() {
        let wide = c.width().unwrap_or(0);
        if used > 0 && used + wide > width {
            lines.push(String::new());
            used = 0;
        }
        lines.last_mut().expect("one line at least").push(c);
        used += wide;
    }
    lines
}

/// The end of `text` that fits in `width` cells: the place where one types stays in view.
fn tail(text: &str, width: usize) -> &str {
    let (mut from, mut used) = (text.len(), 0);
    for (at, c) in text.char_indices().rev() {
        used += c.width().unwrap_or(0);
        if used > width {
            break;
        }
        from = at;
    }
    &text[from..]
}

/// Draws the page in `area`: a header, the list, and under it what the row under the cursor is and does. Gives back where the list is, for the mouse.
pub fn draw(frame: &mut Frame, area: Rect, model: &mut Model, looks: &Looks, fit: fn(&str, usize) -> String) -> Rect {
    let width = usize::from(area.width);
    let line = model.typing().map(|(title, text)| {
        let name = fit(title, (width / 3).max(1)).trim_end().to_string();
        let room = width.saturating_sub(name.width() + 4);
        format!("{name}: {}", tail(&text, room))
    });
    let typed = line.is_some();
    let mut under = match model.question() {
        _ if typed => line.into_iter().collect(),
        Some(question) => wrap(question, width.saturating_sub(2), fit),
        None if !looks.details => Vec::new(),
        None => model.current().map(|e| e.detail().iter().flat_map(|l| wrap(l, width.saturating_sub(2), fit)).collect()).unwrap_or_default(),
    };
    // The question's instruction comes first and is never cut; a long description is.
    under.truncate(if model.question().is_some() { 6 } else { 5 });
    // An address to copy has the room of the explanation, also where that is left out (a screen reader). It is never cut to a
    // number of lines and has no space before it, so that what is copied is the address; the sentence about it is whole too.
    let address = model.address().map(|address| broken(fit(address, 4096).trim_end(), width));
    let notice = if address.is_some() { wrap(&model.notice, width.saturating_sub(2), fit) } else { vec![fit(&model.notice, width.saturating_sub(1)).trim_end().to_string()] };
    let notice: Vec<String> = notice.into_iter().filter(|line| !line.is_empty()).collect();
    let addressed = address.is_some();
    let under = address.unwrap_or(under);
    let [head, list, detail, said] = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(under.len() as u16), Constraint::Length(notice.len() as u16)]).areas(area);
    let name = format!(" {} ", fit(&chilpa_chiltuipa_settings::title(), 20));
    let search = match (model.mode(), model.query()) {
        (Mode::Search, text) => format!("  /{text}"),
        (_, "") => format!("  {}", chilpa_chiltuipa_settings::hint()),
        (_, text) => format!("  /{text}"),
    };
    frame.render_widget(Text::from(vec![Span::styled(name.clone(), looks.accent), Span::raw(fit(&search, width.saturating_sub(name.width())).trim_end().to_string())]), head);
    if model.mode() == Mode::Search {
        let column = (name.width() + search.width()).min(width.saturating_sub(1)) as u16;
        frame.set_cursor_position((area.x + column, head.y));
    }
    let (lines, at) = model.lines(usize::from(list.height));
    let rows: Vec<Text> = lines
        .iter()
        .map(|line| match line {
            Line::Heading(place) => Text::styled(format!(" {}", fit(place, width.saturating_sub(1))), looks.accent),
            Line::Row { selected, title, value, marks, opens } => {
                // Where the line is short, that a page opens is said before how the thing stands.
                let parts = if *opens { [marks.as_str(), value.as_str()] } else { [value.as_str(), marks.as_str()] };
                let right = parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("  ");
                // The right column takes about a third at most, so the title always has room.
                let right = fit(&right, (width / 3).max(1));
                let room = width.saturating_sub(3 + right.width() + 2);
                let style = if *selected { looks.chosen } else { Style::new() };
                Text::from(vec![
                    Span::styled(if *selected { "> " } else { "  " }, style),
                    Span::styled(fit(title, room), style),
                    Span::styled(format!("  {} ", right), if *selected { looks.chosen } else { looks.dim }),
                ])
            }
        })
        .collect();
    let rows = if model.count() == 0 { vec![Text::styled(format!(" {}", fit(&chilpa_chiltuipa_settings::nothing_found(), width.saturating_sub(1))), looks.dim)] } else { rows };
    frame.render_widget(Paragraph::new(rows), list);
    if let (Some(at), Mode::List) = (at, model.mode()) {
        frame.set_cursor_position((list.x + 2, list.y + at as u16));
    }
    let question = model.mode() == Mode::Ask;
    let style = if question || typed || addressed { looks.accent } else { looks.dim };
    frame.render_widget(Paragraph::new(under.iter().map(|l| Text::styled(if addressed { l.clone() } else { format!(" {l}") }, style)).collect::<Vec<_>>()), detail);
    if let (true, Some(line)) = (typed, under.first()) {
        frame.set_cursor_position((detail.x + (1 + line.width()).min(width.saturating_sub(1)) as u16, detail.y));
    }
    if question {
        frame.set_cursor_position((detail.x, detail.y));
    }
    frame.render_widget(Paragraph::new(notice.iter().map(|l| Text::styled(format!(" {l}"), looks.accent)).collect::<Vec<_>>()), said);
    list
}

