//! Draws the plugins page and reads its keys. What the page means is in
//! `chilpa-chiltuipa-plugins`; this only puts it in cells.
//!
//! Invariants: the terminal cursor sits on the selected row or field (a screen
//! reader follows it); every text, plugin text above all, comes through the
//! caller's `fit`, which strips control characters; secrets are drawn only as
//! fixed-length dot runs; browser URLs sit on their own borderless rows, never
//! truncated, so SSH users can copy them.

use chilpa_chiltuipa_plugins::form::FormLine;
use chilpa_chiltuipa_plugins::{Input, Line, Model};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line as Text, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthChar;

/// The three looks the page uses.
pub struct Looks {
    pub accent: Style,
    pub dim: Style,
    pub chosen: Style,
}

/// A terminal key as the page's input; `None` for a key it does not use.
pub fn input(event: KeyEvent) -> Option<Input> {
    input_for(event, false)
}

/// A terminal key mapped according to whether a text input currently has focus.
pub fn input_for(event: KeyEvent, typing: bool) -> Option<Input> {
    if event.kind == KeyEventKind::Release
        || event
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let press = event.kind == KeyEventKind::Press;
    if typing {
        return Some(match event.code {
            KeyCode::Up => Input::Up,
            KeyCode::Down => Input::Down,
            KeyCode::Left => Input::Left,
            KeyCode::Right => Input::Right,
            KeyCode::PageUp => Input::PageUp,
            KeyCode::PageDown => Input::PageDown,
            KeyCode::Home => Input::Home,
            KeyCode::End => Input::End,
            KeyCode::Tab if press => Input::Tab,
            KeyCode::Enter if press => Input::Toggle,
            KeyCode::Esc if press => Input::Esc,
            KeyCode::Backspace => Input::Backspace,
            KeyCode::Char(c) => Input::Char(c),
            _ => return None,
        });
    }
    Some(match event.code {
        KeyCode::Up | KeyCode::Char('k') => Input::Up,
        KeyCode::Down | KeyCode::Char('j') => Input::Down,
        KeyCode::Left => Input::Left,
        KeyCode::Right => Input::Right,
        KeyCode::PageUp => Input::PageUp,
        KeyCode::PageDown => Input::PageDown,
        KeyCode::Home => Input::Home,
        KeyCode::End => Input::End,
        KeyCode::Tab if press => Input::Tab,
        KeyCode::Enter | KeyCode::Char('e') if press => Input::Toggle,
        KeyCode::Char('u') | KeyCode::Delete if press => Input::Remove,
        KeyCode::Char('i') if press => Input::Install,
        KeyCode::Char('U') if press => Input::Update,
        KeyCode::Char('c') if press => Input::CheckUpdates,
        KeyCode::Char('s') if press => Input::Settings,
        KeyCode::Char('z') if press => Input::Zip,
        KeyCode::Char('R') if press => Input::Repositories,
        KeyCode::Char('/') if press => Input::Search,
        KeyCode::Char(' ') if press => Input::Space,
        KeyCode::Char('y') if press => Input::Yes,
        KeyCode::Char('n') if press => Input::No,
        KeyCode::Esc if press => Input::Esc,
        KeyCode::Backspace if press => Input::Backspace,
        KeyCode::Char(c) if press => Input::Char(c),
        _ => return None,
    })
}

