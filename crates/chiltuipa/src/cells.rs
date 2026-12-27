//! A picture out of characters, for a terminal that takes no pictures.
//!
//! A cell has two colors and a shape. The shapes are the block characters
//! that cut a cell in 2x4 (octants), 2x2 (quadrants) or 1x2 (half blocks);
//! for each cell every way of splitting its pixels in two is tried and the
//! closest one is kept.

use crate::scale::{encoded, to_srgb, Linear};
use ratatui::{buffer::Buffer, layout::Rect, style::Color, symbols::pixel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shapes {
    /// Unicode 16's octants: needs a terminal that draws them itself.
    Octants,
    Quadrants,
    Halves,
}

impl Shapes {
    /// How many pixels a cell holds, across and down.
    pub fn grid(self) -> (u32, u32) {
        match self {
            Shapes::Octants => (2, 4),
            Shapes::Quadrants => (2, 2),
            Shapes::Halves => (1, 2),
        }
    }

    fn sign(self, mask: usize) -> char {
        match self {
            Shapes::Octants => pixel::OCTANTS[mask],
            Shapes::Quadrants => pixel::QUADRANTS[mask],
            Shapes::Halves => [' ', '▀', '▄', '█'][mask],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Depth {
    True,
    /// xterm's 256 colors: the error is spread to the cells around.
    Indexed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub sign: char,
    pub front: Color,
    pub back: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CellPicture {
    pub columns: u16,
    pub rows: u16,
    pub cells: Vec<Cell>,
}

impl CellPicture {
    pub fn draw(&self, area: Rect, buffer: &mut Buffer) {
        for y in 0..self.rows.min(area.height) {
            for x in 0..self.columns.min(area.width) {
                let cell = self.cells[usize::from(y) * usize::from(self.columns) + usize::from(x)];
                buffer[(area.x + x, area.y + y)].set_char(cell.sign).set_fg(cell.front).set_bg(cell.back);
            }
        }
    }
}

type Light = [f32; 3];

fn add(a: Light, b: Light) -> Light {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn times(a: Light, by: f32) -> Light {
    a.map(|v| v * by)
}

fn squared(a: Light) -> f32 {
    a.iter().map(|v| v * v).sum()
}

/// The split of `pixels` in two that loses least, as a mask of the front
/// ones. Distances are measured as sRGB keeps the values, which is nearer to
/// how the difference looks than light is.
fn split(pixels: &[Light]) -> usize {
    let seen: Vec<Light> = pixels.iter().map(|p| p.map(encoded)).collect();
    let count = seen.len();
    let whole = seen.iter().fold([0.0; 3], |sum, p| add(sum, *p));
    // What is lost is the same total less what the two means explain, so the
    // best split is the one whose means explain most.
    let flat = squared(whole) / count as f32;
    let mut sums = [[0.0f32; 3]; 256];
    let (mut best, mut most) = (0, flat + 1e-4);
    // The last pixel is always behind: a mask and its complement are one split.
    for mask in 1..1usize << (count - 1) {
        let low = mask.trailing_zeros() as usize;
        sums[mask] = add(sums[mask & (mask - 1)], seen[low]);
        let front = mask.count_ones() as f32;
        let behind = add(whole, times(sums[mask], -1.0));
        let explained = squared(sums[mask]) / front + squared(behind) / (count as f32 - front);
        if explained > most {
            (best, most) = (mask, explained);
        }
    }
    best
}

fn mean(pixels: &[Light], mask: usize, front: bool) -> Option<Light> {
    let chosen: Vec<Light> = pixels.iter().enumerate().filter(|(i, _)| (mask >> i & 1 == 1) == front).map(|(_, p)| *p).collect();
    (!chosen.is_empty()).then(|| times(chosen.iter().fold([0.0; 3], |sum, p| add(sum, *p)), 1.0 / chosen.len() as f32))
}

/// xterm's color cube and greys, from 16 up. The first sixteen are the
/// listener's own colors and nobody knows what they look like.
fn indexed(index: u8) -> [u8; 3] {
    if index >= 232 {
        return [8 + 10 * (index - 232); 3];
    }
    let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
    let i = index - 16;
    [level(i / 36), level(i / 6 % 6), level(i % 6)]
}

fn nearest(color: Light) -> (u8, Light) {
    let wanted = color.map(encoded);
    let away = |index: u8| squared(add(indexed(index).map(|v| f32::from(v) / 255.0), times(wanted, -1.0)));
    let index = (16..=255u8).min_by(|a, b| away(*a).total_cmp(&away(*b))).unwrap_or(16);
    (index, indexed(index).map(crate::scale::to_linear))
}

/// `picture`, already at the pixels the cells hold, as cells.
pub fn picture(picture: &Linear, shapes: Shapes, depth: Depth) -> CellPicture {
    let (across, down) = shapes.grid();
    let (columns, rows) = (picture.width() / across, picture.height() / down);
    let mut cells = Vec::with_capacity((columns * rows) as usize);
    // The error of each cell of this row and the next, for 256 colors. In
    // light, so that what the eye blends is right.
    let mut here = vec![[0.0f32; 3]; columns as usize + 2];
    let mut below = here.clone();
    for y in 0..rows {
        for x in 0..columns {
            let error = here[x as usize + 1];
            let pixels: Vec<Light> = (0..across * down)
                .map(|i| add(picture.get_pixel(x * across + i % across, y * down + i / across).0, error).map(|v| v.clamp(0.0, 1.0)))
                .collect();
            let mask = split(&pixels);
            let back = mean(&pixels, mask, false).unwrap_or_default();
            let front = mean(&pixels, mask, true).unwrap_or(back);
            let (front, back) = match depth {
                Depth::True => {
                    let [r, g, b] = front.map(to_srgb);
                    let [r2, g2, b2] = back.map(to_srgb);
                    (Color::Rgb(r, g, b), Color::Rgb(r2, g2, b2))
                }
                Depth::Indexed => {
                    let share = mask.count_ones() as f32 / pixels.len() as f32;
                    let ((fi, f), (bi, b)) = (nearest(front), nearest(back));
                    let lost = add(times(add(front, times(f, -1.0)), share), times(add(back, times(b, -1.0)), 1.0 - share));
                    let at = x as usize + 1;
                    here[at + 1] = add(here[at + 1], times(lost, 7.0 / 16.0));
                    below[at - 1] = add(below[at - 1], times(lost, 3.0 / 16.0));
                    below[at] = add(below[at], times(lost, 5.0 / 16.0));
                    below[at + 1] = add(below[at + 1], times(lost, 1.0 / 16.0));
                    (Color::Indexed(fi), Color::Indexed(bi))
                }
            };
            cells.push(Cell { sign: shapes.sign(mask), front, back });
        }
        here = std::mem::replace(&mut below, vec![[0.0; 3]; columns as usize + 2]);
    }
    CellPicture { columns: columns as u16, rows: rows as u16, cells }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale;
    use image::{Rgb, RgbImage};

    /// The cells as the pixels they stand for.
    fn drawn(cells: &CellPicture, shapes: Shapes) -> RgbImage {
        let (across, down) = shapes.grid();
        RgbImage::from_fn(u32::from(cells.columns) * across, u32::from(cells.rows) * down, |x, y| {
            let cell = cells.cells[(y / down * u32::from(cells.columns) + x / across) as usize];
            let bit = y % down * across + x % across;
            let mask = (0..1usize << (across * down)).find(|m| shapes.sign(*m) == cell.sign).unwrap();
            let color = if mask >> bit & 1 == 1 { cell.front } else { cell.back };
            Rgb(match color {
                Color::Rgb(r, g, b) => [r, g, b],
                Color::Indexed(i) => indexed(i),
                _ => unreachable!(),
            })
        })
    }

    #[test]
    fn a_cell_of_two_colors_is_drawn_exactly() {
        for shapes in [Shapes::Octants, Shapes::Quadrants, Shapes::Halves] {
            let (across, down) = shapes.grid();
            for mask in 0..1u32 << (across * down) {
                let art = RgbImage::from_fn(across, down, |x, y| if mask >> (y * across + x) & 1 == 1 { Rgb([250, 30, 90]) } else { Rgb([10, 200, 60]) });
                let cells = picture(&scale::resize(&art, across, down), shapes, Depth::True);
                assert_eq!(drawn(&cells, shapes), art, "{shapes:?} {mask:b}");
            }
        }
    }

    #[test]
    fn in_256_colors_the_light_of_a_flat_field_is_kept() {
        let art = RgbImage::from_pixel(80, 160, Rgb([118, 74, 161]));
        let cells = picture(&scale::resize(&art, 80, 160), Shapes::Octants, Depth::Indexed);
        let out = drawn(&cells, Shapes::Octants);
        for channel in 0..3 {
            let light = out.pixels().map(|p| scale::to_linear(p.0[channel])).sum::<f32>() / (80.0 * 160.0);
            let (got, wanted) = (scale::to_srgb(light), art.get_pixel(0, 0).0[channel]);
            assert!(got.abs_diff(wanted) <= 4, "channel {channel}: {got} for {wanted}");
        }
    }
}
