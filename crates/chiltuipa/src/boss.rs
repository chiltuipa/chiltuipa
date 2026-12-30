//! Classic 1980s interactive spreadsheet overlay (`:boss`).
//!
//! Draws a self-contained retro FY87 operating budget worksheet over the whole
//! terminal while playback continues untouched underneath. Numeric budget and
//! plan-target cells can be edited live with immediate `@SUM` recalculation.
//! Zero chiltuipa branding or player chrome is shown while active.

use crate::cells::Depth;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Block,
    Frame,
};

pub const COLS: usize = 7;
pub const ROWS: usize = 18;

const GUTTER_WIDTH: usize = 4;
const COL_A_WIDTH: usize = 16;
const COL_NUM_WIDTH: usize = 10;
const COL_LETTERS: [char; COLS] = ['A', 'B', 'C', 'D', 'E', 'F', 'G'];

const DEPARTMENTS: [&str; 7] = [
    "Personnel",
    "Facilities",
    "Equipment",
    "Travel",
    "Logistics",
    "Supplies",
    "Training",
];

const INITIAL_DATA: [[i64; 4]; 7] = [
    [412, 418, 425, 430],
    [118, 120, 122, 121],
    [64, 78, 52, 86],
    [29, 34, 31, 26],
    [84, 88, 91, 95],
    [41, 44, 43, 46],
    [18, 22, 24, 21],
];

const DEPT_PLANS: [i64; 7] = [1678, 485, 272, 127, 354, 176, 88];
const INITIAL_PLAN_TARGETS: [i64; 4] = [770, 805, 790, 825];

const MAX_EDIT_CHARS: usize = 7;

/// What a key pressed during boss mode asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Leave boss mode and return to the exact previous view.
    Exit,
    /// Open the command line (e.g. so `:boss` can toggle off).
    OpenCommand,
    /// Consumed by the spreadsheet (cursor moved, edited, or ignored).
    Stay,
}

/// Whether `event` is the global `Alt+B` boss-mode toggle.
/// Strict equality on `KeyModifiers::ALT` ignores `AltGr` (`Ctrl+Alt`).
pub fn is_toggle(event: &KeyEvent) -> bool {
    matches!(event.code, KeyCode::Char('b' | 'B')) && event.modifiers == KeyModifiers::ALT
}

/// Interactive state of the classic spreadsheet screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boss {
    pub col: usize,
    pub row: usize,
    data: [[i64; 4]; 7],
    plan_targets: [i64; 4],
    /// Non-`None` while typing a new numeric value in the active cell.
    pub editing: Option<String>,
}

impl Default for Boss {
    fn default() -> Self {
        // Start on F14 (Total row, FY Total column), showing @SUM(F6..F12).
        Self {
            col: 5,
            row: 13,
            data: INITIAL_DATA,
            plan_targets: INITIAL_PLAN_TARGETS,
            editing: None,
        }
    }
}

impl Boss {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cell_ref(&self) -> String {
        format!("{}{}", COL_LETTERS[self.col.min(COLS - 1)], self.row + 1)
    }

