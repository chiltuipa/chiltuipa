//! Big table radio drawn where a cover would sit when a live station has no picture of its own (#362).
//!
//! Keeps the same silhouette as the small radio sign in `source_icon.rs` (angled telescopic aerial,
//! rounded cabinet, round speaker on the left, dial window top-right, two round knobs bottom-right),
//! without sharing code or assets with it.
//!
//! - In terminals using the kitty graphics protocol, draws a sharp anti-aliased pixel image from
//!   simple signed-distance shapes in the active theme's colours, with soft light on the speaker
//!   cloth and the dial window, cached per `(size, theme, depth, cell)` and uploaded once.
//! - In every other terminal, draws a static table radio from box-drawing, block and braille
//!   characters in the theme's accent and dim styles, choosing the largest size that fits the room
//!   and drawing nothing when the room is smaller than the smallest size.
//! - Screen reader mode skips the drawing completely.

use super::theme::{self, Palette, Theme};
use super::Look;
use crate::app::App;
use crate::art::Kind;
use crate::cells::Depth;
use crate::shield::{Held, PLACEHOLDER};
use image::{DynamicImage, Rgba, RgbaImage};
use ratatui::{buffer::Buffer, layout::{Rect, Size}, style::Style, widgets::Widget, Frame};
use ratatui_image::{picker::ProtocolType, protocol::Protocol, Image, Resize};
use std::collections::{HashMap, HashSet, VecDeque};

/// Size tiers for the character drawing, chosen by available cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioSize {
    Small,
    Medium,
    Large,
    ExtraLarge,
}

impl RadioSize {
    pub fn dimensions(self) -> (u16, u16) {
        match self {
            RadioSize::Small => (24, 10),
            RadioSize::Medium => (40, 17),
            RadioSize::Large => (54, 23),
            RadioSize::ExtraLarge => (76, 32),
        }
    }

    /// Picks the largest radio size that fits in `area`, or `None` when none fits.
    pub fn choose(area: Rect) -> Option<RadioSize> {
        for tier in [RadioSize::ExtraLarge, RadioSize::Large, RadioSize::Medium, RadioSize::Small] {
            let (w, h) = tier.dimensions();
            if area.width >= w && area.height >= h {
                return Some(tier);
            }
        }
        None
    }
}

/// Colour role for a character cell of the text radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    None,
    Dim,
    Accent,
}

/// Braille dot bit for sub-cell coordinate `(dx, dy)` in `0..2 x 0..4`.
fn braille_bit(dx: usize, dy: usize) -> u8 {
    match (dx, dy) {
        (0, 0) => 0x01,
        (0, 1) => 0x02,
        (0, 2) => 0x04,
        (0, 3) => 0x40,
        (1, 0) => 0x08,
        (1, 1) => 0x10,
        (1, 2) => 0x20,
        (1, 3) => 0x80,
        _ => 0,
    }
}

/// Combined box/block/braille canvas with 2x4 sub-cell braille resolution.
struct Canvas {
    w: usize,
    h: usize,
    chars: Vec<char>,
    tones: Vec<Tone>,
    dots: Vec<u8>,
    dot_tones: Vec<Tone>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        let len = w * h;
        Canvas {
            w,
            h,
            chars: vec![' '; len],
            tones: vec![Tone::None; len],
            dots: vec![0; len],
            dot_tones: vec![Tone::None; len],
        }
    }

    fn set(&mut self, x: usize, y: usize, ch: char, tone: Tone) {
        if x < self.w && y < self.h {
            let idx = y * self.w + x;
            self.chars[idx] = ch;
            self.tones[idx] = tone;
        }
    }

    fn dot(&mut self, px: i32, py: i32, tone: Tone) {
        if px < 0 || py < 0 {
            return;
        }
        let (ux, uy) = (px as usize, py as usize);
        let (cx, cy) = (ux / 2, uy / 4);
        if cx >= self.w || cy >= self.h {
            return;
        }
        let idx = cy * self.w + cx;
        self.dots[idx] |= braille_bit(ux % 2, uy % 4);
        if tone == Tone::Accent || self.dot_tones[idx] == Tone::None {
            self.dot_tones[idx] = tone;
        }
    }

    fn dot_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, half_width: f32, tone: Tone) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len2 = dx * dx + dy * dy;
        let min_x = (x0.min(x1) - half_width).floor() as i32;
        let max_x = (x0.max(x1) + half_width).ceil() as i32;
        let min_y = (y0.min(y1) - half_width).floor() as i32;
        let max_y = (y0.max(y1) + half_width).ceil() as i32;
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let t = if len2 > 0.0 { (((fx - x0) * dx + (fy - y0) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let (nx, ny) = (x0 + t * dx, y0 + t * dy);
                let d = ((fx - nx).powi(2) + (fy - ny).powi(2)).sqrt();
                if d <= half_width {
                    self.dot(px, py, tone);
                }
            }
        }
    }

    fn dot_disc(&mut self, cx: f32, cy: f32, r: f32, tone: Tone) {
        let (x0, x1) = ((cx - r).floor() as i32, (cx + r).ceil() as i32);
        let (y0, y1) = ((cy - r).floor() as i32, (cy + r).ceil() as i32);
        for py in y0..=y1 {
            for px in x0..=x1 {
                let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                if d <= r {
                    self.dot(px, py, tone);
                }
            }
        }
    }

    fn dot_ring(&mut self, cx: f32, cy: f32, r_inner: f32, r_outer: f32, tone: Tone) {
        let (x0, x1) = ((cx - r_outer).floor() as i32, (cx + r_outer).ceil() as i32);
        let (y0, y1) = ((cy - r_outer).floor() as i32, (cy + r_outer).ceil() as i32);
        for py in y0..=y1 {
            for px in x0..=x1 {
                let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                if d >= r_inner && d <= r_outer {
                    self.dot(px, py, tone);
                }
            }
        }
    }

    fn box_rect(&mut self, x: usize, y: usize, w: usize, h: usize, tone: Tone) {
        if w < 2 || h < 2 {
            return;
        }
        let (x1, y1) = (x + w - 1, y + h - 1);
        self.set(x, y, '╭', tone);
        self.set(x1, y, '╮', tone);
        self.set(x, y1, '╰', tone);
        self.set(x1, y1, '╯', tone);
        for cx in (x + 1)..x1 {
            self.set(cx, y, '─', tone);
            self.set(cx, y1, '─', tone);
        }
        for cy in (y + 1)..y1 {
            self.set(x, cy, '│', tone);
            self.set(x1, cy, '│', tone);
        }
    }

    fn finish(self) -> Vec<Vec<(char, Tone)>> {
        let mut rows = Vec::with_capacity(self.h);
        for y in 0..self.h {
            let mut row = Vec::with_capacity(self.w);
            for x in 0..self.w {
                let idx = y * self.w + x;
                if self.chars[idx] != ' ' {
                    row.push((self.chars[idx], self.tones[idx]));
                } else if self.dots[idx] != 0 {
                    let ch = char::from_u32(0x2800 + u32::from(self.dots[idx])).unwrap_or(' ');
                    row.push((ch, self.dot_tones[idx]));
                } else {
                    row.push((' ', Tone::None));
                }
            }
            rows.push(row);
        }
        rows
    }
}

