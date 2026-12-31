//! Matrix-style falling green curtain demo intro (`:intro matrix`, #306).
//!
//! Pure cell-buffer overlay lasting 2.0 s (deterministic per-column streams, safe on all terminal sizes):
//! - Phase 1 (0.0–0.2 s): tint home screen buffer to phosphor green on black ground.
//! - Phase 2 (0.2–1.1 s): falling green ASCII curtain with bright white-green head and fading tail.
//! - Phase 3 (1.1–1.6 s): centered `Welcome to Chiltuipa <version>` banner over green-tinted home screen.
//! - Phase 4 (1.6–2.0 s): fade cell colors smoothly back to real theme colors.
//!
//! Supports true color, 256-color indexed, and graceful 16-color ANSI fallback.

use crate::cells::Depth;
use crate::intro::{Animation, Context};
use ratatui::buffer::{Buffer, Cell, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use std::time::Duration;

/// Total duration of `:intro matrix`.
pub const MATRIX_DURATION: Duration = Duration::from_millis(2000);

/// Discrete frame checkpoints in milliseconds (20 fps).
pub const MATRIX_STEPS_MS: [u64; 41] = [
    0, 50, 100, 150, 200, 250, 300, 350, 400, 450, 500, 550, 600, 650, 700, 750, 800, 850, 900,
    950, 1000, 1050, 1100, 1150, 1200, 1250, 1300, 1350, 1400, 1450, 1500, 1550, 1600, 1650, 1700,
    1750, 1800, 1850, 1900, 1950, 2000,
];

const PHASE1_END_MS: u64 = 200;
const PHASE2_END_MS: u64 = 1100;
const PHASE3_END_MS: u64 = 1600;
const PHASE4_END_MS: u64 = 2000;

/// Printable ASCII glyphs only (letters, digits, simple symbols) for universal monospace rendering.
const GLYPHS: &[u8] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz!@#$%^&*+-=<>:;?/~|";

const BLACK: [u8; 3] = [0, 0, 0];
const HEAD_RGB: [u8; 3] = [220, 255, 220];
const TINT_DARK_RGB: [u8; 3] = [0, 120, 35];
const TINT_BRIGHT_RGB: [u8; 3] = [20, 235, 70];
const BANNER_FG_RGB: [u8; 3] = [215, 255, 215];
const BANNER_BORDER_RGB: [u8; 3] = [40, 210, 85];

/// Color rendering mode for the matrix overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteMode {
    TrueColor,
    Indexed256,
    Ansi16,
}

/// Detects whether a terminal should use the 16-color fallback palette.
pub fn is_16_color_term(term: &str, colorterm: &str) -> bool {
    let ct = colorterm.trim().to_ascii_lowercase();
    if matches!(ct.as_str(), "truecolor" | "24bit") {
        return false;
    }
    let t = term.trim().to_ascii_lowercase();
    if t.contains("256color") || t.contains("direct") {
        return false;
    }
    !t.is_empty()
}

/// Picks the palette mode from `Context::depth` and terminal environment variables.
pub fn detect_palette_mode(depth: Option<Depth>) -> PaletteMode {
    match depth {
        Some(Depth::True) => PaletteMode::TrueColor,
        Some(Depth::Indexed) => {
            let term = std::env::var("TERM").unwrap_or_default();
            let colorterm = std::env::var("COLORTERM").unwrap_or_default();
            if is_16_color_term(&term, &colorterm) {
                PaletteMode::Ansi16
            } else {
                PaletteMode::Indexed256
            }
        }
        None => PaletteMode::Ansi16,
    }
}

/// Deterministic SplitMix64 mixer (zero external deps, identical across runs/platforms).
fn hash64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn glyph_for(col: u16, row: u16, frame: u64) -> char {
    let seed = (u64::from(col) << 32) ^ (u64::from(row) << 16) ^ frame;
    let idx = (hash64(seed) as usize) % GLYPHS.len();
    GLYPHS[idx] as char
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8
}

fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [lerp_u8(a[0], b[0], t), lerp_u8(a[1], b[1], t), lerp_u8(a[2], b[2], t)]
}