/// Draws the page in `area`: how many plugins, each with on or off, what the one under the cursor asks, and what was said last. Gives back where the list is, for the mouse.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> Rect {
    let width = usize::from(area.width);
    let notice = fit(&model.notice, width.saturating_sub(1))
        .trim_end()
        .to_string();
    let [head, list, said] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(u16::from(!notice.is_empty())),
    ])
    .areas(area);
    let summary = fit(&model.summary(), width.saturating_sub(1))
        .trim_end()
        .to_string();
    let header = fit(&model.header_title(), width.saturating_sub(2))
        .trim_end()
        .to_string();
    frame.render_widget(
        Text::from(vec![
            Span::styled(format!(" {header} "), looks.accent),
            Span::styled(format!(" {summary}"), looks.dim),
        ]),
        head,
    );
    if let Some(question) = model.question(width.saturating_sub(4), usize::from(list.height)) {
        let mut rows: Vec<Text> = question
            .head
            .iter()
            .map(|l| {
                Text::styled(
                    format!(" {}", fit(l, width.saturating_sub(2))),
                    looks.accent,
                )
            })
            .collect();
        rows.extend(
            question.body.iter().map(|l| {
                Text::styled(format!("   {}", fit(l, width.saturating_sub(3))), looks.dim)
            }),
        );
        rows.push(Text::styled(
            format!(" {}", fit(&question.foot, width.saturating_sub(2))),
            looks.accent,
        ));
        frame.render_widget(Paragraph::new(rows), list);
        frame.set_cursor_position((list.x + 1, list.y));
        frame.render_widget(Text::styled(format!(" {notice}"), looks.accent), said);
        return list;
    }
    model.set_width(width);
    let (lines, at) = model.lines(usize::from(list.height));
    let mut rows: Vec<Text> = Vec::with_capacity(lines.len());
    let mut cursor_pos: Option<(u16, u16)> = None;
    for (idx, line) in lines.iter().enumerate() {
        let row_y = rows.len();
        let is_at = at == Some(idx);
        let cursor_x = push_line(&mut rows, line, width, looks, fit);
        if is_at && row_y < usize::from(list.height) {
            let x = (cursor_x.min(width.saturating_sub(1))) as u16;
            cursor_pos = Some((list.x + x, list.y + row_y as u16));
        }
    }
    rows.truncate(usize::from(list.height));
    frame.render_widget(Paragraph::new(rows), list);
    if let Some((cx, cy)) = cursor_pos {
        frame.set_cursor_position((cx, cy));
    }
    frame.render_widget(Text::styled(format!(" {notice}"), looks.accent), said);
    list
}

fn push_line<'a>(
    rows: &mut Vec<Text<'a>>,
    line: &Line,
    width: usize,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> usize {
    match line {
        Line::Heading(text) => {
            rows.push(Text::styled(
                format!("   {}", fit(text, width.saturating_sub(4))),
                looks.accent,
            ));
            2
        }
        Line::Note(text) => {
            for chunk in wrap_plain(&clean(text), width.saturating_sub(6).max(8)) {
                rows.push(Text::styled(format!("     {chunk}"), looks.dim));
            }
            2
        }
        Line::Row {
            selected,
            text,
            marks,
        } => {
            let style = if *selected {
                looks.chosen
            } else {
                Style::new()
            };
            let marks = fit(marks, 24).trim_end().to_string();
            let room = width.saturating_sub(3 + marks.chars().count() + 4);
            rows.push(Text::from(vec![
                Span::styled(if *selected { "> " } else { "  " }, style),
                Span::styled(fit(text, room), style),
                Span::styled(
                    format!("  [{marks}]"),
                    if *selected { looks.chosen } else { looks.dim },
                ),
            ]));
            2
        }
        Line::Form(form_line) => push_form_line(rows, form_line, width, looks, fit),
    }
}