/// Renders the table radio as a grid of characters and theme tones for `size`.
pub fn render_grid(size: RadioSize) -> Vec<Vec<(char, Tone)>> {
    let (w_u16, h_u16) = size.dimensions();
    let (w, h) = (usize::from(w_u16), usize::from(h_u16));
    let mut c = Canvas::new(w, h);

    // Cabinet bounds in cells, leaving top room for the angled aerial and bottom row for feet.
    let (cab_x, cab_y, cab_w, cab_h) = match size {
        RadioSize::Small => (1, 3, w - 2, h - 4),
        RadioSize::Medium => (1, 4, w - 2, h - 5),
        RadioSize::Large => (1, 6, w - 2, h - 7),
        RadioSize::ExtraLarge => (1, 8, w - 2, h - 9),
    };

    // Feet under the cabinet.
    let foot_y = cab_y + cab_h;
    let foot_w = (cab_w / 7).max(2);
    for dx in 0..foot_w {
        c.set(cab_x + 2 + dx, foot_y, '▀', Tone::Dim);
        c.set(cab_x + cab_w - 2 - foot_w + dx, foot_y, '▀', Tone::Dim);
    }

    // Telescopic aerial rising diagonally up-right from the top-left of the cabinet (same shape as issue 333).
    let (ax0, ay0) = ((cab_x as f32 + cab_w as f32 * 0.22) * 2.0, (cab_y as f32) * 4.0);
    let (ax1, ay1) = ((cab_x as f32 + cab_w as f32 * 0.78) * 2.0, 2.0);
    let rod_hw = match size {
        RadioSize::Small => 0.75,
        RadioSize::Medium => 0.85,
        RadioSize::Large => 1.0,
        RadioSize::ExtraLarge => 1.25,
    };
    c.dot_line(ax0, ay0, ax1, ay1, rod_hw, Tone::Accent);
    let tip_r = match size {
        RadioSize::Small => 1.3,
        RadioSize::Medium => 1.8,
        RadioSize::Large => 2.2,
        RadioSize::ExtraLarge => 2.8,
    };
    c.dot_disc(ax1, ay1, tip_r, Tone::Accent);
    // Small base collar where the aerial joins the top edge of the cabinet.
    let base_cx = (ax0 / 2.0).round() as usize;
    c.set(base_cx, cab_y, '┴', Tone::Accent);
    if size != RadioSize::Small && base_cx > cab_x + 1 {
        c.set(base_cx - 1, cab_y, '━', Tone::Accent);
    }

    // Cabinet frame with rounded box-drawing corners.
    c.box_rect(cab_x, cab_y, cab_w, cab_h, Tone::Dim);
    // Re-stamp aerial collar over the top edge.
    c.set(base_cx, cab_y, '┴', Tone::Accent);
    if size != RadioSize::Small && base_cx > cab_x + 1 {
        c.set(base_cx - 1, cab_y, '━', Tone::Accent);
    }

    // Round speaker on the left side (in 2x4 braille dot space, 1 dot = 1:1 square in a 1:2 font).
    let (sp_cx, sp_cy, sp_r) = match size {
        RadioSize::Small => (13.0, 24.0, 8.2),
        RadioSize::Medium => (22.5, 42.0, 15.2),
        RadioSize::Large => (30.5, 58.0, 21.5),
        RadioSize::ExtraLarge => (42.5, 80.0, 30.0),
    };
    let ring_w = match size {
        RadioSize::Small => 1.15,
        RadioSize::Medium => 1.4,
        RadioSize::Large => 1.75,
        RadioSize::ExtraLarge => 2.2,
    };
    c.dot_ring(sp_cx, sp_cy, sp_r - ring_w, sp_r, Tone::Accent);
    let inner_r = sp_r - ring_w - 0.9;
    // Woven speaker cloth dots with a clean center acoustic ring hint.
    let cloth_step = match size {
        RadioSize::Small => 2,
        RadioSize::Medium => 2,
        RadioSize::Large => 3,
        RadioSize::ExtraLarge => 3,
    };
    let (sx0, sx1) = ((sp_cx - inner_r).floor() as i32, (sp_cx + inner_r).ceil() as i32);
    let (sy0, sy1) = ((sp_cy - inner_r).floor() as i32, (sp_cy + inner_r).ceil() as i32);
    for py in sy0..=sy1 {
        for px in sx0..=sx1 {
            let d = ((px as f32 + 0.5 - sp_cx).powi(2) + (py as f32 + 0.5 - sp_cy).powi(2)).sqrt();
            if d > inner_r {
                continue;
            }
            let row_shift = ((py.rem_euclid(cloth_step * 2)) / cloth_step) * (cloth_step / 2).max(1);
            if py.rem_euclid(cloth_step) == 0 && (px + row_shift).rem_euclid(cloth_step) == 0 {
                c.dot(px, py, Tone::Dim);
            }
        }
    }
    if size != RadioSize::Small {
        let cap_r = inner_r * 0.28;
        c.dot_ring(sp_cx, sp_cy, cap_r - 0.9, cap_r, Tone::Dim);
    }

    // Dial window on the upper-right.
    let (dx, dy, dw, dh) = match size {
        RadioSize::Small => (13, 4, 8, 2),
        RadioSize::Medium => (22, 6, 15, 4),
        RadioSize::Large => (30, 8, 20, 6),
        RadioSize::ExtraLarge => (42, 11, 29, 8),
    };
    if size == RadioSize::Small {
        // Compact dial bar with ticks and needle.
        for x in dx..(dx + dw) {
            c.set(x, dy, '─', Tone::Dim);
            c.set(x, dy + 1, '─', Tone::Dim);
        }
        c.set(dx, dy, '╭', Tone::Dim);
        c.set(dx + dw - 1, dy, '╮', Tone::Dim);
        c.set(dx, dy + 1, '╰', Tone::Dim);
        c.set(dx + dw - 1, dy + 1, '╯', Tone::Dim);
        for x in (dx + 1)..(dx + dw - 1) {
            c.set(x, dy, '▁', Tone::Dim);
        }
        c.set(dx + dw * 2 / 5, dy, '┃', Tone::Accent);
        c.set(dx + dw * 2 / 5, dy + 1, '┃', Tone::Accent);
    } else {
        c.box_rect(dx, dy, dw, dh, Tone::Dim);
        let scale_y = dy + dh / 2;
        let inner_x0 = dx + 1;
        let inner_x1 = dx + dw - 1;
        for (i, x) in (inner_x0..inner_x1).enumerate() {
            let tick = if i % 2 == 0 { '┴' } else { '─' };
            c.set(x, scale_y, tick, Tone::Dim);
            if dh >= 6 && scale_y > dy + 1 && i % 2 == 0 {
                c.set(x, scale_y - 1, '╵', Tone::Dim);
            }
            if dh >= 6 && scale_y + 1 < dy + dh - 1 {
                c.set(x, scale_y + 1, '─', Tone::Dim);
            }
            if dh >= 8 && scale_y >= dy + 2 {
                c.set(x, dy + 1, '▀', Tone::Dim);
            }
        }
        // Glowing tuning needle in accent colour.
        let needle_x = inner_x0 + ((inner_x1 - inner_x0) * 42) / 100;
        for y in (dy + 1)..(dy + dh - 1) {
            c.set(needle_x, y, '┃', Tone::Accent);
        }
        if dh >= 6 {
            c.set(needle_x, dy, '┳', Tone::Accent);
            c.set(needle_x, dy + dh - 1, '┻', Tone::Accent);
        }
    }

    // Two round knobs side-by-side on the lower-right (drawn in 2x4 braille dot space).
    let (k1x, k2x, ky, kr, kw) = match size {
        RadioSize::Small => (30.0, 38.0, 30.0, 2.7, 1.0),
        RadioSize::Medium => (51.5, 66.5, 51.5, 5.2, 1.2),
        RadioSize::Large => (70.0, 91.0, 71.0, 7.6, 1.6),
        RadioSize::ExtraLarge => (99.0, 129.0, 98.0, 10.6, 2.1),
    };
    for (kx, angle) in [(k1x, -2.25_f32), (k2x, -0.85_f32)] {
        c.dot_ring(kx, ky, kr - kw, kr, Tone::Dim);
        let tip_x = kx + angle.cos() * (kr - kw * 0.45);
        let tip_y = ky + angle.sin() * (kr - kw * 0.45);
        let start_x = kx + angle.cos() * (kr * 0.18);
        let start_y = ky + angle.sin() * (kr * 0.18);
        c.dot_line(start_x, start_y, tip_x, tip_y, (kw * 0.55).max(0.7), Tone::Accent);
        if size != RadioSize::Small {
            c.dot_disc(kx, ky, (kr * 0.16).max(0.9), Tone::Accent);
        }
    }

    c.finish()
}

