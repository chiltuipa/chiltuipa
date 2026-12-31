//! Draws the plugins page and reads its keys. What the page means is in
//! `chilpa-chiltuipa-plugins`; this only puts it in cells.
//!
//! Invariants: the terminal cursor sits on the selected row or field (a screen
//! reader follows it); every text, plugin text above all, comes through the
//! caller's `fit`, which strips control characters; secrets are drawn only as
//! fixed-length dot runs; browser URLs sit on their own borderless rows, never
//! truncated, so SSH users can copy them.

use chilpa_chiltuipa_plugins::form::FormLine;
use chilpa_chiltuipa_plugins::{DetailLine, Input, Line, Model, Tab};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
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
            KeyCode::Enter if press => Input::Enter,
            KeyCode::Esc if press => Input::Esc,
            KeyCode::Backspace => Input::Backspace,
            KeyCode::Delete if press => Input::Clear,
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
        KeyCode::Enter if press => Input::Enter,
        KeyCode::Char('e') if press => Input::Toggle,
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

/// Draws the page in `area`. Gives back where the interactive list is, for the mouse.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> Rect {
    draw_panes(frame, area, model, looks, fit).0
}

/// Draws the page in `area` and returns `(left_list, right_pane)` areas for mouse hit testing.
pub fn draw_panes(
    frame: &mut Frame,
    area: Rect,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> (Rect, Rect) {
    draw_panes_with_icon(frame, area, model, looks, fit, None)
}

/// Like [`draw_panes`], with an optional heading sign placed before the title when it fits.
pub fn draw_panes_with_icon(
    frame: &mut Frame,
    area: Rect,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
    icon: Option<&str>,
) -> (Rect, Rect) {
    let width = usize::from(area.width);
    model.set_width(width);
    let notice = fit(&model.notice, width.saturating_sub(1))
        .trim_end()
        .to_string();
    let reader = model.reader();
    let narrow = model.narrow();
    let left_width = (width / 3).clamp(28, 44);
    let gap = 1usize;
    let right_width = width.saturating_sub(left_width + gap);
    let wide = !reader && !narrow && !model.settings_need_full_width(right_width);
    let show_tabs = if wide { true } else { model.in_list_view() && !model.asking() };
    let [head, tabs_area, main, said] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(u16::from(show_tabs)),
        Constraint::Min(1),
        Constraint::Length(u16::from(!notice.is_empty())),
    ])
    .areas(area);

    let summary = fit(&model.summary(), width.saturating_sub(1))
        .trim_end()
        .to_string();
    let raw_header = model.header_title();
    let header_text = match icon.filter(|s| {
        Span::raw(*s).width() + 1 + Span::raw(raw_header.as_str()).width() + 2 <= width
    }) {
        Some(s) => format!("{s} {raw_header}"),
        None => raw_header,
    };
    let header = fit(&header_text, width.saturating_sub(2))
        .trim_end()
        .to_string();
    frame.render_widget(
        Text::from(vec![
            Span::styled(format!(" {header} "), looks.accent),
            Span::styled(format!(" {summary}"), looks.dim),
        ]),
        head,
    );
    if show_tabs {
        frame.render_widget(
            Text::styled(
                format!("   {}", fit(&model.tab_bar_line(), width.saturating_sub(4))),
                looks.accent,
            ),
            tabs_area,
        );
    }

    let result = if wide {
        draw_wide(frame, main, left_width, model, looks, fit)
    } else if reader {
        draw_reader(frame, main, model, looks, fit)
    } else {
        draw_narrow(frame, main, model, looks, fit)
    };

    frame.render_widget(Text::styled(format!(" {notice}"), looks.accent), said);
    result
}