fn push_form_line<'a>(
    rows: &mut Vec<Text<'a>>,
    line: &FormLine,
    width: usize,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> usize {
    match line {
        FormLine::Tabs { account, .. } => {
            let acc = chilpa_i18n::t("Account");
            let int = chilpa_i18n::t("Integration");
            let text = if *account {
                format!("[{acc}]   {int}")
            } else {
                format!(" {acc}   [{int}]")
            };
            rows.push(Text::styled(
                format!("   {}", fit(&text, width.saturating_sub(4))),
                looks.accent,
            ));
            2
        }
        FormLine::Status { label, text } => {
            let combined = if text.is_empty() {
                label.clone()
            } else {
                format!("{label}: {text}")
            };
            for chunk in wrap_plain(&clean(&combined), width.saturating_sub(4).max(8)) {
                rows.push(Text::styled(format!("   {chunk}"), looks.accent));
            }
            2
        }
        FormLine::Note(text) => {
            for chunk in wrap_plain(&clean(text), width.saturating_sub(6).max(8)) {
                rows.push(Text::styled(format!("     {chunk}"), looks.dim));
            }
            2
        }
        FormLine::Text {
            selected,
            label,
            value,
            required,
        } => {
            let style = if *selected {
                looks.chosen
            } else {
                Style::new()
            };
            let marker = if *required { "*" } else { "" };
            let label_clean = fit(label, width.saturating_sub(10).max(6))
                .trim_end()
                .to_string();
            let prefix = format!(
                "{}{}{marker}: ",
                if *selected { "> " } else { "  " },
                label_clean
            );
            let prefix_w = cols(&prefix);
            let room = width.saturating_sub(prefix_w + 1);
            let shown = tail_fit(&clean(value), room);
            let cursor_x = prefix_w + cols(&shown);
            rows.push(Text::from(vec![
                Span::styled(prefix, style),
                Span::styled(shown, style),
            ]));
            cursor_x
        }
        FormLine::Secret {
            selected,
            label,
            dots,
            required,
        } => {
            let style = if *selected {
                looks.chosen
            } else {
                Style::new()
            };
            let marker = if *required { "*" } else { "" };
            let label_clean = fit(label, width.saturating_sub(10).max(6))
                .trim_end()
                .to_string();
            let prefix = format!(
                "{}{}{marker}: ",
                if *selected { "> " } else { "  " },
                label_clean
            );
            let prefix_w = cols(&prefix);
            let mask = "•".repeat((*dots).min(24));
            let cursor_x = prefix_w + cols(&mask);
            rows.push(Text::from(vec![
                Span::styled(prefix, style),
                Span::styled(mask, style),
            ]));
            cursor_x
        }
        FormLine::Toggle {
            selected,
            label,
            on,
        } => {
            let style = if *selected {
                looks.chosen
            } else {
                Style::new()
            };
            let mark = if *on {
                chilpa_i18n::t("on")
            } else {
                chilpa_i18n::t("off")
            };
            let room = width.saturating_sub(4 + cols(&mark) + 4);
            rows.push(Text::from(vec![
                Span::styled(if *selected { "> " } else { "  " }, style),
                Span::styled(fit(label, room), style),
                Span::styled(
                    format!("  [{mark}]"),
                    if *selected { looks.chosen } else { looks.dim },
                ),
            ]));
            2
        }
        FormLine::Select {
            selected,
            label,
            choice,
        } => {
            let style = if *selected {
                looks.chosen
            } else {
                Style::new()
            };
            let choice_clean = fit(choice, width / 2).trim_end().to_string();
            let room = width.saturating_sub(4 + cols(&choice_clean) + 6);
            rows.push(Text::from(vec![
                Span::styled(if *selected { "> " } else { "  " }, style),
                Span::styled(fit(label, room), style),
                Span::styled(format!(": < {choice_clean} >"), style),
            ]));
            2
        }
        FormLine::Copy {
            selected,
            label,
            value,
        } => {
            let style = if *selected {
                looks.chosen
            } else {
                Style::new()
            };
            let copy_tag = chilpa_i18n::t("copy");
            let room = width.saturating_sub(4 + cols(&copy_tag) + 6);
            let text = if value.is_empty() {
                label.clone()
            } else {
                format!("{label}: {value}")
            };
            rows.push(Text::from(vec![
                Span::styled(if *selected { "> " } else { "  " }, style),
                Span::styled(fit(&text, room), style),
                Span::styled(
                    format!("  [{copy_tag}]"),
                    if *selected { looks.chosen } else { looks.dim },
                ),
            ]));
            2
        }
        FormLine::Link { selected, label } => {
            let style = if *selected {
                looks.chosen
            } else {
                looks.accent
            };
            let label_clean = fit(label, width.saturating_sub(6)).trim_end().to_string();
            rows.push(Text::from(vec![
                Span::styled(if *selected { "> " } else { "  " }, style),
                Span::styled(format!("[{label_clean}]"), style),
            ]));
            2
        }
        FormLine::Url(url) => {
            // Already cut into rows of the full width (`Model::lines`): no indent and no border comes into a copy.
            rows.push(Text::raw(clean(url)));
            0
        }
        FormLine::Button {
            selected,
            label,
            destructive,
        } => {
            let style = if *selected {
                looks.chosen
            } else if *destructive {
                looks.accent
            } else {
                Style::new()
            };
            let label_clean = fit(label, width.saturating_sub(6)).trim_end().to_string();
            rows.push(Text::from(vec![
                Span::styled(if *selected { "> " } else { "  " }, style),
                Span::styled(format!("[{label_clean}]"), style),
            ]));
            2
        }
    }
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && *c != '\u{2028}' && *c != '\u{2029}')
        .collect()
}