/// Renders the character radio for `size` as plain text (for reports and tests).
pub fn render_plain(size: RadioSize) -> String {
    render_grid(size)
        .into_iter()
        .map(|row| row.into_iter().map(|(ch, _)| ch).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Colours used by the pixel renderer, derived from the active theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RadioColours {
    pub back: [u8; 3],
    pub cabinet: [u8; 3],
    pub accent: [u8; 3],
    pub dim: [u8; 3],
    pub text: [u8; 3],
    pub dark: bool,
}

impl RadioColours {
    /// The colours of a theme that needs nothing but its name.
    pub fn for_theme(theme: Theme, depth: Option<Depth>, terminal_dark: bool) -> RadioColours {
        RadioColours::of(theme::palette_for(theme.shown(depth), depth), terminal_dark)
    }

    /// The colours of the palette the window has now (a theme of Chilpa or of a file too); without one, where the
    /// colours are the terminal's own, those that go with a dark or a light terminal.
    pub fn of(palette: Option<Palette>, terminal_dark: bool) -> RadioColours {
        let p = palette.or_else(|| {
            let fallback = if terminal_dark { Theme::Dark } else { Theme::Light };
            theme::palette(fallback)
        });
        let p = p.expect("Dark and Light palettes exist");
        let dark = theme::luminance(p.back) < 0.18;
        let cabinet = if dark {
            mix(p.back, p.dim, 0.18)
        } else {
            mix(p.back, p.dim, 0.16)
        };
        RadioColours { back: p.back, cabinet, accent: p.accent, dim: p.dim, text: p.text, dark }
    }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (f32::from(a[0]) * (1.0 - t) + f32::from(b[0]) * t).round().clamp(0.0, 255.0) as u8,
        (f32::from(a[1]) * (1.0 - t) + f32::from(b[1]) * t).round().clamp(0.0, 255.0) as u8,
        (f32::from(a[2]) * (1.0 - t) + f32::from(b[2]) * t).round().clamp(0.0, 255.0) as u8,
    ]
}

fn blend_rgba(dst: &mut [f32; 4], src: [u8; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let out_a = a + dst[3] * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    for i in 0..3 {
        let s = f32::from(src[i]) / 255.0;
        dst[i] = (s * a + dst[i] * dst[3] * (1.0 - a)) / out_a;
    }
    dst[3] = out_a;
}

fn smooth_cov(sdf: f32, px: f32) -> f32 {
    (0.5 - sdf / px).clamp(0.0, 1.0)
}

fn sd_round_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hx + r;
    let qy = (py - cy).abs() - hy + r;
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
}

fn sd_segment(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> (f32, f32) {
    let (pax, pay) = (px - x0, py - y0);
    let (bax, bay) = (x1 - x0, y1 - y0);
    let denom = bax * bax + bay * bay;
    let h = if denom > 0.0 { ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0) } else { 0.0 };
    (((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt(), h)
}

/// Renders the sharp anti-aliased table radio image at `width x height` pixels in `colours`.
/// Uses only pure-Rust signed-distance shapes and `image::RgbaImage` (no new dependencies).
pub fn render_rgba(width: u32, height: u32, colours: RadioColours) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);
    let side = (width.min(height).max(1)) as f32;
    let ox = (width as f32 - side) * 0.5;
    let oy = (height as f32 - side) * 0.5;
    let px_unit = 1.0 / side;

    let white = [255, 255, 255];
    let black = [0, 0, 0];
    let cab_top = mix(colours.cabinet, if colours.dark { white } else { colours.dim }, 0.10);
    let cab_bot = mix(colours.cabinet, black, if colours.dark { 0.35 } else { 0.12 });
    let rim_col = mix(colours.dim, colours.accent, 0.25);
    let panel_bg = if colours.dark { mix(colours.back, colours.dim, 0.08) } else { mix(colours.back, colours.dim, 0.22) };
    let cloth_base = if colours.dark { mix(colours.back, colours.dim, 0.26) } else { mix(colours.back, colours.dim, 0.42) };
    let cloth_hole = if colours.dark { mix(colours.back, black, 0.6) } else { mix(colours.dim, black, 0.32) };
    let cloth_light = mix(colours.accent, white, if colours.dark { 0.38 } else { 0.28 });
    let dial_bg = if colours.dark { mix(colours.back, colours.accent, 0.14) } else { mix(colours.back, colours.accent, 0.10) };
    let dial_glow = mix(colours.accent, white, if colours.dark { 0.52 } else { 0.36 });
    let needle_col = mix(colours.accent, white, if colours.dark { 0.35 } else { 0.0 });
    let knob_body = if colours.dark { mix(colours.cabinet, colours.dim, 0.32) } else { mix(colours.cabinet, colours.dim, 0.35) };
    let knob_face = if colours.dark { mix(colours.back, colours.dim, 0.22) } else { mix(colours.back, colours.dim, 0.18) };

    for y in 0..height {
        let v = (y as f32 + 0.5 - oy) / side;
        for x in 0..width {
            let u = (x as f32 + 0.5 - ox) / side;
            let mut acc = [0.0f32; 4];

            // Soft ambient shadow beneath the cabinet.
            let sh_dx = (u - 0.50) / 0.44;
            let sh_dy = (v - 0.905) / 0.042;
            let sh_d = (sh_dx * sh_dx + sh_dy * sh_dy).sqrt();
            if sh_d < 1.0 {
                let s = (1.0 - sh_d).powi(2) * if colours.dark { 0.45 } else { 0.22 };
                blend_rgba(&mut acc, black, s);
            }

            // Angled telescopic aerial behind the cabinet top edge (same silhouette as issue 333).
            let (rod_d, rod_t) = sd_segment(u, v, 0.255, 0.34, 0.745, 0.115);
            let rod_r = 0.0115 - 0.004 * rod_t;
            let rod_cov = smooth_cov(rod_d - rod_r, px_unit);
            if rod_cov > 0.0 {
                let shine = mix(colours.dim, mix(colours.accent, white, 0.45), 0.55 + 0.35 * (1.0 - rod_t));
                blend_rgba(&mut acc, shine, rod_cov);
            }
            // Tip ball with soft highlight.
            let tip_d = ((u - 0.745).powi(2) + (v - 0.115).powi(2)).sqrt() - 0.024;
            let tip_cov = smooth_cov(tip_d, px_unit);
            if tip_cov > 0.0 {
                let hl = ((u - 0.737).powi(2) + (v - 0.107).powi(2)).sqrt() / 0.032;
                let tip_col = mix(mix(colours.accent, white, 0.55), colours.accent, hl.clamp(0.0, 1.0));
                blend_rgba(&mut acc, tip_col, tip_cov);
            }

            // Aerial base collar on the cabinet roof.
            let collar_d = sd_round_box(u, v, 0.255, 0.328, 0.030, 0.019, 0.008);
            let collar_cov = smooth_cov(collar_d, px_unit);
            if collar_cov > 0.0 {
                blend_rgba(&mut acc, mix(colours.dim, colours.accent, 0.4), collar_cov);
            }

            // Two small feet beneath the cabinet.
            for fcx in [0.21_f32, 0.79_f32] {
                let fd = sd_round_box(u, v, fcx, 0.883, 0.064, 0.022, 0.010);
                let fc = smooth_cov(fd, px_unit);
                if fc > 0.0 {
                    blend_rgba(&mut acc, mix(colours.dim, black, 0.45), fc);
                }
            }

            // Main rounded cabinet body.
            let cab_d = sd_round_box(u, v, 0.50, 0.60, 0.43, 0.27, 0.055);
            let cab_cov = smooth_cov(cab_d, px_unit);
            if cab_cov > 0.0 {
                let gy = ((v - 0.33) / 0.54).clamp(0.0, 1.0);
                let mut body = mix(cab_top, cab_bot, gy);
                // Crisp outer border frame.
                let edge_t = smooth_cov(cab_d.abs() - 0.009, px_unit);
                if edge_t > 0.0 {
                    body = mix(body, rim_col, edge_t * 0.88);
                }
                // Soft top bevel highlight.
                let inner_d = sd_round_box(u, v, 0.50, 0.60, 0.415, 0.255, 0.045);
                if inner_d < 0.0 && inner_d > -0.016 && v < 0.41 {
                    let top_hl = (1.0 - (v - 0.34).max(0.0) / 0.07).clamp(0.0, 1.0);
                    body = mix(body, mix(colours.accent, white, 0.5), top_hl * if colours.dark { 0.22 } else { 0.16 });
                }
                blend_rgba(&mut acc, body, cab_cov);

                // Slightly recessed front face plate.
                let face_d = sd_round_box(u, v, 0.50, 0.605, 0.398, 0.236, 0.036);
                let face_cov = smooth_cov(face_d, px_unit);
                if face_cov > 0.0 {
                    blend_rgba(&mut acc, panel_bg, face_cov * 0.85);
                }
            }

            // Left side: round speaker with bezel and soft-lit woven cloth grille.
            let (sp_cx, sp_cy, sp_outer, sp_inner) = (0.31_f32, 0.605_f32, 0.212_f32, 0.184_f32);
            let sp_dist = ((u - sp_cx).powi(2) + (v - sp_cy).powi(2)).sqrt();
            let sp_rim_cov = smooth_cov(sp_dist - sp_outer, px_unit);
            if sp_rim_cov > 0.0 {
                // Bevelled metallic/accent rim lit from top-left.
                let dir_l = (((sp_cx - u) + (sp_cy - v)) / (sp_outer * 2.0)).clamp(-1.0, 1.0) * 0.5 + 0.5;
                let bezel = mix(colours.dim, mix(colours.accent, white, 0.25), 0.30 + 0.62 * dir_l);
                blend_rgba(&mut acc, bezel, sp_rim_cov);
            }
            let sp_in_cov = smooth_cov(sp_dist - sp_inner, px_unit);
            if sp_in_cov > 0.0 {
                // Soft radial studio light on the speaker cloth centered slightly upper-left.
                let lg_d = ((u - 0.245).powi(2) + (v - 0.525).powi(2)).sqrt() / 0.31;
                let light = (1.0 - lg_d).clamp(0.0, 1.0).powf(1.35);
                let mut cloth = mix(cloth_base, cloth_light, light * if colours.dark { 0.42 } else { 0.32 });

                // Woven grille dot pattern, faded subtly when pixel size is very small.
                let pitch = 0.024_f32;
                let cells_per_pitch = pitch * side;
                if cells_per_pitch >= 2.2 {
                    let row = (v / (pitch * 0.866)).floor();
                    let row_off = if (row as i32).rem_euclid(2) == 0 { 0.0 } else { pitch * 0.5 };
                    let fu = ((u + row_off) / pitch).fract() - 0.5;
                    let fv = (v / (pitch * 0.866)).fract() - 0.5;
                    let hole_d = (fu * fu + fv * fv).sqrt() - 0.24;
                    let hole_fade = ((cells_per_pitch - 2.2) / 2.5).clamp(0.0, 1.0);
                    let hole_cov = (0.5 - hole_d * cells_per_pitch).clamp(0.0, 1.0) * hole_fade;
                    cloth = mix(cloth, cloth_hole, hole_cov * if colours.dark { 0.68 } else { 0.44 });
                }

                // Subtle acoustic cone shadow near center dust cap.
                let cap_shadow = (1.0 - (sp_dist / 0.095)).clamp(0.0, 1.0).powi(2);
                cloth = mix(cloth, cloth_hole, cap_shadow * 0.20);
                // Inner rim drop shadow from the speaker bezel.
                let rim_sh = ((sp_dist - (sp_inner - 0.026)) / 0.026).clamp(0.0, 1.0);
                cloth = mix(cloth, black, rim_sh.powi(2) * if colours.dark { 0.50 } else { 0.22 });
                blend_rgba(&mut acc, cloth, sp_in_cov);
            }

            // Right side top: illuminated dial window with scale ticks, needle and soft glass sheen.
            let dial_outer_d = sd_round_box(u, v, 0.72, 0.505, 0.148, 0.090, 0.024);
            let dial_frame_cov = smooth_cov(dial_outer_d, px_unit);
            if dial_frame_cov > 0.0 {
                blend_rgba(&mut acc, mix(colours.dim, black, 0.35), dial_frame_cov);
            }
            let dial_d = sd_round_box(u, v, 0.72, 0.505, 0.135, 0.077, 0.017);
            let dial_cov = smooth_cov(dial_d, px_unit);
            if dial_cov > 0.0 {
                let gd = ((u - 0.71).powi(2) / (0.16_f32.powi(2)) + (v - 0.49).powi(2) / (0.095_f32.powi(2))).sqrt();
                let glow = (1.0 - gd).clamp(0.0, 1.0).powf(1.25);
                let mut dcol = mix(dial_bg, dial_glow, glow * if colours.dark { 0.46 } else { 0.30 });

                // Horizontal tuning lines.
                let line1 = smooth_cov((v - 0.515).abs() - 0.0028, px_unit);
                let in_scale = smooth_cov((u - 0.72).abs() - 0.112, px_unit);
                dcol = mix(dcol, colours.dim, line1 * in_scale * 0.85);
                let line2 = smooth_cov((v - 0.548).abs() - 0.0018, px_unit);
                dcol = mix(dcol, colours.dim, line2 * in_scale * 0.45);

                // Crisp frequency tick marks.
                for i in 0..=10 {
                    let tx = 0.608 + (i as f32) * (0.224 / 10.0);
                    let major = i % 2 == 0;
                    let half_h = if major { 0.022 } else { 0.011 };
                    let tick_x = smooth_cov((u - tx).abs() - if major { 0.0024 } else { 0.0016 }, px_unit);
                    let tick_y = smooth_cov((v - (0.515 - half_h)).abs() - half_h, px_unit);
                    dcol = mix(dcol, if major { colours.text } else { colours.dim }, tick_x * tick_y * 0.75);
                }

                // Glowing vertical tuning needle.
                let needle_dx = (u - 0.692).abs();
                let halo = (1.0 - needle_dx / 0.018).clamp(0.0, 1.0).powi(2);
                dcol = mix(dcol, colours.accent, halo * 0.38);
                let needle_cov = smooth_cov(needle_dx - 0.0046, px_unit);
                dcol = mix(dcol, needle_col, needle_cov);

                // Soft diagonal glass sheen across the upper-left corner.
                let sheen = (1.0 - ((u - 0.635) + (v - 0.445) * 1.4).abs() / 0.055).clamp(0.0, 1.0);
                if v < 0.53 {
                    dcol = mix(dcol, white, sheen * if colours.dark { 0.14 } else { 0.22 });
                }
                blend_rgba(&mut acc, dcol, dial_cov);
            }

            // Right side bottom: two round bevelled knobs with indicator notches.
            for (kcx, kcy, angle) in [(0.648_f32, 0.735_f32, -2.25_f32), (0.792_f32, 0.735_f32, -0.85_f32)] {
                let sh_d = ((u - (kcx + 0.008)).powi(2) + (v - (kcy + 0.012)).powi(2)).sqrt() - 0.070;
                let sh_cov = smooth_cov(sh_d, px_unit);
                if sh_cov > 0.0 {
                    blend_rgba(&mut acc, black, sh_cov * if colours.dark { 0.48 } else { 0.18 });
                }

                let kd = ((u - kcx).powi(2) + (v - kcy).powi(2)).sqrt();
                let k_cov = smooth_cov(kd - 0.068, px_unit);
                if k_cov > 0.0 {
                    let dir_l = (((kcx - u) + (kcy - v)) / 0.136).clamp(-1.0, 1.0) * 0.5 + 0.5;
                    let mut kc = mix(knob_body, mix(colours.dim, white, 0.28), dir_l * 0.45);
                    let face_cov = smooth_cov(kd - 0.051, px_unit);
                    if face_cov > 0.0 {
                        let face = mix(knob_face, mix(colours.accent, white, 0.35), dir_l * 0.20);
                        kc = mix(kc, face, face_cov);
                    }
                    // Accent indicator notch.
                    let (nx0, ny0) = (kcx + angle.cos() * 0.012, kcy + angle.sin() * 0.012);
                    let (nx1, ny1) = (kcx + angle.cos() * 0.044, kcy + angle.sin() * 0.044);
                    let (nd, _) = sd_segment(u, v, nx0, ny0, nx1, ny1);
                    let n_cov = smooth_cov(nd - 0.0055, px_unit);
                    kc = mix(kc, colours.accent, n_cov);
                    // Subtle center cap.
                    let cap_cov = smooth_cov(kd - 0.010, px_unit);
                    kc = mix(kc, mix(colours.accent, colours.dim, 0.45), cap_cov * 0.65);
                    blend_rgba(&mut acc, kc, k_cov);
                }
            }

            let out = if acc[3] > 0.0 {
                let to_u8 = |f: f32| (f.clamp(0.0, 1.0) * 255.0).round() as u8;
                Rgba([to_u8(acc[0]), to_u8(acc[1]), to_u8(acc[2]), to_u8(acc[3])])
            } else {
                Rgba([0, 0, 0, 0])
            };
            img.put_pixel(x, y, out);
        }
    }
    img
}

/// Key identifying a cached kitty radio picture.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    width_px: u32,
    height_px: u32,
    colours: RadioColours,
    cell: (u16, u16),
}