fn draw_wide(
    frame: &mut Frame,
    main: Rect,
    left_width: usize,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> (Rect, Rect) {
    let [left_pane, _gap, right_pane] = Layout::horizontal([
        Constraint::Length(left_width as u16),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(main);
    let left_focus = model.in_list_view() && !model.asking();
    let left_list = draw_left_pane(frame, left_pane, model, looks, fit, left_focus);
    let rw = usize::from(right_pane.width);
    if let Some(question) = model.question(rw.saturating_sub(4), usize::from(right_pane.height)) {
        draw_question(frame, right_pane, &question, looks, fit);
        return (Rect::default(), right_pane);
    }
    if !model.in_list_view() {
        model.set_pane_width(rw);
        draw_lines_pane(frame, right_pane, model, looks, fit, true);
        return (right_pane, right_pane);
    }
    let (lines, more_below) = model.detail_lines(rw, usize::from(right_pane.height));
    draw_detail(frame, right_pane, &lines, more_below, false, looks, fit);
    (left_list, right_pane)
}

fn draw_narrow(
    frame: &mut Frame,
    main: Rect,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> (Rect, Rect) {
    let w = usize::from(main.width);
    if let Some(question) = model.question(w.saturating_sub(4), usize::from(main.height)) {
        draw_question(frame, main, &question, looks, fit);
        return (Rect::default(), main);
    }
    if !model.in_list_view() {
        model.set_pane_width(w);
        draw_lines_pane(frame, main, model, looks, fit, true);
        return (main, main);
    }
    if model.in_narrow_right() {
        let (lines, more_below) = model.detail_lines(w.saturating_sub(2), usize::from(main.height));
        let inner = Rect {
            x: main.x + u16::from(main.width > 2),
            width: main.width.saturating_sub(1),
            ..main
        };
        draw_detail(frame, inner, &lines, more_below, true, looks, fit);
        frame.set_cursor_position((inner.x, inner.y));
        return (Rect::default(), main);
    }
    let list_area = draw_left_pane(frame, main, model, looks, fit, true);
    (list_area, Rect::default())
}

fn draw_reader(
    frame: &mut Frame,
    main: Rect,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) -> (Rect, Rect) {
    let w = usize::from(main.width);
    if let Some(question) = model.question(w.saturating_sub(4), usize::from(main.height)) {
        draw_question(frame, main, &question, looks, fit);
        return (Rect::default(), main);
    }
    if !model.in_list_view() {
        model.set_pane_width(w);
        draw_lines_pane(frame, main, model, looks, fit, true);
        return (main, Rect::default());
    }
    let show_search =
        model.tab() == Tab::Catalog && (model.searching() || !model.query().is_empty());
    let [search_area, rest] = Layout::vertical([
        Constraint::Length(u16::from(show_search)),
        Constraint::Min(1),
    ])
    .areas(main);
    if show_search {
        draw_search_line(frame, search_area, model, looks, fit, model.searching());
    }
    let list_count = model.left_count();
    let rest_h = usize::from(rest.height);
    let detail_want = model.detail_count(w.saturating_sub(2));
    let list_h = if rest_h <= 2 {
        rest_h
    } else if list_count + 1 + detail_want <= rest_h {
        list_count
    } else {
        let detail_share = detail_want.min(rest_h.div_ceil(2));
        list_count.min(rest_h.saturating_sub(detail_share + 1)).max(1)
    };
    let [list_area, gap_area, detail_area] = Layout::vertical([
        Constraint::Length(list_h as u16),
        Constraint::Length(u16::from(rest_h > list_h + 1)),
        Constraint::Min(0),
    ])
    .areas(rest);
    let _ = gap_area;
    let (lines, at) = model.left_lines(usize::from(list_area.height));
    // An empty list has no row: the cursor stands on the note that says so.
    let at = at.or_else(|| lines.iter().rposition(|line| matches!(line, Line::Note(_))));
    render_lines(
        frame,
        list_area,
        &lines,
        RenderOpts { at, set_cursor: !model.searching(), reader: true },
        looks,
        fit,
    );
    if detail_area.height > 0 {
        let (dlines, more_below) =
            model.detail_lines(w.saturating_sub(2), usize::from(detail_area.height));
        let inner = Rect {
            x: detail_area.x + u16::from(detail_area.width > 2),
            width: detail_area.width.saturating_sub(2),
            ..detail_area
        };
        draw_detail(frame, inner, &dlines, more_below, false, looks, fit);
    }
    (list_area, Rect::default())
}

fn draw_left_pane(
    frame: &mut Frame,
    area: Rect,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
    set_cursor: bool,
) -> Rect {
    let show_search =
        model.tab() == Tab::Catalog && (model.searching() || !model.query().is_empty());
    let [search_area, list_area] = Layout::vertical([
        Constraint::Length(u16::from(show_search)),
        Constraint::Min(1),
    ])
    .areas(area);
    if show_search {
        draw_search_line(
            frame,
            search_area,
            model,
            looks,
            fit,
            set_cursor && model.searching(),
        );
    }
    model.set_pane_width(usize::from(list_area.width));
    let (lines, at) = model.left_lines(usize::from(list_area.height));
    render_lines(
        frame,
        list_area,
        &lines,
        RenderOpts { at, set_cursor: set_cursor && !model.searching(), reader: false },
        looks,
        fit,
    );
    list_area
}

fn draw_search_line(
    frame: &mut Frame,
    area: Rect,
    model: &Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
    focus_cursor: bool,
) {
    let w = usize::from(area.width);
    let prefix = " /";
    let room = w.saturating_sub(prefix.len() + 1);
    let shown = tail_fit(&clean(&fit(model.query(), model.query().len())), room);
    let style = if model.searching() {
        looks.accent
    } else {
        looks.dim
    };
    frame.render_widget(Text::styled(format!("{prefix}{shown}"), style), area);
    if focus_cursor && area.height > 0 {
        let cx = (prefix.len() + cols(&shown)).min(w.saturating_sub(1)) as u16;
        frame.set_cursor_position((area.x + cx, area.y));
    }
}

fn draw_question(
    frame: &mut Frame,
    area: Rect,
    question: &chilpa_chiltuipa_plugins::Question,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) {
    let w = usize::from(area.width);
    let mut rows: Vec<Text> = question
        .head
        .iter()
        .map(|l| Text::styled(format!(" {}", fit(l, w.saturating_sub(2))), looks.accent))
        .collect();
    rows.extend(
        question
            .body
            .iter()
            .map(|l| Text::styled(format!("   {}", fit(l, w.saturating_sub(3))), looks.dim)),
    );
    rows.push(Text::styled(
        format!(" {}", fit(&question.foot, w.saturating_sub(2))),
        looks.accent,
    ));
    frame.render_widget(Paragraph::new(rows), area);
    if area.height > 0 && area.width > 1 {
        frame.set_cursor_position((area.x + 1, area.y));
    }
}

fn draw_lines_pane(
    frame: &mut Frame,
    area: Rect,
    model: &mut Model,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
    set_cursor: bool,
) {
    let reader = model.reader();
    let (lines, at) = model.lines(usize::from(area.height));
    render_lines(frame, area, &lines, RenderOpts { at, set_cursor, reader }, looks, fit);
}

/// Cursor and formatting options for [`render_lines`].
struct RenderOpts {
    at: Option<usize>,
    set_cursor: bool,
    reader: bool,
}

fn render_lines(
    frame: &mut Frame,
    area: Rect,
    lines: &[Line],
    opts: RenderOpts,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) {
    let width = usize::from(area.width);
    let mut rows: Vec<Text> = Vec::with_capacity(lines.len());
    let mut cursor_pos: Option<(u16, u16)> = None;
    for (idx, line) in lines.iter().enumerate() {
        let row_y = rows.len();
        let is_at = opts.at == Some(idx);
        let cursor_x = push_line(&mut rows, line, width, looks, fit, opts.reader);
        if is_at && row_y < usize::from(area.height) {
            let x = (cursor_x.min(width.saturating_sub(1))) as u16;
            cursor_pos = Some((area.x + x, area.y + row_y as u16));
        }
    }
    rows.truncate(usize::from(area.height));
    frame.render_widget(Paragraph::new(rows), area);
    if opts.set_cursor {
        if let Some((cx, cy)) = cursor_pos {
            frame.set_cursor_position((cx, cy));
        }
    }
}

fn draw_detail(
    frame: &mut Frame,
    area: Rect,
    lines: &[DetailLine],
    more_below: bool,
    narrow: bool,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
) {
    let w = usize::from(area.width);
    if w == 0 || area.height == 0 {
        return;
    }
    let mut rows: Vec<Text> = lines
        .iter()
        .map(|line| match line {
            DetailLine::Title(t) => Text::styled(
                fit(t, w).trim_end().to_string(),
                looks.accent.add_modifier(Modifier::BOLD),
            ),
            DetailLine::Heading(t) => {
                Text::styled(fit(t, w).trim_end().to_string(), looks.accent)
            }
            DetailLine::Text(t) => Text::raw(fit(t, w).trim_end().to_string()),
            DetailLine::Dim(t) => Text::styled(fit(t, w).trim_end().to_string(), looks.dim),
            DetailLine::Blank => Text::raw(String::new()),
        })
        .collect();
    if more_below && area.height >= 2 {
        let hint = if narrow {
            chilpa_chiltuipa_lang::t("More below: Down scrolls.")
        } else {
            chilpa_chiltuipa_lang::t("More below: PageDown scrolls.")
        };
        if rows.len() >= usize::from(area.height) {
            rows.truncate(usize::from(area.height) - 1);
        }
        rows.push(Text::styled(
            fit(&hint, w).trim_end().to_string(),
            looks.dim,
        ));
    }
    frame.render_widget(Paragraph::new(rows), area);
}

fn push_line<'a>(
    rows: &mut Vec<Text<'a>>,
    line: &Line,
    width: usize,
    looks: &Looks,
    fit: fn(&str, usize) -> String,
    reader: bool,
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
            let marks_cap = if reader {
                width.saturating_sub(20).max(16)
            } else {
                (width / 2).clamp(11, 16)
            };
            let marks = fit(marks, marks_cap).trim_end().to_string();
            let room = width.saturating_sub(2 + cols(&marks) + 4);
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
            let acc = chilpa_chiltuipa_lang::t("Account");
            let int = chilpa_chiltuipa_lang::t("Integration");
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
            clearing,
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
            let mask = if *clearing {
                format!("[{}]", chilpa_chiltuipa_lang::t("clear"))
            } else {
                "•".repeat((*dots).min(24))
            };
            let cursor_x = prefix_w + cols(&mask);
            // An empty optional secret keeps the stored one; how to clear it is said where one types.
            let how = if *selected && !*required && !*clearing && *dots == 0 {
                fit(&format!(" {}", chilpa_chiltuipa_lang::t("Delete clears the stored value")), width.saturating_sub(cursor_x)).trim_end().to_string()
            } else {
                String::new()
            };
            rows.push(Text::from(vec![
                Span::styled(prefix, style),
                Span::styled(mask, style),
                Span::styled(how, looks.dim),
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
                chilpa_chiltuipa_lang::t("on")
            } else {
                chilpa_chiltuipa_lang::t("off")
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
            let copy_tag = chilpa_chiltuipa_lang::t("copy");
            let room = chilpa_chiltuipa_plugins::copy_text_room(width, cols(&copy_tag));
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
    chilpa_chiltuipa_plugins::text_width(text)
}

fn tail_fit(text: &str, room: usize) -> String {
    if cols(text) <= room {
        return text.to_string();
    }
    let mut kept = Vec::new();
    let mut used = 0;
    for (piece, w) in chilpa_chiltuipa_plugins::pieces(text).into_iter().rev() {
        if used + w > room {
            break;
        }
        used += w;
        kept.push(piece);
    }
    kept.into_iter().rev().collect()
}

fn wrap_plain(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = vec![String::new()];
    let mut used = 0;
    for (piece, w) in chilpa_chiltuipa_plugins::pieces(text) {
        if used + w > width && !out.last().is_some_and(String::is_empty) {
            out.push(String::new());
            used = 0;
        }
        if let Some(last) = out.last_mut() {
            last.push_str(&piece);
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
        assert_eq!(input_for(key(KeyCode::Delete), true), Some(Input::Clear));
        assert_eq!(input_for(key(KeyCode::Delete), false), Some(Input::Remove));
    }

    #[test]
    fn an_empty_optional_secret_says_how_to_clear_the_stored_one() {
        let doc = r#"{
            "installed": [{"id": "demo", "name": "Demo", "version": "1.0", "enabled": true, "settings": true}],
            "settings_id": "demo",
            "form": {"revision": 1, "form": {"fields": [
                {"key": "token", "control": {"type": "secret"}, "label": "API Token", "required": false}
            ]}}
        }"#;
        let snap = chilpa_chiltuipa_plugins::read(doc).unwrap();
        let mut model = Model::new(snap.clone());
        model.input(Input::Settings);
        model.update(snap);
        let looks = Looks { accent: Style::new(), dim: Style::new(), chosen: Style::new() };
        let drawn = |model: &mut Model| {
            let mut term = Terminal::new(TestBackend::new(120, 14)).unwrap();
            term.draw(|frame| {
                draw(frame, frame.area(), model, &looks, fit);
            })
            .unwrap();
            term.backend().buffer().content().iter().map(|cell| cell.symbol()).collect::<String>()
        };
        assert!(drawn(&mut model).contains("API Token:  Delete clears the stored value"));
        model.input(Input::Clear);
        let marked = drawn(&mut model);
        assert!(marked.contains("API Token: [clear]") && !marked.contains("Delete clears"), "{marked}");
        model.input(Input::Char('x'));
        assert!(!drawn(&mut model).contains("clear"));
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

    fn rich_model() -> Model {
        let perms: Vec<String> = (1..=18)
            .map(|n| format!("\"read remote catalog entry number {n} from example.org\""))
            .collect();
        let doc = format!(
            r#"{{
                "installed": [
                    {{"id":"a.one","name":"Alpha","version":"1.2.3","author":"Alice","description":"First installed plugin for testing","enabled":true,"settings":true,"permissions":[{}]}},
                    {{"id":"b.two","name":"Beta","version":"2.0.0","author":"Bob","description":"Second installed plugin","enabled":false,"permissions":["local files"]}}
                ],
                "native_catalog": [
                    {{"id":"c.cat","name":"GammaRadio","version":"0.9.1","author":"Carol","description":"Catalog radio plugin","repository_id":"native","digest":{{"algorithm":"sha256","value":"deadbeef12345678"}}}},
                    {{"id":"d.pod","name":"DeltaPods","version":"0.4.0","author":"Dan","description":"Podcast catalog plugin","repository_id":"native","third_party":true,"third_party_by":"Dan"}}
                ],
                "web_sign_in": false
            }}"#,
            perms.join(",")
        );
        let mut model = Model::new(chilpa_chiltuipa_plugins::read(&doc).unwrap());
        model.set_arm(std::time::Duration::ZERO);
        let updates = chilpa_chiltuipa_plugins::read_updates(
            r#"{"items":[{"id":"a.one","repository":"native","name":"Alpha","version":"1.3.0","adapter":"native","phase":"review","message":"Adds network access"}]}"#,
        )
        .unwrap();
        model.update_notifications(updates);
        model
    }

    fn render_at(model: &mut Model, width: u16, height: u16) -> (Vec<String>, (u16, u16), (Rect, Rect)) {
        let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
        let looks = Looks {
            accent: Style::new(),
            dim: Style::new(),
            chosen: Style::new(),
        };
        let mut panes = (Rect::default(), Rect::default());
        term.draw(|frame| {
            panes = draw_panes(frame, frame.area(), model, &looks, fit);
        })
        .unwrap();
        let screen = screen_of(&term, usize::from(width));
        let cursor = term.get_cursor_position().map_or((0, 0), |p| (p.x, p.y));
        (screen, cursor, panes)
    }

    fn left_slice(row: &str, w: u16) -> String {
        row.chars().take(usize::from(w)).collect()
    }

    fn right_slice(row: &str, x: u16) -> String {
        row.chars().skip(usize::from(x)).collect()
    }

    #[test]
    fn two_panes_at_160x45_and_100x30_across_all_three_tabs() {
        for (w, h, want_left_w) in [(160u16, 45u16, 44u16), (100, 30, 33)] {
            let mut m = rich_model();
            let (screen, _, (left, right)) = render_at(&mut m, w, h);
            assert_eq!(left.width, want_left_w, "{w}x{h}");
            assert_eq!(right.x, left.right() + 1, "1-col gap expected at {w}x{h}");
            let joined = screen.join("\n");
            // Left has one row per plugin (no description/permissions inside left), right has details.
            let row_a = screen.iter().position(|r| left_slice(r, left.width).contains("Alpha")).unwrap();
            let row_b = screen.iter().position(|r| left_slice(r, left.width).contains("Beta")).unwrap();
            assert_eq!(row_b, row_a + 1, "left must be one row per plugin:\n{joined}");
            assert!(screen.iter().any(|r| right_slice(r, right.x).contains("Author: Alice")));
            assert!(screen.iter().any(|r| right_slice(r, right.x).contains("Version: 1.2.3")));
            assert!(screen.iter().any(|r| right_slice(r, right.x).contains("First installed plugin")));
            assert!(screen.iter().any(|r| right_slice(r, right.x).contains("It asks to be allowed to:")));

            // Moving down follows selection on the right without moving left rows.
            m.input(Input::Down);
            let (after, _, _) = render_at(&mut m, w, h);
            assert_eq!(after.iter().position(|r| left_slice(r, left.width).contains("Alpha")), Some(row_a));
            assert_eq!(after.iter().position(|r| left_slice(r, left.width).contains("Beta")), Some(row_b));
            assert!(after.iter().any(|r| right_slice(r, right.x).contains("Author: Bob")));

            // Catalog tab + search stays on the left.
            m.input(Input::Tab);
            m.input(Input::Search);
            for c in "Delta".chars() {
                m.input(Input::Char(c));
            }
            let (cat, _, _) = render_at(&mut m, w, h);
            assert!(cat.iter().any(|r| left_slice(r, left.width).contains("/Delta")), "{cat:?}");
            assert!(cat.iter().any(|r| right_slice(r, right.x).contains("Podcast catalog plugin")), "{cat:?}");
            assert!(cat.iter().any(|r| right_slice(r, right.x).contains("chilpa-web-sign-in")), "{cat:?}");

            // Updates tab.
            m.input(Input::Esc);
            m.input(Input::Tab);
            let (upd, _, _) = render_at(&mut m, w, h);
            assert!(upd.iter().any(|r| left_slice(r, left.width).contains("Alpha")), "{upd:?}");
            assert!(upd.iter().any(|r| right_slice(r, right.x).contains("Permission review required")), "{upd:?}");
            assert!(upd.iter().any(|r| right_slice(r, right.x).contains("Adds network access")), "{upd:?}");
        }
    }

    #[test]
    fn narrow_70x24_and_40x15_open_right_and_go_back_with_esc() {
        for (w, h) in [(70u16, 24u16), (40, 15)] {
            let mut m = rich_model();
            let (left_screen, _, (left, right)) = render_at(&mut m, w, h);
            assert_eq!(left.width, w);
            assert_eq!(right.width, 0);
            let joined_left = left_screen.join("\n");
            assert!(joined_left.contains("Alpha") && joined_left.contains("Beta"), "{joined_left}");
            assert!(!joined_left.contains("First installed plugin"), "{joined_left}");

            m.input(Input::Enter);
            let (right_screen, _, (left2, right2)) = render_at(&mut m, w, h);
            assert_eq!(left2.width, 0);
            assert_eq!(right2.width, w);
            let joined_right = right_screen.join("\n");
            assert!(joined_right.contains("Author: Alice"), "{joined_right}");
            assert!(joined_right.contains("Version: 1.2.3"), "{joined_right}");

            m.input(Input::Esc);
            let (back_screen, _, _) = render_at(&mut m, w, h);
            assert!(back_screen.join("\n").contains("Beta"), "{back_screen:?}");
        }
    }

    #[test]
    fn permission_rule_counts_right_side_rows_before_yes_is_accepted() {
        let mut m = rich_model();
        m.input(Input::Down); // Beta (off)
        assert_eq!(m.input(Input::Toggle), chilpa_chiltuipa_plugins::Request::Review("b.two".into()));
        let mut snap = chilpa_chiltuipa_plugins::read(
            r#"{"installed":[{"id":"a.one","name":"Alpha","version":"1.0","enabled":true},{"id":"b.two","name":"Beta","version":"2.0","enabled":false}]}"#,
        )
        .unwrap();
        let many_perms: Vec<String> = (0..22)
            .map(|i| format!("connect to remote audio service host-{i}.example.org"))
            .collect();
        snap.approval = Some(chilpa_chiltuipa_plugins::read::Approval {
            id: "b.two".into(),
            name: "Beta".into(),
            version: "2.0".into(),
            permissions: many_perms,
            revision: "rev-long".into(),
            complete: true,
            update: false,
            local_update: false,
            path: String::new(),
            repository: String::new(),
        });
        m.update(snap);
        let (screen, _, (_, right)) = render_at(&mut m, 100, 18);
        assert!(screen.iter().any(|r| right_slice(r, right.x).contains("More below: Down scrolls.")), "{screen:?}");
        assert_eq!(m.input(Input::Yes), chilpa_chiltuipa_plugins::Request::Nothing);
        m.input(Input::End);
        let (end_screen, _, _) = render_at(&mut m, 100, 18);
        assert!(end_screen.iter().any(|r| right_slice(r, right.x).contains("Allow this and turn it on?")), "{end_screen:?}");
        assert!(matches!(m.input(Input::Yes), chilpa_chiltuipa_plugins::Request::Enable { .. }));
    }

    #[test]
    fn ssh_sign_in_gets_full_width_when_right_pane_is_too_narrow_and_stays_right_when_wide_enough() {
        let short_url = "https://auth.example.test/go?c=ABCD";
        let long_url = format!("https://auth.example.invalid/authorize?state={}", "0123456789".repeat(12));
        for (url, w, expect_full) in [(short_url, 160u16, false), (long_url.as_str(), 100u16, true)] {
            let doc = format!(
                r#"{{"installed":[{{"id":"demo","name":"Demo","version":"1.0","enabled":true,"settings":true}}],"settings_id":"demo",
                    "form":{{"revision":1,"form":{{"fields":[{{"key":"code","label":"Code","control":{{"type":"copy"}}}}]}},"values":{{"code":"ABCD-1234"}},"links":[{{"label":"Sign in","url":"{url}"}}]}}}}"#
            );
            let snap = chilpa_chiltuipa_plugins::read(&doc).unwrap();
            let mut model = Model::new(snap.clone());
            model.set_ssh(true);
            model.input(Input::Settings);
            model.update(snap);
            let (screen, _, (left, _)) = render_at(&mut model, w, 24);
            let joined = screen.join("\n");
            if expect_full {
                assert_eq!(left.x, 0);
                assert_eq!(left.width, w);
                assert!(screen.iter().any(|r| r.starts_with("https://")), "{joined}");
            } else {
                assert!(left.width < w);
                assert!(joined.contains(url), "{joined}");
            }
        }
    }

    #[test]
    fn screen_reader_mode_draws_one_column_with_cursor_on_selected_row() {
        let mut m = rich_model();
        m.set_reader(true);
        let (screen, cursor, (left, right)) = render_at(&mut m, 100, 30);
        assert_eq!(right.width, 0);
        assert_eq!(left.width, 100);
        assert!(cursor.0 < 4, "cursor must sit at row start for screen reader: {cursor:?}");
        assert!(screen[usize::from(cursor.1)].contains("Alpha"), "{screen:?}");
        // Detail appears in fixed order below the list.
        let detail_y = screen.iter().position(|r| r.contains("Author: Alice")).unwrap();
        assert!(detail_y > usize::from(cursor.1), "{screen:?}");
    }

    #[test]
    fn an_empty_list_says_so_once_in_screen_reader_mode_with_the_cursor_on_it() {
        let mut m = Model::new(chilpa_chiltuipa_plugins::read(r#"{"installed":[]}"#).unwrap());
        m.set_reader(true);
        let (screen, cursor, _) = render_at(&mut m, 100, 30);
        assert_eq!(screen.iter().filter(|r| r.contains("No plugin is installed.")).count(), 1, "{screen:?}");
        assert!(cursor.0 < 4 && screen[usize::from(cursor.1)].contains("No plugin is installed."), "{cursor:?} {screen:?}");
    }

    #[test]
    fn eighty_cols_long_third_party_and_permission_questions_never_hide_words_before_yes() {
        let long_name = "Very Long Third Party Audio Streaming Plugin Name";
        let long_author = "Independent Long Author Organization Name";
        let doc = format!(
            r#"{{
                "installed": [{{"id":"com.example.very.long.plugin.id","name":"{long_name}","version":"1.0","enabled":false,"permissions":["stream audio"]}}],
                "native_catalog": [{{"id":"ext.long","name":"{long_name}","version":"1.0","repository_id":"third-party","third_party":true,"third_party_by":"{long_author}"}}]
            }}"#
        );
        let mut m = Model::new(chilpa_chiltuipa_plugins::read(&doc).unwrap());
        m.set_arm(std::time::Duration::ZERO);
        m.input(Input::Tab);
        m.input(Input::Install);
        let (screen, _, _) = render_at(&mut m, 80, 24);
        let joined = screen.join("\n");
        let norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(norm.contains("not chiltuipa.") && norm.contains(long_author), "{joined}");

        let mut m2 = Model::new(chilpa_chiltuipa_plugins::read(&doc).unwrap());
        m2.set_arm(std::time::Duration::ZERO);
        m2.input(Input::Toggle);
        let mut snap = chilpa_chiltuipa_plugins::read(&doc).unwrap();
        snap.approval = Some(chilpa_chiltuipa_plugins::read::Approval {
            id: "com.example.very.long.plugin.id".into(),
            name: long_name.into(),
            version: "1.0".into(),
            permissions: vec!["access network".into()],
            revision: "rev-80".into(),
            complete: true,
            update: false,
            local_update: false,
            path: String::new(),
            repository: String::new(),
        });
        m2.update(snap);
        let (s2, _, _) = render_at(&mut m2, 80, 24);
        let j2 = s2.join("\n");
        assert!(j2.contains("com.example.very.long.plugin.id"), "{j2}");
    }

    #[test]
    fn reader_mode_catalog_of_30_plugins_at_80x24_shows_details_hint_and_scrolls() {
        let entries: Vec<String> = (1..=30)
            .map(|n| format!(r#"{{"id":"p.{n}","name":"Plugin {n}","version":"1.0","author":"Author {n}","description":"Detailed description for plugin {n}","repository_id":"native","unavailable":"Needs helper-{n}"}}"#))
            .collect();
        let doc = format!(r#"{{"installed":[],"native_catalog":[{}]}}"#, entries.join(","));
        let mut m = Model::new(chilpa_chiltuipa_plugins::read(&doc).unwrap());
        m.set_reader(true);
        m.input(Input::Tab);
        let (screen, _, _) = render_at(&mut m, 80, 24);
        let joined = screen.join("\n");
        assert!(joined.contains("Detailed description for plugin 1"), "description missing:\n{joined}");
        assert!(joined.contains("More below: PageDown scrolls."), "hint missing:\n{joined}");
        m.input(Input::PageDown);
        let (scrolled, _, _) = render_at(&mut m, 80, 24);
        let j2 = scrolled.join("\n");
        assert!(j2.contains("Needs helper-1"), "PageDown did not scroll details:\n{j2}");
    }

    #[test]
    fn eighty_cols_left_list_does_not_truncate_unavailable_or_third_party() {
        let doc = r#"{
            "installed": [{"id":"a","name":"Alpha","version":"1.0","unavailable":"Needs bwrap"}],
            "native_catalog": [{"id":"b","name":"Beta","version":"1.0","repository_id":"third-party","third_party":true}]
        }"#;
        let mut m = Model::new(chilpa_chiltuipa_plugins::read(doc).unwrap());
        let (s1, _, _) = render_at(&mut m, 80, 24);
        assert!(s1.join("\n").contains("[unavailable]"), "{}", s1.join("\n"));
        m.input(Input::Tab);
        let (s2, _, _) = render_at(&mut m, 80, 24);
        assert!(s2.join("\n").contains("[third-party]"), "{}", s2.join("\n"));
    }

    #[test]
    fn copy_code_at_limit_at_80x24_is_never_truncated() {
        let code = "0123456789abcdef0123456789abcdef1234"; // 36 chars
        let doc = format!(
            r#"{{"installed":[{{"id":"demo","name":"Demo","version":"1.0","enabled":true,"settings":true}}],"settings_id":"demo",
                "form":{{"revision":1,"form":{{"fields":[{{"key":"id","label":"ID","control":{{"type":"copy"}}}}]}},"values":{{"id":"{code}"}}}}}}"#
        );
        let snap = chilpa_chiltuipa_plugins::read(&doc).unwrap();
        let mut m = Model::new(snap.clone());
        m.input(Input::Settings);
        m.update(snap);
        let (screen, _, _) = render_at(&mut m, 80, 24);
        let joined = screen.join("\n");
        assert!(joined.contains(code), "copy code was truncated at 80x24:\n{joined}");
    }

    #[test]
    fn narrow_catalog_shows_missing_system_packages_before_i_installs() {
        let doc = r#"{
            "installed": [],
            "native_catalog": [{"id":"c.cat","name":"Cat","version":"1.0","repository_id":"native"}],
            "process_plugins": {"available": false, "reason": "Process plugins need /usr/bin/bwrap, which is not installed."},
            "web_sign_in": false
        }"#;
        for (w, h) in [(70u16, 24u16), (40, 15)] {
            let mut m = Model::new(chilpa_chiltuipa_plugins::read(doc).unwrap());
            m.input(Input::Tab);
            let (screen, _, _) = render_at(&mut m, w, h);
            let joined = screen.join("\n");
            let norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(norm.contains("bubblewrap"), "{w}x{h} missing bubblewrap before i:\n{joined}");
            assert!(norm.contains("chilpa-web-sign-in"), "{w}x{h} missing chilpa-web-sign-in before i:\n{joined}");
        }
    }

    #[test]
    fn four_scenarios_drawn_across_five_window_sizes() {
        let sizes = [(160u16, 45u16), (100, 30), (80, 24), (70, 24), (40, 15)];

        // 1. Plugin with a long description (and State: off).
        let long_desc = "Streams high-resolution internet radio stations, preserves station metadata across reconnects, verifies playlist redirects against private networks, and stores user favourites locally without touching your music library files.";
        let doc1 = format!(
            r#"{{
                "installed": [
                    {{"id":"a.radio","name":"World Radio","version":"1.4.2","author":"Alice","description":"{long_desc}","enabled":false,"permissions":["access network"]}},
                    {{"id":"b.two","name":"Second","version":"2.0.0","author":"Bob","description":"Short description","enabled":true}}
                ]
            }}"#
        );
        for &(w, h) in &sizes {
            let mut m = Model::new(chilpa_chiltuipa_plugins::read(&doc1).unwrap());
            let (s, _, _) = render_at(&mut m, w, h);
            if w < 80 {
                m.input(Input::Enter);
                let (sr, _, _) = render_at(&mut m, w, h);
                let mut joined = sr.join("\n");
                let mut norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
                if norm.contains("More below:") && !norm.contains("State: off") {
                    m.input(Input::PageDown);
                    let (sr2, _, _) = render_at(&mut m, w, h);
                    joined = sr2.join("\n");
                    norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
                }
                assert!(norm.contains("State: off"), "1-long-desc {w}x{h}:\n{joined}");
                if h >= 24 {
                    assert!(norm.contains("without touching"), "1-long-desc {w}x{h}:\n{joined}");
                }
                eprintln!("=== SCENARIO 1 ({w}x{h} left/right) ===\n{}\n--- right ---\n{}", s.join("\n"), sr.join("\n"));
            } else {
                let joined = s.join("\n");
                let norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
                assert!(norm.contains("State: off") && norm.contains("without touching"), "1-long-desc {w}x{h}:\n{joined}");
                eprintln!("=== SCENARIO 1 ({w}x{h}) ===\n{joined}");
            }
        }

        // 2. Third-party question with long names.
        let long_name = "Community High-Resolution Live Radio Streamer";
        let long_author = "Independent Audio Collective Worldwide";
        let doc2 = format!(
            r#"{{"installed":[],"native_catalog":[{{"id":"ext.long","name":"{long_name}","version":"1.0","repository_id":"third-party","third_party":true,"third_party_by":"{long_author}"}}]}}"#
        );
        for &(w, h) in &sizes {
            let mut m = Model::new(chilpa_chiltuipa_plugins::read(&doc2).unwrap());
            m.set_arm(std::time::Duration::ZERO);
            m.input(Input::Tab);
            m.input(Input::Install);
            let (s, _, _) = render_at(&mut m, w, h);
            let joined = s.join("\n");
            let norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(norm.contains("Install third-party plugin"), "2-third-party {w}x{h}:\n{joined}");
            assert!(
                norm.contains("not chiltuipa.") && long_author.split_whitespace().all(|word| norm.contains(word)),
                "2-third-party {w}x{h}:\n{joined}"
            );
            eprintln!("=== SCENARIO 2 ({w}x{h}): third-party question ===\n{joined}");
        }

        // 3. Permission question that needs scrolling.
        let many_perms: Vec<String> = (1..=45)
            .map(|i| format!("connect to streaming mirror host-{i:02}.example.org"))
            .collect();
        for &(w, h) in &sizes {
            let mut m = Model::new(chilpa_chiltuipa_plugins::read(&doc1).unwrap());
            m.set_arm(std::time::Duration::ZERO);
            m.input(Input::Toggle);
            let mut snap = chilpa_chiltuipa_plugins::read(&doc1).unwrap();
            snap.approval = Some(chilpa_chiltuipa_plugins::read::Approval {
                id: "a.radio".into(),
                name: "World Radio".into(),
                version: "1.4.2".into(),
                permissions: many_perms.clone(),
                revision: "rev-scroll".into(),
                complete: true,
                update: false,
                local_update: false,
                path: String::new(),
                repository: String::new(),
            });
            m.update(snap);
            let (s, _, _) = render_at(&mut m, w, h);
            let joined = s.join("\n");
            assert!(joined.contains("More below:"), "3-perms {w}x{h} must need scrolling:\n{joined}");
            assert_eq!(m.input(Input::Yes), chilpa_chiltuipa_plugins::Request::Nothing, "3-perms {w}x{h} y before scroll");
            eprintln!("=== SCENARIO 3 ({w}x{h}): permission question ===\n{joined}");
        }

        // 4. Failed update.
        for &(w, h) in &sizes {
            let mut m = Model::new(chilpa_chiltuipa_plugins::read(&doc1).unwrap());
            let updates = chilpa_chiltuipa_plugins::read_updates(
                r#"{"items":[{"id":"a.radio","repository":"native","name":"World Radio","version":"1.5.0","adapter":"native","phase":"failed","message":"Checksum verification failed for downloaded archive; keeping 1.4.2."}]}"#,
            )
            .unwrap();
            m.update_notifications(updates);
            m.input(Input::Tab);
            m.input(Input::Tab);
            let (s, _, _) = render_at(&mut m, w, h);
            if w < 80 {
                m.input(Input::Enter);
                let (sr, _, _) = render_at(&mut m, w, h);
                let mut joined = sr.join("\n");
                let mut norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
                if norm.contains("More below:") && !norm.contains("Update failed;") {
                    m.input(Input::PageDown);
                    let (sr2, _, _) = render_at(&mut m, w, h);
                    joined = sr2.join("\n");
                    norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
                }
                assert!(norm.contains("Update failed; the previous version is kept"), "4-failed {w}x{h}:\n{joined}");
                eprintln!("=== SCENARIO 4 ({w}x{h} left/right) ===\n{}\n--- right ---\n{}", s.join("\n"), sr.join("\n"));
            } else {
                let joined = s.join("\n");
                let norm = joined.split_whitespace().collect::<Vec<_>>().join(" ");
                assert!(norm.contains("Update failed; the previous version is kept") && norm.contains("Checksum verification failed"), "4-failed {w}x{h}:\n{joined}");
                eprintln!("=== SCENARIO 4 ({w}x{h}) ===\n{joined}");
            }
        }
    }
}