fn cols(text: &str) -> usize {
    text.chars().map(|c| c.width().unwrap_or(0)).sum()
}

fn tail_fit(text: &str, room: usize) -> String {
    if cols(text) <= room {
        return text.to_string();
    }
    let mut kept = Vec::new();
    let mut used = 0;
    for c in text.chars().rev() {
        let w = c.width().unwrap_or(0);
        if used + w > room {
            break;
        }
        used += w;
        kept.push(c);
    }
    kept.into_iter().rev().collect()
}

fn wrap_plain(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width && !out.last().is_some_and(String::is_empty) {
            out.push(String::new());
            used = 0;
        }
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
        used += w;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn fit(text: &str, room: usize) -> String {
        text.chars()
            .filter(|c| !c.is_control())
            .take(room)
            .collect()
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn typing_mode_forwards_shortcut_letters_as_chars() {
        assert_eq!(input_for(key(KeyCode::Char('j')), false), Some(Input::Down));
        assert_eq!(
            input_for(key(KeyCode::Char('j')), true),
            Some(Input::Char('j'))
        );
        assert_eq!(
            input_for(key(KeyCode::Char('s')), false),
            Some(Input::Settings)
        );
        assert_eq!(
            input_for(key(KeyCode::Char('s')), true),
            Some(Input::Char('s'))
        );
        assert_eq!(
            input_for(key(KeyCode::Char('/')), false),
            Some(Input::Search)
        );
        assert_eq!(
            input_for(key(KeyCode::Char('/')), true),
            Some(Input::Char('/'))
        );
        assert_eq!(input_for(key(KeyCode::Tab), true), Some(Input::Tab));
    }

    #[test]
    fn draw_masks_secrets_and_shows_full_url_on_one_line() {
        let url = "https://auth.example.invalid/authorize?client=test&code=ABCD-1234&long=0123456789abcdef";
        let doc = format!(
            r#"{{
            "installed": [{{
                "id": "demo", "name": "Demo", "version": "1.0",
                "enabled": true, "settings": true
            }}],
            "settings_id": "demo",
            "form": {{
                "revision": {{"generation": 1, "page": "sign_in", "values": {{}}}},
                "form": {{
                    "fields": [
                        {{"key": "token", "control": {{"type": "secret"}}, "label": "API Token", "required": true}}
                    ]
                }},
                "links": [{{"label": "Sign in", "url": "{url}"}}]
            }}
        }}"#
        );
        let snap = chilpa_chiltuipa_plugins::read(&doc).unwrap();
        let mut model = Model::new(snap.clone());
        model.set_ssh(true);
        assert_eq!(
            model.input(Input::Settings),
            chilpa_chiltuipa_plugins::Request::OpenSettings {
                id: "demo".into(),
                page: None
            }
        );
        model.update(snap);
        for c in "secret-xyz".chars() {
            model.input(Input::Char(c));
        }

        let mut term = Terminal::new(TestBackend::new(120, 14)).unwrap();
        let looks = Looks {
            accent: Style::new(),
            dim: Style::new(),
            chosen: Style::new(),
        };
        term.draw(|frame| {
            draw(frame, frame.area(), &mut model, &looks, fit);
        })
        .unwrap();

        let screen = term
            .backend()
            .buffer()
            .content()
            .chunks(120)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !screen.contains("secret-xyz"),
            "secret leaked on screen: {screen}"
        );
        assert!(
            screen.contains("••••••••••"),
            "secret dots missing: {screen}"
        );
        assert!(
            screen.lines().any(|line| line.contains(url)),
            "sign-in URL must sit on one unwrapped line: {screen}"
        );
    }

    fn screen_of(term: &Terminal<TestBackend>, width: usize) -> Vec<String> {
        term.backend()
            .buffer()
            .content()
            .chunks(width)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
            .collect()
    }

    #[test]
    fn a_long_wrapped_note_above_the_field_keeps_the_field_and_cursor_on_screen() {
        let snap =
            chilpa_chiltuipa_plugins::read(r#"{"installed":[{"id":"a","name":"A","version":"1"}]}"#).unwrap();
        let mut model = Model::new(snap);
        model.input(Input::Zip);
        let mut term = Terminal::new(TestBackend::new(30, 6)).unwrap();
        let looks = Looks {
            accent: Style::new(),
            dim: Style::new(),
            chosen: Style::new(),
        };
        term.draw(|frame| {
            draw(frame, frame.area(), &mut model, &looks, fit);
        })
        .unwrap();
        let screen = screen_of(&term, 30);
        let field = screen
            .iter()
            .position(|r| r.contains("ZIP file*"))
            .unwrap_or_else(|| panic!("{}", screen.join("\n")));
        let cursor = term.get_cursor_position().unwrap();
        assert_eq!(usize::from(cursor.y), field, "{}", screen.join("\n"));
        // The page and the mouse see the same rows the screen shows.
        let (lines, at) = model.lines(5);
        assert_eq!(lines.len(), 5);
        assert_eq!(at, Some(field - 1));
    }

    #[test]
    fn a_long_sign_in_address_is_whole_on_full_rows_without_indent() {
        let url = format!("https://auth.example.invalid/authorize?state={}", "0123456789".repeat(26))[..300].to_string();
        let doc = format!(
            r#"{{"installed":[{{"id":"demo","name":"Demo","version":"1.0","enabled":true,"settings":true}}],"settings_id":"demo",
                "form":{{"revision":1,"form":{{"fields":[]}},"links":[{{"label":"Sign in","url":"{url}"}}]}}}}"#
        );
        let snap = chilpa_chiltuipa_plugins::read(&doc).unwrap();
        let mut model = Model::new(snap.clone());
        model.set_ssh(true);
        model.input(Input::Settings);
        model.update(snap);
        let looks = Looks { accent: Style::new(), dim: Style::new(), chosen: Style::new() };
        // In the short window the address is whole only because the link goes to its top.
        for height in [24, 7] {
            let mut term = Terminal::new(TestBackend::new(80, height)).unwrap();
            term.draw(|frame| {
                draw(frame, frame.area(), &mut model, &looks, fit);
            })
            .unwrap();
            let screen = screen_of(&term, 80);
            let first = screen.iter().position(|row| row.starts_with("https://")).unwrap_or_else(|| panic!("{}", screen.join("\n")));
            assert_eq!(screen[first..first + 4].concat().trim_end(), url, "{}", screen.join("\n"));
            let (lines, _) = model.lines(usize::from(height) - 1);
            assert_eq!(lines.iter().filter(|l| matches!(l, Line::Form(FormLine::Url(_)))).count(), 4);
        }
    }
}