    pub fn is_editable(&self, col: usize, row: usize) -> bool {
        (1..=4).contains(&col) && ((5..=11).contains(&row) || row == 14)
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn quarter_totals(&self) -> [i64; 4] {
        let mut totals = [0i64; 4];
        for dept in &self.data {
            for q in 0..4 {
                totals[q] += dept[q];
            }
        }
        totals
    }

    pub fn grand_total(&self) -> i64 {
        self.quarter_totals().iter().sum()
    }

    pub fn plan_total(&self) -> i64 {
        self.plan_targets.iter().sum()
    }

    pub fn handle_key(&mut self, event: KeyEvent) -> Action {
        let plain = event.modifiers.is_empty();

        if let Some(buf) = &mut self.editing {
            match event.code {
                KeyCode::Esc if plain => {
                    self.editing = None;
                }
                KeyCode::Enter if plain => {
                    if let Ok(value) = buf.trim().parse::<i64>() {
                        if (5..=11).contains(&self.row) && (1..=4).contains(&self.col) {
                            self.data[self.row - 5][self.col - 1] = value;
                        } else if self.row == 14 && (1..=4).contains(&self.col) {
                            self.plan_targets[self.col - 1] = value;
                        }
                    }
                    self.editing = None;
                }
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char(c)
                    if c.is_ascii_digit()
                        && !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && buf.len() < MAX_EDIT_CHARS =>
                {
                    buf.push(c);
                }
                KeyCode::Char('-')
                    if buf.is_empty()
                        && !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    buf.push('-');
                }
                _ => {}
            }
            return Action::Stay;
        }

        match event.code {
            KeyCode::Esc if plain => Action::Exit,
            KeyCode::Char('q') if plain => Action::Exit,
            KeyCode::Char(':')
                if !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                Action::OpenCommand
            }
            KeyCode::Left if plain => {
                self.col = self.col.saturating_sub(1);
                Action::Stay
            }
            KeyCode::Right if plain => {
                self.col = (self.col + 1).min(COLS - 1);
                Action::Stay
            }
            KeyCode::Up if plain => {
                self.row = self.row.saturating_sub(1);
                Action::Stay
            }
            KeyCode::Down if plain => {
                self.row = (self.row + 1).min(ROWS - 1);
                Action::Stay
            }
            KeyCode::Char('h') if plain => {
                self.col = self.col.saturating_sub(1);
                Action::Stay
            }
            KeyCode::Char('j') if plain => {
                self.row = (self.row + 1).min(ROWS - 1);
                Action::Stay
            }
            KeyCode::Char('k') if plain => {
                self.row = self.row.saturating_sub(1);
                Action::Stay
            }
            KeyCode::Char('l') if plain => {
                self.col = (self.col + 1).min(COLS - 1);
                Action::Stay
            }
            KeyCode::Home if plain => {
                self.col = 0;
                self.row = 0;
                Action::Stay
            }
            KeyCode::End if plain => {
                self.col = COLS - 1;
                self.row = ROWS - 1;
                Action::Stay
            }
            KeyCode::Char(c)
                if (c.is_ascii_digit() || c == '-')
                    && !event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && self.is_editable(self.col, self.row) =>
            {
                self.editing = Some(c.to_string());
                Action::Stay
            }
            _ => Action::Stay,
        }
    }

    /// Display text, formula-bar description, and right-alignment flag for `(col, row)`.
    fn cell_content(&self, col: usize, row: usize) -> (String, String, bool) {
        let q_totals = self.quarter_totals();
        let fy_total = self.grand_total();
        let plan_total = self.plan_total();

        match row {
            0 => match col {
                0 => ("FY87 REGIONAL OP".into(), "'FY87 REGIONAL OPERATING BUDGET".into(), false),
                1 => ("ERATING BU".into(), "'FY87 REGIONAL OPERATING BUDGET".into(), false),
                2 => ("DGET      ".into(), "'FY87 REGIONAL OPERATING BUDGET".into(), false),
                _ => (String::new(), String::new(), false),
            },
            1 => match col {
                0 => ("All figures in U".into(), "'All figures in USD thousands".into(), false),
                1 => ("SD thousan".into(), "'All figures in USD thousands".into(), false),
                2 => ("ds        ".into(), "'All figures in USD thousands".into(), false),
                _ => (String::new(), String::new(), false),
            },
            3 => {
                let labels = ["Department", "Q1", "Q2", "Q3", "Q4", "Total", "% Plan"];
                let text = labels[col];
                (text.into(), format!("^{text}"), col > 0)
            }
            4 | 12 => {
                let w = col_width(col);
                ("─".repeat(w), "\\-".into(), false)
            }
            5..=11 => {
                let idx = row - 5;
                let row_num = row + 1;
                let dept_total: i64 = self.data[idx].iter().sum();
                match col {
                    0 => (DEPARTMENTS[idx].into(), format!("'{}", DEPARTMENTS[idx]), false),
                    1..=4 => {
                        let v = self.data[idx][col - 1];
                        (fmt_num(v), v.to_string(), true)
                    }
                    5 => (fmt_num(dept_total), format!("@SUM(B{row_num}..E{row_num})"), true),
                    6 => (fmt_pct(dept_total, DEPT_PLANS[idx]), format!("F{row_num}/{}", DEPT_PLANS[idx]), true),
                    _ => (String::new(), String::new(), false),
                }
            }
            13 => {
                let letter = COL_LETTERS[col];
                match col {
                    0 => ("TOTAL".into(), "'TOTAL".into(), false),
                    1..=4 => {
                        let v = q_totals[col - 1];
                        (fmt_num(v), format!("@SUM({letter}6..{letter}12)"), true)
                    }
                    5 => (fmt_num(fy_total), "@SUM(F6..F12)".into(), true),
                    6 => (fmt_pct(fy_total, plan_total), "F14/F15".into(), true),
                    _ => (String::new(), String::new(), false),
                }
            }
            14 => match col {
                0 => ("Plan Target".into(), "'Plan Target".into(), false),
                1..=4 => {
                    let v = self.plan_targets[col - 1];
                    (fmt_num(v), v.to_string(), true)
                }
                5 => (fmt_num(plan_total), "@SUM(B15..E15)".into(), true),
                6 => ("100.0%".into(), "1".into(), true),
                _ => (String::new(), String::new(), false),
            },
            15 => {
                let letter = COL_LETTERS[col];
                match col {
                    0 => ("Variance".into(), "'Variance".into(), false),
                    1..=4 => {
                        let v = q_totals[col - 1] - self.plan_targets[col - 1];
                        (fmt_num(v), format!("+{letter}14-{letter}15"), true)
                    }
                    5 => {
                        let v = fy_total - plan_total;
                        (fmt_num(v), "+F14-F15".into(), true)
                    }
                    6 => (fmt_signed_pct(fy_total - plan_total, plan_total), "(F14-F15)/F15".into(), true),
                    _ => (String::new(), String::new(), false),
                }
            }
            _ => (String::new(), String::new(), false),
        }
    }
}

