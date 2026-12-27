//! Draws the music servers page and reads its keys. What the page means is in
//! `chilpa-serverlist`; this only puts it in cells.
//!
//! Invariants: the terminal cursor sits on the selected row or in the field
//! being typed in (a screen reader follows it); every text comes through the
//! caller's `fit`, which strips control characters; a password is drawn as
//! dots only; the meaning of a row never rests on colour alone (the marks
//! are words).

use chilpa_serverlist::{Input, Mode, Model};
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
    if event
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    Some(match event.code {
        KeyCode::Up => Input::Up,
        KeyCode::Down => Input::Down,
        KeyCode::Tab => Input::Tab,
        KeyCode::Enter => Input::Enter,
        KeyCode::Esc => Input::Esc,
        KeyCode::Backspace => Input::Backspace,
        KeyCode::Char(c) => Input::Char(c),
        _ => return None,
    })
}

/// The end of `text` that fits in `room` cells, so what is being typed stays in view.
fn tail(text: &str, room: usize) -> String {
    let mut width = 0;
    let mut kept: Vec<char> = Vec::new();
    for c in text.chars().rev() {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if width + w > room {
            break;
        }
        width += w;
        kept.push(c);
    }
    kept.iter().rev().collect()
}

fn field(label: &str, text: &str, room: usize) -> (String, u16) {
    // Typed here, and the model refuses controls and hidden characters, so nothing to strip.
    let shown = tail(text, room.saturating_sub(label.width() + 2));
    (
        format!(" {label} {shown}"),
        (label.width() + 2 + shown.width()) as u16,
    )
}

/// A text through the caller's `fit` at its own width: stripped, never padded or cut.
fn plain(text: &str, fit: fn(&str, usize) -> String) -> String {
    fit(text, text.width()).trim_end().to_string()
}

/// A text broken at spaces into lines of at most `width` cells, so a question is never cut.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.width() + 1 + word.width() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

/// The first of some items that keeps the cursor's item inside `room` lines (the cursor's own item always shows).
pub fn window(heights: &[usize], at: usize, room: usize) -> usize {
    let at = at.min(heights.len().saturating_sub(1));
    let mut first = at;
    let mut used = heights.get(at).copied().unwrap_or(0);
    while first > 0 && used + heights[first - 1] <= room {
        first -= 1;
        used += heights[first];
    }
    first
}