struct Made {
    protocol: Protocol,
    transmit: String,
}

const MAX_CACHED: usize = 8;

/// Cache of rendered kitty radio pictures, keyed by pixel size and colours.
#[derive(Default)]
pub struct Cache {
    made: HashMap<Key, Option<Made>>,
    order: VecDeque<Key>,
    sent: HashSet<Key>,
    used: Vec<(Key, Rect)>,
    area: Rect,
    generation: u64,
    /// How many kitty radio images have been rendered (for tests and diagnostics).
    pub renders: usize,
}

impl Cache {
    pub fn forget(&mut self) {
        self.made.clear();
        self.order.clear();
        self.sent.clear();
    }

    pub fn begin(&mut self, area: Rect, generation: u64) {
        if area != self.area || generation != self.generation {
            self.forget();
        }
        self.area = area;
        self.generation = generation;
        self.used.clear();
    }

    pub fn finish(&mut self, buffer: &Buffer, held: &mut Held) {
        for (key, at) in std::mem::take(&mut self.used) {
            if self.sent.contains(&key) {
                continue;
            }
            let Some(Some(made)) = self.made.get(&key) else { continue };
            if !buffer[(at.x, at.y)].symbol().starts_with(PLACEHOLDER) {
                continue;
            }
            held.add(at.x, at.y, made.transmit.clone());
            self.sent.insert(key);
        }
    }