fn col_width(col: usize) -> usize {
    if col == 0 { COL_A_WIDTH } else { COL_NUM_WIDTH }
}

fn fmt_num(n: i64) -> String {
    if n < 0 {
        format!("-{}", fmt_pos(-n))
    } else {
        fmt_pos(n)
    }
}

fn fmt_pos(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + 2);
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn fmt_pct(actual: i64, plan: i64) -> String {
    if plan == 0 {
        return "0.0%".into();
    }
    let tenths = (actual * 1000 + plan / 2) / plan;
    let abs = tenths.unsigned_abs();
    let sign = if tenths < 0 { "-" } else { "" };
    format!("{sign}{}.{}%", abs / 10, abs % 10)
}

fn fmt_signed_pct(delta: i64, plan: i64) -> String {
    if plan == 0 {
        return "0.0%".into();
    }
    let tenths = (delta * 1000) / plan;
    let sign = if tenths > 0 { "+" } else if tenths < 0 { "-" } else { "" };
    let abs = tenths.unsigned_abs();
    format!("{sign}{}.{}%", abs / 10, abs % 10)
}

fn pad_cell(text: &str, width: usize, right_align: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() >= width {
        return chars[..width].iter().collect();
    }
    let pad = " ".repeat(width - chars.len());
    if right_align {
        format!("{pad}{text}")
    } else {
        format!("{text}{pad}")
    }
}

fn center_char(ch: char, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let left = (width - 1) / 2;
    let right = width - 1 - left;
    format!("{}{ch}{}", " ".repeat(left), " ".repeat(right))
}

struct Palette {
    base: Style,
    title: Style,
    dim: Style,
    header: Style,
    cursor: Style,
    formula_ref: Style,
    formula_text: Style,
    badge: Style,
    menu_active: Style,
    menu: Style,
    col_heading: Style,
    total: Style,
    variance: Style,
    rule: Style,
    status: Style,
}