fn to_color(rgb: [u8; 3], mode: PaletteMode) -> Color {
    match mode {
        PaletteMode::TrueColor => Color::Rgb(rgb[0], rgb[1], rgb[2]),
        PaletteMode::Indexed256 => {
            Color::Indexed(16 + 36 * crate::ui::cube(rgb[0]) + 6 * crate::ui::cube(rgb[1]) + crate::ui::cube(rgb[2]))
        }
        PaletteMode::Ansi16 => {
            if rgb[0] >= 180 && rgb[1] >= 200 && rgb[2] >= 180 {
                Color::White
            } else if rgb[1] >= 170 {
                Color::LightGreen
            } else if rgb[1] >= 80 {
                Color::Green
            } else if rgb[1] >= 30 {
                Color::DarkGray
            } else {
                Color::Black
            }
        }
    }
}

fn color_to_rgb(color: Color, default: [u8; 3]) -> [u8; 3] {
    match color {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Indexed(idx) => indexed_to_rgb(idx),
        Color::Black => [0, 0, 0],
        Color::Red => [128, 0, 0],
        Color::Green => [0, 128, 0],
        Color::Yellow => [128, 128, 0],
        Color::Blue => [0, 0, 128],
        Color::Magenta => [128, 0, 128],
        Color::Cyan => [0, 128, 128],
        Color::Gray => [192, 192, 192],
        Color::DarkGray => [128, 128, 128],
        Color::LightRed => [255, 0, 0],
        Color::LightGreen => [0, 255, 0],
        Color::LightYellow => [255, 255, 0],
        Color::LightBlue => [0, 0, 255],
        Color::LightMagenta => [255, 0, 255],
        Color::LightCyan => [0, 255, 255],
        Color::White => [255, 255, 255],
        Color::Reset => default,
    }
}

fn indexed_to_rgb(index: u8) -> [u8; 3] {
    if index < 16 {
        return color_to_rgb(
            match index {
                0 => Color::Black,
                1 => Color::Red,
                2 => Color::Green,
                3 => Color::Yellow,
                4 => Color::Blue,
                5 => Color::Magenta,
                6 => Color::Cyan,
                7 => Color::Gray,
                8 => Color::DarkGray,
                9 => Color::LightRed,
                10 => Color::LightGreen,
                11 => Color::LightYellow,
                12 => Color::LightBlue,
                13 => Color::LightMagenta,
                14 => Color::LightCyan,
                _ => Color::White,
            },
            [128, 128, 128],
        );
    }
    if index >= 232 {
        return [8 + 10 * (index - 232); 3];
    }
    let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
    let i = index - 16;
    [level(i / 36), level(i / 6 % 6), level(i % 6)]
}

fn luma([r, g, b]: [u8; 3]) -> f32 {
    (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)) / 255.0
}

fn phosphor_fg(orig_fg: Color) -> [u8; 3] {
    let rgb = color_to_rgb(orig_fg, [200, 200, 200]);
    let lum = luma(rgb).clamp(0.15, 1.0);
    lerp_rgb(TINT_DARK_RGB, TINT_BRIGHT_RGB, lum)
}

/// Whether a picture of the terminal lies on the cell. Such a cell stays as it is: kitty reads the number of the picture
/// from its colour, and sixel and iTerm2 pictures are sent with it.
fn holds_picture(cell: &Cell) -> bool {
    cell.diff_option != CellDiffOption::None || cell.symbol().starts_with(|c| c == '\x1b' || crate::ui::is_placeholder(c))
}

/// Where a box of `width` and `height` lies in the middle of a row and on no picture, as near to the middle of `area` as
/// there is.
fn free_place(area: Rect, target: &Buffer, width: u16, height: u16) -> Option<Rect> {
    if width > area.width || height > area.height {
        return None;
    }
    let x = area.x + (area.width - width) / 2;
    let middle = area.y + (area.height - height) / 2;
    let mut rows: Vec<u16> = (area.y..=area.bottom() - height).collect();
    rows.sort_by_key(|y| y.abs_diff(middle));
    rows.into_iter().map(|y| Rect::new(x, y, width, height)).find(|at| at.positions().all(|p| target.cell(p).is_some_and(|cell| !holds_picture(cell))))
}