/// Draws the page in `area`: the title and keys, then the list or the step being taken, then what was said last.
/// Gives back where the list is and which row or choice each of its lines belongs to, for the mouse.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    model: &Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> (Rect, Vec<Option<usize>>) {
    let width = usize::from(area.width);
    let notice = fit(&model.notice, width.saturating_sub(1))
        .trim_end()
        .to_string();
    let [head, body, said] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(u16::from(!notice.is_empty())),
    ])
    .areas(area);
    let keys = fit(&model.keys(), width.saturating_sub(1));
    frame.render_widget(
        Paragraph::new(vec![
            Text::styled(
                format!(" {}", chilpa_i18n::t("Music servers")),
                looks.accent,
            ),
            Text::styled(format!(" {keys}"), looks.dim),
        ]),
        head,
    );
    let room = usize::from(body.height);
    let mut lines: Vec<Text> = Vec::new();
    let mut cursor = None;
    let mut owners: Vec<Option<usize>> = Vec::new();
    let step = &model.step;
    let pick = |_: usize, selected: bool| if selected { looks.chosen } else { Style::new() };
    match model.mode() {
        Mode::List | Mode::Kind | Mode::Remove(..) => {
            if let Mode::Remove(_, text) = model.mode() {
                // The cursor stands on the question, where a screen reader looks.
                cursor = Some((1, 0));
                lines.extend(
                    wrap(&plain(text, fit), width.saturating_sub(2))
                        .into_iter()
                        .map(|l| Text::styled(format!(" {l}"), looks.accent)),
                );
            }
            if model.rows.is_empty() {
                lines.push(Text::styled(
                    format!(" {}", chilpa_i18n::t("No servers yet. Press a to add one.")),
                    looks.dim,
                ));
            }
            let groups: Vec<(Vec<Text>, bool)> = model
                .rows
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    let selected = i == model.at;
                    let style = pick(0, selected);
                    let marks = plain(&row.marks, fit);
                    let name_room = width.saturating_sub(3 + marks.width() + 2);
                    let mut group = vec![Text::from(vec![
                        Span::styled(if selected { "> " } else { "  " }, style),
                        Span::styled(fit(&row.name, name_room), style),
                        Span::styled(
                            format!("  {marks}"),
                            if selected { looks.chosen } else { looks.dim },
                        ),
                    ])];
                    group.extend(
                        wrap(&plain(&row.text, fit), width.saturating_sub(5))
                            .into_iter()
                            .map(|l| Text::styled(format!("    {l}"), looks.dim)),
                    );
                    (group, selected)
                })
                .collect();
            let heights: Vec<usize> = groups.iter().map(|(g, _)| g.len()).collect();
            let first = window(&heights, model.at, room.saturating_sub(lines.len()));
            for (i, (group, selected)) in groups.into_iter().enumerate().skip(first) {
                if selected && cursor.is_none() {
                    cursor = Some((2, lines.len() as u16));
                }
                owners.resize(lines.len(), None);
                owners.resize(lines.len() + group.len(), Some(i));
                lines.extend(group);
            }
        }
        Mode::Setup => {
            if !step.error.is_empty() {
                lines.push(Text::styled(
                    format!(" {}", fit(&step.error, width.saturating_sub(2))),
                    looks.accent,
                ));
            }
            if step.busy {
                lines.push(Text::styled(
                    format!(" {}", chilpa_i18n::t("Working…")),
                    looks.dim,
                ));
            }
            match step.name.as_str() {
                "address" => {
                    let (text, x) = field(
                        &chilpa_i18n::t("Address of the server:"),
                        &model.field,
                        width,
                    );
                    cursor = Some((x, lines.len() as u16));
                    lines.push(Text::raw(text));
                }
                "signin" => {
                    let (text, x) = field(&chilpa_i18n::t("User:"), &model.user, width);
                    if model.focus == 0 {
                        cursor = Some((x, lines.len() as u16));
                    }
                    lines.push(Text::raw(text));
                    let dots = "•".repeat(model.secret_len().min(24));
                    let (text, x) = field(&chilpa_i18n::t("Password:"), &dots, width);
                    if model.focus == 1 {
                        cursor = Some((x, lines.len() as u16));
                    }
                    lines.push(Text::raw(text));
                    if step.api_key {
                        let mark = if model.as_key {
                            chilpa_i18n::t("yes")
                        } else {
                            chilpa_i18n::t("no")
                        };
                        if model.focus == 2 {
                            cursor = Some((1, lines.len() as u16));
                        }
                        lines.push(Text::raw(format!(
                            " {} [{mark}]",
                            chilpa_i18n::t("The password is an API key (Space turns it on):")
                        )));
                    }
                }
                "password" => {
                    cursor = Some((1, lines.len() as u16));
                    lines.extend(wrap(&chilpa_i18n::t("This server reads only the password itself. Send it, on this network only?"), width.saturating_sub(2)).into_iter().map(|l| Text::raw(format!(" {l}"))));
                }
                "code" => {
                    lines.push(Text::raw(format!(
                        " {} {}",
                        chilpa_i18n::t("Code:"),
                        fit(&step.code, 16)
                    )));
                    lines.push(Text::raw(format!(
                        " {} {}",
                        chilpa_i18n::t("Enter it at:"),
                        fit(&step.link, width.saturating_sub(16))
                    )));
                }
                "servers" | "libraries" => {
                    let heights = vec![1; step.choices.len()];
                    let first = window(&heights, model.choice, room.saturating_sub(lines.len()));
                    for (i, (_, name, detail)) in step.choices.iter().enumerate().skip(first) {
                        let selected = i == model.choice;
                        let box_ = if step.name == "libraries" {
                            if model.picked.get(i).copied().unwrap_or(false) {
                                "[x] "
                            } else {
                                "[ ] "
                            }
                        } else {
                            ""
                        };
                        if selected {
                            cursor = Some((2, lines.len() as u16));
                        }
                        owners.resize(lines.len(), None);
                        owners.push(Some(i));
                        lines.push(Text::styled(
                            format!(
                                "{}{box_}{} {}",
                                if selected { "> " } else { "  " },
                                fit(name, width.saturating_sub(10)),
                                fit(detail, 20)
                            ),
                            pick(0, selected),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    frame.render_widget(Paragraph::new(lines), body);
    if let Some((x, y)) = cursor.filter(|(_, y)| usize::from(*y) < room) {
        frame.set_cursor_position((body.x + x.min(body.width.saturating_sub(1)), body.y + y));
    }
    frame.render_widget(Text::styled(format!(" {notice}"), looks.accent), said);
    owners.truncate(room);
    (body, owners)
}

#[cfg(test)]
mod tests;