    pub fn cached_count(&self) -> usize {
        self.made.len()
    }

    fn draw_kitty(
        &mut self,
        kind: &Kind,
        colours: RadioColours,
        area: Rect,
        buffer: &mut Buffer,
    ) -> Option<Rect> {
        let Kind::Pictures(picker) = kind else { return None };
        if picker.protocol_type() != ProtocolType::Kitty || area.is_empty() {
            return None;
        }
        let cell = kind.cell();
        let (cw, ch) = (u32::from(cell.0.max(1)), u32::from(cell.1.max(1)));
        let (room_w, room_h) = (u32::from(area.width) * cw, u32::from(area.height) * ch);
        let side = room_w.min(room_h);
        if side < 24 {
            return None;
        }
        let cols = (side / cw).max(1).min(u32::from(area.width)) as u16;
        let rows = (side / ch).max(1).min(u32::from(area.height)) as u16;
        let (width_px, height_px) = (u32::from(cols) * cw, u32::from(rows) * ch);
        let key = Key { width_px, height_px, colours, cell };
        if !self.made.contains_key(&key) {
            while self.order.len() >= MAX_CACHED {
                if let Some(old) = self.order.pop_front() {
                    self.made.remove(&old);
                    self.sent.remove(&old);
                }
            }
            let img = render_rgba(width_px, height_px, colours);
            let protocol = picker.new_protocol(DynamicImage::ImageRgba8(img), Size::new(cols, rows), Resize::Fit(None)).ok();
            let made = protocol.map(|protocol| {
                let mut scratch = Buffer::empty(Rect::new(0, 0, cols, rows));
                Image::new(&protocol).render(Rect::new(0, 0, cols, rows), &mut scratch);
                let first = scratch[(0, 0)].symbol().to_string();
                let transmit = first.split(PLACEHOLDER).next().unwrap_or_default().to_string();
                Made { protocol, transmit }
            });
            if made.is_some() {
                self.renders += 1;
            }
            self.order.push_back(key.clone());
            self.made.insert(key.clone(), made);
        } else {
            self.order.retain(|k| k != &key);
            self.order.push_back(key.clone());
        }
        let Some(Some(made)) = self.made.get(&key) else { return None };
        let at = Rect::new(
            area.x + (area.width - cols) / 2,
            area.y + (area.height - rows) / 2,
            cols,
            rows,
        );
        Image::new(&made.protocol).render(at, buffer);
        self.used.push((key, at));
        Some(at)
    }
}