fn draw_tinted_home(area: Rect, target: &Buffer, out: &mut Buffer, strength: f32, mode: PaletteMode) {
    let s = strength.clamp(0.0, 1.0);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let Some(src) = target.cell((x, y)).filter(|cell| !holds_picture(cell)) else { continue };
            let Some(dst) = out.cell_mut((x, y)) else { continue };
            if mode == PaletteMode::Ansi16 {
                if s >= 0.5 {
                    let fg = if luma(color_to_rgb(src.fg, [180, 180, 180])) > 0.65 {
                        Color::LightGreen
                    } else {
                        Color::Green
                    };
                    dst.set_style(Style::new().fg(fg).bg(Color::Black).add_modifier(src.modifier));
                } else {
                    dst.set_style(src.style());
                }
            } else {
                let src_fg = color_to_rgb(src.fg, [215, 215, 215]);
                let src_bg = color_to_rgb(src.bg, BLACK);
                let green_fg = phosphor_fg(src.fg);
                let fg = to_color(lerp_rgb(src_fg, green_fg, s), mode);
                let bg = to_color(lerp_rgb(src_bg, BLACK, s), mode);
                dst.set_style(Style::new().fg(fg).bg(bg).add_modifier(src.modifier));
            }
        }
    }
}

fn draw_rain_curtain(area: Rect, target: &Buffer, out: &mut Buffer, elapsed_ms: u64, mode: PaletteMode) {
    let phase_ms = elapsed_ms.saturating_sub(PHASE1_END_MS);
    let progress = (phase_ms as f32 / (PHASE2_END_MS - PHASE1_END_MS) as f32).clamp(0.0, 1.0);
    let shimmer_frame = phase_ms / 100;
    let h = f32::from(area.height.max(1));

    // Start with the phosphor-green-tinted home screen underneath the falling curtain.
    draw_tinted_home(area, target, out, 1.0, mode);

    for x in area.left()..area.right() {
        let col = x - area.left();
        let h1 = hash64(u64::from(col).wrapping_mul(0x517c_c1b7_2722_0a95));
        let h2 = hash64(u64::from(col).wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15));

        let delay = (h1 % 300) as f32 / 1000.0; // 0.00..0.30 of phase
        let tail_len = (6 + (h2 % 11) as u16).min(area.height.saturating_add(4)).max(3) as f32;
        let active_span = (1.0 - delay).max(0.25);
        let local = (progress - delay) / active_span;
        if local < 0.0 {
            continue;
        }
        // Sweep head from row -1 past bottom + tail_len so curtain exits cleanly by end of phase 2.
        let travel = h + tail_len + 2.0;
        let head_y = local * travel - 1.0;

        for y in area.top()..area.bottom() {
            let row = y - area.top();
            let dist = head_y - f32::from(row);
            if dist < 0.0 || dist > tail_len {
                continue;
            }
            if target.cell((x, y)).is_none_or(holds_picture) {
                continue;
            }
            let Some(dst) = out.cell_mut((x, y)) else { continue };
            let ch = glyph_for(col, row, shimmer_frame + u64::from(row) / 3);
            if dist < 1.0 {
                let fg = if mode == PaletteMode::Ansi16 {
                    Color::White
                } else {
                    to_color(HEAD_RGB, mode)
                };
                dst.set_char(ch)
                    .set_style(Style::new().fg(fg).bg(to_color(BLACK, mode)).add_modifier(Modifier::BOLD));
            } else {
                let fade = 1.0 - (dist / tail_len).clamp(0.0, 1.0);
                let rgb = [
                    0,
                    lerp_u8(45, 255, fade),
                    lerp_u8(12, 70, fade),
                ];
                let fg = if mode == PaletteMode::Ansi16 {
                    if fade > 0.6 {
                        Color::LightGreen
                    } else if fade > 0.25 {
                        Color::Green
                    } else {
                        Color::DarkGray
                    }
                } else {
                    to_color(rgb, mode)
                };
                dst.set_char(ch).set_style(Style::new().fg(fg).bg(to_color(BLACK, mode)));
                dst.modifier = Modifier::empty();
            }
        }
    }
}

