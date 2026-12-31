//! Draws the sign of a source (#244) in two cells: before a title, and before the artist under the cover and
//! in the line of what plays.

use super::theme::{self, Theme};
use crate::app::App;
use crate::cells::Depth;
use crate::source_sign::{Can, Origin};
use ratatui::{layout::Rect, style::{Color, Modifier, Style}, Frame};

/// The sign and a space.
pub(super) const WIDTH: usize = 3;

pub(super) fn can(app: &App) -> Can {
    let depth = app.terminal.colors;
    let theme = app.config.theme.shown(depth);
    Can { emoji: app.terminal.emoji(), cube: depth == Some(Depth::Indexed), contrast: if theme == Theme::HighContrast { 7.0 } else { 4.5 }, back: back(app) }
}

/// About what the page lies on: the theme's own, or a guess from what the terminal said.
fn back(app: &App) -> [u8; 3] {
    app.theme_palette(app.terminal.colors).map_or(if app.terminal.dark { [30, 30, 30] } else { [250, 250, 250] }, |p| p.back)
}

/// The sign of `from` in the two cells at `x`, `y`. On the chosen row a picture lies on
/// the row's colour, and one of a single colour is drawn in the row's ink. Where the row is drawn the other way
/// round and the terminal did not say its text colour, the picture stays on the page's background.
pub(super) fn draw(frame: &mut Frame, app: &mut App, from: &Origin, x: u16, y: u16, chosen: bool) {
    let at = Rect::new(x, y, 2, 1);
    if frame.area().intersection(at) != at { return; }
    let can = can(app);
    let sign = app.signs.of(from, can);
    let (theme, depth) = (app.config.theme, app.terminal.colors);
    let shown = theme.shown(depth);
    let style = match (sign.badge, depth) {
        // Without colours a badge is letters the other way round.
        (Some(_), _) if shown == Theme::None => Style::new().add_modifier(Modifier::BOLD | Modifier::REVERSED),
        (Some((ink, back)), Some(depth)) => Style::new().fg(theme::color(ink, depth)).bg(theme::color(back, depth)).add_modifier(Modifier::BOLD),
        _ => Style::new(),
    };
    let active = app.theme_palette(depth);
    let base = theme::base_with_palette(theme, depth, app.theme_palette(depth)).unwrap_or_default();
    let row = if !chosen { None } else if let Some(p) = active { Some(p.row) } else { app.terminal.text };
    let buffer = frame.buffer_mut();
    if sign.badge.is_some() {
        for x in at.left()..at.right() { buffer[(x, y)].reset(); }
    }
    buffer.set_stringn(x, y, &sign.text, 2, style);
    let kind = app.gallery.kind().clone();
    let lies_on = row.unwrap_or(can.back);
    let need = if shown == Theme::HighContrast { 4.5 } else { 3.0 };
    let ink = sign.colour.map_or_else(|| ink(lies_on), |colour| crate::source_sign::against(colour, lies_on, need));
    if app.icons.draw(&kind, &sign.picture, ink, lies_on, at, buffer) {
        for x in at.left()..at.right() {
            let cell = &mut buffer[(x, y)];
            cell.modifier = Modifier::empty();
            cell.bg = row.map_or(base.bg.unwrap_or(Color::Reset), |[r, g, b]| Color::Rgb(r, g, b));
        }
    }
}

/// What a picture of one colour is drawn in: near the text's own, by what it lies on. The name of the theme does not say
/// it: a theme of Chilpa or of a file can be light.
fn ink(lies_on: [u8; 3]) -> [u8; 3] {
    if theme::luminance(lies_on) > 0.18 { [20, 20, 20] } else { [235, 235, 235] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_one_colour_stands_out_from_every_background() {
        for grey in 0..=255u8 {
            let back = [grey; 3];
            assert!(theme::contrast(ink(back), back) >= 3.0, "on {back:?}: {}", theme::contrast(ink(back), back));
        }
        for entry in chilpa_api::theme::choice::entries().iter() {
            let palette = theme::from_chilpa(&chilpa_api::theme::choice::resolve(&entry.slug, false, None), Some(Depth::True));
            for back in [palette.back, palette.row] {
                assert!(theme::contrast(ink(back), back) >= 3.0, "{} on {back:?}", entry.slug);
            }
        }
    }
}