impl Palette {
    fn for_depth(depth: Option<Depth>) -> Self {
        if depth.is_none() {
            return Self {
                base: Style::default(),
                title: Style::default().add_modifier(Modifier::BOLD),
                dim: Style::default().add_modifier(Modifier::DIM),
                header: Style::default().add_modifier(Modifier::REVERSED),
                cursor: Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
                formula_ref: Style::default().add_modifier(Modifier::BOLD),
                formula_text: Style::default(),
                badge: Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
                menu_active: Style::default().add_modifier(Modifier::BOLD),
                menu: Style::default().add_modifier(Modifier::DIM),
                col_heading: Style::default().add_modifier(Modifier::BOLD),
                total: Style::default().add_modifier(Modifier::BOLD),
                variance: Style::default(),
                rule: Style::default().add_modifier(Modifier::DIM),
                status: Style::default().add_modifier(Modifier::REVERSED),
            };
        }
        Self {
            base: Style::default().fg(Color::Gray).bg(Color::Black),
            title: Style::default().fg(Color::White).bg(Color::Black).add_modifier(Modifier::BOLD),
            dim: Style::default().fg(Color::DarkGray).bg(Color::Black),
            header: Style::default().fg(Color::Black).bg(Color::Cyan),
            cursor: Style::default().fg(Color::Black).bg(Color::LightCyan).add_modifier(Modifier::BOLD),
            formula_ref: Style::default().fg(Color::Yellow).bg(Color::Black),
            formula_text: Style::default().fg(Color::White).bg(Color::Black),
            badge: Style::default().fg(Color::Black).bg(Color::LightCyan).add_modifier(Modifier::BOLD),
            menu_active: Style::default().fg(Color::White).bg(Color::Black).add_modifier(Modifier::BOLD),
            menu: Style::default().fg(Color::DarkGray).bg(Color::Black),
            col_heading: Style::default().fg(Color::Yellow).bg(Color::Black).add_modifier(Modifier::BOLD),
            total: Style::default().fg(Color::White).bg(Color::Black).add_modifier(Modifier::BOLD),
            variance: Style::default().fg(Color::Green).bg(Color::Black),
            rule: Style::default().fg(Color::DarkGray).bg(Color::Black),
            status: Style::default().fg(Color::Black).bg(Color::Cyan),
        }
    }
}

fn render_row(frame: &mut Frame, x: u16, y: u16, width: usize, line: Line<'_>) {
    if width == 0 {
        return;
    }
    frame.render_widget(line, Rect { x, y, width: width as u16, height: 1 });
}