fn draw_banner(area: Rect, target: &Buffer, out: &mut Buffer, version: &str, mode: PaletteMode) {
    if area.is_empty() {
        return;
    }
    let text = format!("Welcome to Chiltuipa {version}");
    let text_len = text.len() as u16;
    let bg = to_color(BLACK, mode);
    let fg = if mode == PaletteMode::Ansi16 {
        Color::LightGreen
    } else {
        to_color(BANNER_FG_RGB, mode)
    };
    let border_fg = if mode == PaletteMode::Ansi16 {
        Color::Green
    } else {
        to_color(BANNER_BORDER_RGB, mode)
    };

    let text_style = Style::new().fg(fg).bg(bg).add_modifier(Modifier::BOLD);
    let border_style = Style::new().fg(border_fg).bg(bg);

    let roomy = area.width >= text_len.saturating_add(6) && area.height >= 5;
    let boxed = if roomy { free_place(area, target, text_len + 4, 3) } else { None };
    if let Some(Rect { x: bx, y: by, width: box_w, .. }) = boxed {
        let inner_w = usize::from(box_w - 2);

        let top_bot = format!("+{}+", "-".repeat(inner_w));
        let mid = format!("| {text} |");

        for (dy, line) in [(0u16, top_bot.as_str()), (1u16, mid.as_str()), (2u16, top_bot.as_str())] {
            let y = by + dy;
            if y >= area.bottom() {
                continue;
            }
            for (dx, ch) in line.chars().enumerate() {
                let x = bx + dx as u16;
                if x >= area.right() {
                    break;
                }
                let is_border = dy != 1 || dx == 0 || dx == line.len() - 1;
                if let Some(dst) = out.cell_mut((x, y)) {
                    dst.set_char(ch).set_style(if is_border { border_style } else { text_style });
                }
            }
        }
    } else {
        let max_w = usize::from(area.width);
        let shown: String = text.chars().take(max_w).collect();
        let Some(Rect { x: x0, y, .. }) = free_place(area, target, shown.len() as u16, 1) else { return };
        for (dx, ch) in shown.chars().enumerate() {
            let x = x0 + dx as u16;
            if x >= area.right() {
                break;
            }
            if let Some(dst) = out.cell_mut((x, y)) {
                dst.set_char(ch).set_style(text_style);
            }
        }
    }
}

/// The `:intro matrix` demo animation.
pub struct Matrix;

pub static MATRIX: Matrix = Matrix;

impl Matrix {
    /// Draws a matrix frame using an explicit `PaletteMode` and version string (used by tests too).
    pub fn draw_with_mode(
        &self,
        ctx: &Context<'_>,
        target: &Buffer,
        out: &mut Buffer,
        mode: PaletteMode,
        version: &str,
    ) {
        let elapsed_ms = ctx.elapsed.as_millis() as u64;
        if elapsed_ms >= PHASE4_END_MS {
            return;
        }
        let area = ctx.area.intersection(target.area).intersection(out.area);
        if area.is_empty() {
            return;
        }

        if elapsed_ms < PHASE1_END_MS {
            let t = elapsed_ms as f32 / PHASE1_END_MS as f32;
            draw_tinted_home(area, target, out, t, mode);
        } else if elapsed_ms < PHASE2_END_MS {
            draw_rain_curtain(area, target, out, elapsed_ms, mode);
        } else if elapsed_ms < PHASE3_END_MS {
            draw_tinted_home(area, target, out, 1.0, mode);
            draw_banner(area, target, out, version, mode);
        } else {
            let t = (elapsed_ms - PHASE3_END_MS) as f32 / (PHASE4_END_MS - PHASE3_END_MS) as f32;
            draw_tinted_home(area, target, out, 1.0 - t, mode);
        }
    }
}