/// Whether kitty graphics can be used for the big radio (`Theme::None` / `NO_COLOR` cannot carry
/// kitty placeholder colour IDs, so those terminals fall back to the character drawing).
pub fn can_kitty(kind: &Kind, theme: Theme, depth: Option<Depth>) -> bool {
    matches!(kind, Kind::Pictures(picker) if picker.protocol_type() == ProtocolType::Kitty)
        && theme.shown(depth) != Theme::None
}

/// Whether a big radio (kitty picture or character drawing) fits in `area`.
pub fn can_draw(kind: &Kind, theme: Theme, depth: Option<Depth>, area: Rect) -> bool {
    if RadioSize::choose(area).is_some() {
        return true;
    }
    if !can_kitty(kind, theme, depth) {
        return false;
    }
    let (cw, ch) = kind.cell();
    (u32::from(area.width) * u32::from(cw.max(1)))
        .min(u32::from(area.height) * u32::from(ch.max(1)))
        >= 24
}

/// Draws the big radio centered in `area` when a live station has no cover picture.
/// Returns `Some(rect)` where it was drawn, or `None` in screen reader mode or when there is no room.
pub(super) fn draw(frame: &mut Frame, app: &mut App, look: &Look, area: Rect) -> Option<Rect> {
    if app.reader.on || area.is_empty() {
        return None;
    }
    if can_kitty(app.gallery.kind(), app.config.theme, app.terminal.colors) {
        let colours = RadioColours::of(app.theme_palette(app.terminal.colors), app.terminal.dark);
        if let Some(at) = app.radio_art.draw_kitty(
            app.gallery.kind(),
            colours,
            area,
            frame.buffer_mut(),
        ) {
            app.drawn.push(("radio:big".to_string(), at));
            return Some(at);
        }
    }
    let size = RadioSize::choose(area)?;
    let (w, h) = size.dimensions();
    let at = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let grid = render_grid(size);
    let buffer = frame.buffer_mut();
    for (dy, row) in grid.into_iter().enumerate() {
        for (dx, (ch, tone)) in row.into_iter().enumerate() {
            if ch == ' ' {
                continue;
            }
            let style = match tone {
                Tone::Accent => look.accent,
                Tone::Dim => look.dim,
                Tone::None => Style::default(),
            };
            buffer[(at.x + dx as u16, at.y + dy as u16)].set_char(ch).set_style(style);
        }
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_selection_matches_target_terminal_cover_boxes() {
        assert_eq!(RadioSize::choose(Rect::new(0, 0, 23, 10)), None);
        assert_eq!(RadioSize::choose(Rect::new(0, 0, 24, 9)), None);
        assert_eq!(RadioSize::choose(Rect::new(0, 0, 30, 15)), Some(RadioSize::Small));
        // 80x24 immersive cover area (~46x23) -> Medium
        assert_eq!(RadioSize::choose(Rect::new(0, 0, 46, 23)), Some(RadioSize::Medium));
        // 129x29 immersive cover area (~56x28) -> Large
        assert_eq!(RadioSize::choose(Rect::new(0, 0, 56, 28)), Some(RadioSize::Large));
        // 200x60 immersive cover area (~118x59) -> ExtraLarge
        assert_eq!(RadioSize::choose(Rect::new(0, 0, 118, 59)), Some(RadioSize::ExtraLarge));
    }

    #[test]
    fn text_radio_uses_box_block_and_braille_characters_with_exact_bounds() {
        for size in [RadioSize::Small, RadioSize::Medium, RadioSize::Large, RadioSize::ExtraLarge] {
            let (w, h) = size.dimensions();
            let grid = render_grid(size);
            assert_eq!(grid.len(), usize::from(h));
            assert!(grid.iter().all(|row| row.len() == usize::from(w)));
            let plain = render_plain(size);
            assert!(plain.chars().any(|c| matches!(c, '╭' | '╮' | '╰' | '╯' | '─' | '│')), "{size:?}");
            assert!(plain.chars().any(|c| matches!(c, '▀' | '┃' | '▁')), "{size:?}");
            assert!(plain.chars().any(|c| ('\u{2800}'..='\u{28FF}').contains(&c)), "{size:?}");
        }
    }

    #[test]
    fn the_colours_are_those_of_the_palette_of_the_window() {
        let light = chilpa_api::theme::choice::entries().iter().map(|entry| theme::from_chilpa(&chilpa_api::theme::choice::resolve(&entry.slug, false, None), Some(Depth::True))).find(|p| theme::luminance(p.back) > 0.5);
        let light = light.expect("Chilpa has a light theme");
        let (back, accent) = (light.back, light.accent);
        let colours = RadioColours::of(Some(light), true);
        assert_eq!((colours.back, colours.accent, colours.dark), (back, accent, false), "not those of the terminal, which is dark");
        assert!(RadioColours::of(None, true).dark && !RadioColours::of(None, false).dark);
    }

    #[test]
    fn pixel_radio_renders_with_alpha_and_theme_colours() {
        let dark = render_rgba(240, 240, RadioColours::for_theme(Theme::Dark, Some(Depth::True), true));
        let light = render_rgba(240, 240, RadioColours::for_theme(Theme::Light, Some(Depth::True), false));
        assert_eq!(dark.dimensions(), (240, 240));
        assert_eq!(light.dimensions(), (240, 240));
        assert!(dark.pixels().any(|p| p.0[3] > 200), "radio must have opaque pixels");
        assert!(dark.pixels().any(|p| p.0[3] == 0), "canvas corners stay transparent");
        assert_ne!(dark.get_pixel(120, 145), light.get_pixel(120, 145), "themes must produce distinct colours");
    }
}