/// Renders the full-screen classic 1980s spreadsheet overlay.
pub fn draw(frame: &mut Frame, boss: &Boss, depth: Option<Depth>, command: Option<&str>) {
    let area = frame.area();
    let width = usize::from(area.width);
    let height = usize::from(area.height);
    if width == 0 || height == 0 {
        return;
    }
    let pal = Palette::for_depth(depth);
    frame.render_widget(Block::new().style(pal.base), area);

    let (_, formula, _) = boss.cell_content(boss.col, boss.row);
    let col_w = col_width(boss.col);
    let badge = if boss.is_editing() { "  EDIT  " } else { " READY " };
    let shown_formula = boss.editing.as_deref().unwrap_or(&formula);
    let ref_prefix = format!("{}: (C0) [W{col_w}] ", boss.cell_ref());
    let avail_formula = width.saturating_sub(badge.len());
    let top_spans = if width >= badge.len() + 4 {
        let ref_chars: Vec<char> = ref_prefix.chars().collect();
        let ref_shown: String = ref_chars.iter().take(avail_formula).collect();
        let rem = avail_formula.saturating_sub(ref_shown.chars().count());
        let f_shown = pad_cell(shown_formula, rem, false);
        vec![
            Span::styled(ref_shown, pal.formula_ref),
            Span::styled(f_shown, pal.formula_text),
            Span::styled(badge, pal.badge),
        ]
    } else {
        vec![Span::styled(pad_cell(&format!("{ref_prefix}{shown_formula}"), width, false), pal.formula_text)]
    };
    render_row(frame, area.x, area.y, width, Line::from(top_spans));

    if height == 1 {
        return;
    }

    if height >= 2 {
        let first = "Worksheet";
        let rest = "   Range   Copy   Move   File   Print   Graph   Data   System   Quit";
        let first_len = first.len().min(width);
        let rest_len = width.saturating_sub(first_len);
        let line = Line::from(vec![
            Span::styled(&first[..first_len], pal.menu_active),
            Span::styled(pad_cell(rest, rest_len, false), pal.menu),
        ]);
        render_row(frame, area.x, area.y + 1, width, line);
    }

    // Reserve row 0 (formula), row 1 (menu), row 2 (blank spacer), row 3 (column letters),
    // and bottom two lines (indicator strip + hint line) when height permits.
    let footer_rows: usize = if height >= 8 { 2 } else { 1 };
    let grid_header_y = if height >= 6 { area.y + 3 } else { area.y + 2 };
    if height >= 5 {
        let mut hdr_spans = Vec::new();
        let mut used = 0;
        let gw = GUTTER_WIDTH.min(width);
        hdr_spans.push(Span::styled(pad_cell("", gw, false), pal.header));
        used += gw;
        for (col, &letter) in COL_LETTERS.iter().enumerate() {
            if used >= width {
                break;
            }
            let w = col_width(col).min(width - used);
            hdr_spans.push(Span::styled(center_char(letter, w), pal.header));
            used += w;
        }
        if used < width {
            hdr_spans.push(Span::styled(" ".repeat(width - used), pal.header));
        }
        render_row(frame, area.x, grid_header_y, width, Line::from(hdr_spans));
    }

    let grid_top = grid_header_y + 1;
    let header_consumed = usize::from(grid_top.saturating_sub(area.y));
    let body_rows = height.saturating_sub(header_consumed + footer_rows).min(ROWS);
    let scroll = if boss.row >= body_rows && body_rows > 0 {
        boss.row + 1 - body_rows
    } else {
        0
    };

    for vrow in 0..body_rows {
        let row = scroll + vrow;
        if row >= ROWS {
            break;
        }
        let mut spans = Vec::new();
        let mut used = 0;
        let gw = GUTTER_WIDTH.min(width);
        let row_num = pad_cell(&format!("{}", row + 1), gw.saturating_sub(1), true);
        let gutter = if gw >= 2 { format!("{row_num} ") } else { row_num };
        used += gutter.chars().count();
        spans.push(Span::styled(gutter, pal.header));

        for col in 0..COLS {
            if used >= width {
                break;
            }
            let w = col_width(col).min(width - used);
            let (text, _, right_align) = boss.cell_content(col, row);
            let shown = if col == boss.col && row == boss.row {
                boss.editing.as_deref().unwrap_or(&text)
            } else {
                &text
            };
            let cell_text = pad_cell(shown, w, right_align);
            let style = if col == boss.col && row == boss.row {
                pal.cursor
            } else {
                match row {
                    0 => pal.title,
                    1 | 14 => pal.dim,
                    3 => pal.col_heading,
                    4 | 12 => pal.rule,
                    13 => pal.total,
                    15 => pal.variance,
                    _ => pal.base,
                }
            };
            spans.push(Span::styled(cell_text, style));
            used += w;
        }
        if used < width {
            spans.push(Span::styled(" ".repeat(width - used), pal.base));
        }
        render_row(frame, area.x, grid_top + vrow as u16, width, Line::from(spans));
    }

    if footer_rows == 2 {
        let strip_y = area.y + area.height - 2;
        let left = " 31-Dec-87  14:22";
        let right = " NUM  CAP  CALC ";
        let spans = if width >= left.len() + right.len() {
            vec![
                Span::styled(left, pal.dim),
                Span::styled(" ".repeat(width - left.len() - right.len()), pal.base),
                Span::styled(right, pal.status),
            ]
        } else {
            vec![Span::styled(pad_cell(left.trim_start(), width, false), pal.dim)]
        };
        render_row(frame, area.x, strip_y, width, Line::from(spans));
    }

    let hint_y = area.y + area.height - 1;
    if let Some(typed) = command {
        let line = format!(":{typed}");
        render_row(
            frame,
            area.x,
            hint_y,
            width,
            Line::styled(pad_cell(&line, width, false), pal.formula_text),
        );
        let cx = area.x + (1 + typed.chars().count()).min(width.saturating_sub(1)) as u16;
        frame.set_cursor_position((cx, hint_y));
    } else {
        let hint = if boss.is_editing() {
            " Enter commit   Esc cancel"
        } else {
            " Enter formula or value   / Menu   F1 Help   F9 Calc   Esc/q Return"
        };
        render_row(
            frame,
            area.x,
            hint_y,
            width,
            Line::styled(pad_cell(hint, width, false), pal.dim),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_match_initial_line_items() {
        let q = Boss::new().quarter_totals();
        assert_eq!(q, [766, 804, 788, 825]);
        assert_eq!(Boss::new().grand_total(), 3183);
        assert_eq!(Boss::new().plan_total(), 3190);
    }

    #[test]
    fn starts_on_f14_and_shows_sum_formula() {
        let boss = Boss::new();
        assert_eq!(boss.cell_ref(), "F14");
        let (display, formula, right) = boss.cell_content(5, 13);
        assert_eq!(display, "3,183");
        assert_eq!(formula, "@SUM(F6..F12)");
        assert!(right);
    }

    #[test]
    fn editing_numeric_cell_recalculates_totals_and_esc_cancels() {
        let mut boss = Boss::new();
        // Move to B6 (Personnel Q1, initially 412).
        boss.col = 1;
        boss.row = 5;
        assert_eq!(boss.cell_ref(), "B6");
        assert!(boss.is_editable(boss.col, boss.row));

        // Start editing and cancel with Esc without leaving boss mode.
        assert_eq!(boss.handle_key(KeyEvent::new(KeyCode::Char('9'), KeyModifiers::NONE)), Action::Stay);
        assert!(boss.is_editing());
        assert_eq!(boss.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)), Action::Stay);
        assert!(!boss.is_editing());
        assert_eq!(boss.quarter_totals()[0], 766);

        // Edit B6 from 412 to 512 (+100) and commit with Enter.
        for c in ['5', '1', '2'] {
            boss.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(boss.is_editing());
        assert_eq!(boss.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), Action::Stay);
        assert!(!boss.is_editing());
        assert_eq!(boss.quarter_totals()[0], 866);
        assert_eq!(boss.grand_total(), 3283);
    }

    #[test]
    fn cursor_moves_with_arrows_and_hjkl_and_clamps() {
        let mut boss = Boss::new();
        boss.handle_key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        assert_eq!(boss.cell_ref(), "A1");
        assert_eq!(boss.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)), Action::Stay);
        assert_eq!(boss.cell_ref(), "A1");
        boss.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        boss.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(boss.cell_ref(), "B2");
        boss.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        boss.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
        assert_eq!(boss.cell_ref(), "C3");
        boss.handle_key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
        boss.handle_key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE));
        assert_eq!(boss.cell_ref(), "B2");
        boss.handle_key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        assert_eq!(boss.cell_ref(), "G18");
        boss.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        boss.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(boss.cell_ref(), "G18");
    }

    #[test]
    fn esc_and_q_exit_when_ready() {
        let mut boss = Boss::new();
        assert_eq!(boss.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)), Action::Exit);
        assert_eq!(boss.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)), Action::Exit);
        assert_eq!(boss.handle_key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE)), Action::OpenCommand);
    }

    #[test]
    fn alt_b_matches_toggle_and_rejects_ctrl_alt() {
        assert!(is_toggle(&KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT)));
        assert!(is_toggle(&KeyEvent::new(KeyCode::Char('B'), KeyModifiers::ALT)));
        assert!(!is_toggle(&KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL | KeyModifiers::ALT)));
        assert!(!is_toggle(&KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE)));
        assert!(!is_toggle(&KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL)));
    }
}