impl Animation for Matrix {
    fn name(&self) -> &'static str {
        "matrix"
    }

    fn duration(&self) -> Duration {
        MATRIX_DURATION
    }

    fn steps_ms(&self) -> &'static [u64] {
        &MATRIX_STEPS_MS
    }

    fn full_screen(&self) -> bool {
        true
    }

    fn draw(&self, ctx: &Context<'_>, target: &Buffer, out: &mut Buffer) {
        let mode = detect_palette_mode(ctx.depth);
        self.draw_with_mode(ctx, target, out, mode, env!("CHILTUIPA_VERSION"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cells::Shapes;

    fn sample_target(w: u16, h: u16) -> Buffer {
        let area = Rect::new(0, 0, w, h);
        let mut buf = Buffer::empty(area);
        for y in 0..h {
            for x in 0..w {
                let ch = if (x + y) % 3 == 0 { 'A' } else { ' ' };
                buf[(x, y)]
                    .set_char(ch)
                    .set_fg(Color::Rgb(200, 160, 120))
                    .set_bg(Color::Rgb(20, 24, 32));
            }
        }
        buf
    }

    fn ctx_at(elapsed_ms: u64, area: Rect, depth: Option<Depth>) -> Context<'static> {
        Context {
            elapsed: Duration::from_millis(elapsed_ms),
            area,
            depth,
            shapes: Shapes::Quadrants,
            dark: true,
            is_pictures: false,
            covers: &[],
        }
    }

    fn buf_text(buf: &Buffer) -> String {
        let mut out = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn matrix_is_deterministic_across_repeated_draws() {
        let target = sample_target(80, 24);
        for &ms in &[0u64, 150, 350, 650, 1250, 1800] {
            let mut out1 = target.clone();
            let mut out2 = target.clone();
            let ctx = ctx_at(ms, target.area, Some(Depth::True));
            MATRIX.draw_with_mode(&ctx, &target, &mut out1, PaletteMode::TrueColor, "0.5.0");
            MATRIX.draw_with_mode(&ctx, &target, &mut out2, PaletteMode::TrueColor, "0.5.0");
            assert_eq!(out1, out2, "frame at {ms} ms must be deterministic");
        }
    }

    #[test]
    fn matrix_duration_and_phases_match_spec() {
        assert_eq!(MATRIX.duration(), Duration::from_millis(2000));
        assert!(MATRIX.full_screen());
        let target = sample_target(80, 24);

        // Phase 1: tint preserves original characters, moves fg toward phosphor green.
        let mut p1 = target.clone();
        MATRIX.draw_with_mode(&ctx_at(150, target.area, Some(Depth::True)), &target, &mut p1, PaletteMode::TrueColor, "0.5.0");
        assert_eq!(p1[(0, 0)].symbol(), target[(0, 0)].symbol());
        assert_ne!(p1[(0, 0)].fg, target[(0, 0)].fg);

        // Phase 2: falling curtain emits printable ASCII rain with white-green heads and green tails.
        let mut p2 = target.clone();
        MATRIX.draw_with_mode(&ctx_at(550, target.area, Some(Depth::True)), &target, &mut p2, PaletteMode::TrueColor, "0.5.0");
        assert_ne!(p2, p1);
        let mut saw_rain = false;
        for cell in p2.content() {
            let c = cell.symbol().chars().next().unwrap();
            assert!(!c.is_control() && c != '\u{10EEEE}');
            if GLYPHS.contains(&(c as u8)) && cell.bg == Color::Rgb(0, 0, 0) {
                saw_rain = true;
            }
        }
        assert!(saw_rain, "expected rain glyphs during phase 2");

        // Phase 3: centered welcome banner.
        let mut p3 = target.clone();
        MATRIX.draw_with_mode(&ctx_at(1300, target.area, Some(Depth::True)), &target, &mut p3, PaletteMode::TrueColor, "0.5.0");
        let text = buf_text(&p3);
        assert!(text.contains("Welcome to Chiltuipa 0.5.0"), "banner missing:\n{text}");

        // Phase 4: fades back toward original theme colors.
        let mut p4_mid = target.clone();
        MATRIX.draw_with_mode(&ctx_at(1800, target.area, Some(Depth::True)), &target, &mut p4_mid, PaletteMode::TrueColor, "0.5.0");
        assert_ne!(p4_mid, target);
        assert!(!buf_text(&p4_mid).contains("Welcome to Chiltuipa"));

        // At 2.0 s: exact original target buffer.
        let mut end = target.clone();
        MATRIX.draw_with_mode(&ctx_at(2000, target.area, Some(Depth::True)), &target, &mut end, PaletteMode::TrueColor, "0.5.0");
        assert_eq!(end, target);
    }

    #[test]
    fn the_cells_of_a_picture_stay_as_they_are_and_the_banner_finds_a_place_beside_them() {
        let kitty = |x: u16, y: u16, cell: &mut Cell| {
            cell.set_symbol("\u{10EEEE}\u{305}\u{30D}").set_fg(Color::Rgb(0, x as u8, y as u8 + 1));
        };
        let sixel = |x: u16, _: u16, cell: &mut Cell| {
            cell.set_diff_option(if x == 10 { CellDiffOption::ForcedWidth(std::num::NonZeroU16::new(60).unwrap()) } else { CellDiffOption::Skip });
        };
        type Paint<'a> = &'a dyn Fn(u16, u16, &mut Cell);
        let kinds: [Paint; 2] = [&kitty, &sixel];
        for picture in kinds {
            // Over the middle, where the banner would be.
            let mut target = sample_target(80, 24);
            for y in 6..18 {
                for x in 10..70 {
                    picture(x, y, &mut target[(x, y)]);
                }
            }
            for mode in [PaletteMode::TrueColor, PaletteMode::Indexed256, PaletteMode::Ansi16] {
                for &ms in &MATRIX_STEPS_MS {
                    let mut out = target.clone();
                    MATRIX.draw_with_mode(&ctx_at(ms, target.area, Some(Depth::True)), &target, &mut out, mode, "0.5.0");
                    for y in 6..18 {
                        for x in 10..70 {
                            assert_eq!(out[(x, y)], target[(x, y)], "the picture's cell {x},{y} at {ms} ms");
                        }
                    }
                    if (PHASE2_END_MS..PHASE3_END_MS).contains(&ms) {
                        assert!(buf_text(&out).contains("| Welcome to Chiltuipa 0.5.0 |"), "no banner at {ms} ms");
                    }
                }
            }
        }
        // Only one row is free: the words without their box. None is free: no banner.
        for (from, seen) in [(1, true), (0, false)] {
            let mut target = sample_target(60, 9);
            for y in from..9 {
                for x in 0..60 {
                    kitty(x, y, &mut target[(x, y)]);
                }
            }
            let mut out = target.clone();
            MATRIX.draw_with_mode(&ctx_at(1300, target.area, Some(Depth::True)), &target, &mut out, PaletteMode::TrueColor, "0.5.0");
            assert_eq!(buf_text(&out).contains("Welcome to Chiltuipa 0.5.0"), seen);
        }
    }

    #[test]
    fn matrix_handles_tiny_and_large_terminals_without_oob() {
        for (w, h) in [(0u16, 0u16), (1, 1), (10, 3), (20, 8), (40, 14), (200, 50)] {
            let target = sample_target(w, h);
            for &ms in &[0u64, 150, 500, 1300, 1800, 2000] {
                let mut out = target.clone();
                let ctx = ctx_at(ms, Rect::new(0, 0, w, h), Some(Depth::True));
                MATRIX.draw_with_mode(&ctx, &target, &mut out, PaletteMode::TrueColor, "0.5.0");
                for cell in out.content() {
                    assert!(!cell.symbol().chars().any(|c| c.is_control() || c == '\u{10EEEE}'));
                }
            }
        }
        // Area extending beyond buffer must be clipped safely.
        let target = sample_target(30, 10);
        let mut out = target.clone();
        let big_area = Rect::new(0, 0, 100, 50);
        MATRIX.draw_with_mode(&ctx_at(550, big_area, Some(Depth::True)), &target, &mut out, PaletteMode::TrueColor, "0.5.0");
        MATRIX.draw_with_mode(&ctx_at(1300, big_area, Some(Depth::True)), &target, &mut out, PaletteMode::TrueColor, "0.5.0");
    }

    #[test]
    fn matrix_16_color_fallback_uses_only_ansi_16_colors() {
        assert!(is_16_color_term("linux", ""));
        assert!(is_16_color_term("xterm", ""));
        assert!(!is_16_color_term("xterm-256color", ""));
        assert!(!is_16_color_term("xterm", "truecolor"));

        let target = sample_target(80, 24);
        for &ms in &[150u64, 550, 1300, 1800] {
            let mut out = target.clone();
            let ctx = ctx_at(ms, target.area, Some(Depth::Indexed));
            MATRIX.draw_with_mode(&ctx, &target, &mut out, PaletteMode::Ansi16, "0.5.0");
            for cell in out.content() {
                for color in [cell.fg, cell.bg] {
                    assert!(
                        matches!(
                            color,
                            Color::Black
                                | Color::DarkGray
                                | Color::Green
                                | Color::LightGreen
                                | Color::White
                                | Color::Rgb(200, 160, 120)
                                | Color::Rgb(20, 24, 32)
                        ),
                        "unexpected non-ANSI16 color {color:?} at {ms} ms"
                    );
                }
            }
        }
    }
}
