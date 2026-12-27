//! Covers, ready to be drawn.
//!
//! A cover is read, resized and encoded on one thread of its own, at a lower
//! priority than the player's, and kept for the next time. The window only
//! ever draws what is ready.

use crate::cells::{self, CellPicture, Depth, Shapes};
use crate::scale;
use image::{DynamicImage, RgbImage, RgbaImage};
use ratatui::{buffer::Buffer, layout::{Rect, Size}, widgets::Widget};
use ratatui_image::{picker::{Picker, ProtocolType}, protocol::Protocol, Image, Resize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

/// How many bytes of covers are kept ready, about: a page of shelves holds dozens of them, and a cover's
/// weight depends on the size it is drawn at, so a count would be too much for large ones and too little for small.
const KEPT_BYTES: usize = 24 << 20;

/// The most wishes the thread takes up from one frame; the older ones are passed over.
const ASKED: usize = 64;

/// About what a made cover takes in memory: its pixels as 32 bits, and a margin for the encoding.
pub fn weight(wish: &Wish, cell: (u16, u16)) -> usize {
    // In 64 bits: a 32-bit build must not wrap on a large cell.
    let pixels = u64::from(wish.columns) * u64::from(cell.0.max(1)) * u64::from(wish.rows) * u64::from(cell.1.max(1));
    usize::try_from(pixels * 4 * 7 / 5).unwrap_or(usize::MAX)
}

#[derive(Clone)]
pub enum Kind {
    /// Real pixels, by one of the picture protocols.
    Pictures(Box<Picker>),
    Cells { shapes: Shapes, depth: Depth, cell: (u16, u16) },
    Off,
}

impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Kind::Pictures(_) => "Pictures",
            Kind::Cells { .. } => "Cells",
            Kind::Off => "Off",
        })
    }
}

impl Kind {
    /// A cell in pixels; what a cell usually is when the terminal does not say.
    pub fn cell(&self) -> (u16, u16) {
        match self {
            Kind::Pictures(picker) => (picker.font_size().width, picker.font_size().height),
            Kind::Cells { cell, .. } => *cell,
            Kind::Off => (10, 20),
        }
    }

    /// Whether what was drawn stays when the cells under it are redrawn as
    /// blanks: sixel and iTerm2 pictures lie over the text.
    pub fn lingers(&self) -> bool {
        matches!(self, Kind::Pictures(picker) if picker.protocol_type() != ProtocolType::Kitty)
    }

    /// Whether the picture is made of cells the terminal colours: kitty's pictures are text cells whose colour
    /// carries the picture's number, so with no colour (`NO_COLOR`) they show nothing at all.
    pub fn in_colour(&self) -> bool {
        matches!(self, Kind::Pictures(picker) if picker.protocol_type() == ProtocolType::Kitty)
    }

    /// Whether the picture may arrive after the cells it is shown in: kitty's
    /// protocol through tmux.
    pub fn overtaken(&self) -> bool {
        matches!(self, Kind::Pictures(picker) if picker.protocol_type() == ProtocolType::Kitty && picker.tmux_detected())
    }

    /// What tells the terminal to forget the pictures it was sent.
    pub fn farewell(&self) -> &'static str {
        match self {
            Kind::Pictures(picker) if picker.protocol_type() == ProtocolType::Kitty => {
                if picker.tmux_detected() { "\x1bPtmux;\x1b\x1b_Ga=d,d=A,q=2\x1b\x1b\\\x1b\\" } else { "\x1b_Ga=d,d=A,q=2\x1b\\" }
            }
            _ => "",
        }
    }
}

pub enum Picture {
    Protocol(Box<Protocol>),
    Cells(CellPicture),
}

impl Picture {
    pub fn size(&self) -> Size {
        match self {
            Picture::Protocol(protocol) => protocol.size(),
            Picture::Cells(cells) => Size::new(cells.columns, cells.rows),
        }
    }

    /// Draws it in the middle of `area`, and says where it went.
    pub fn draw(&self, area: Rect, buffer: &mut Buffer) -> Rect {
        self.draw_top(area, area.height, buffer)
    }

    /// The same, but only the upper `lines` of `area` are drawn; a picture whose kind lingers cannot be cut so.
    pub fn draw_top(&self, area: Rect, lines: u16, buffer: &mut Buffer) -> Rect {
        let size = self.size();
        let (width, height) = (size.width.min(area.width), size.height.min(area.height));
        let at = Rect::new(area.x + (area.width - width) / 2, area.y + (area.height - height) / 2, width, height);
        let at = at.intersection(Rect { height: lines.min(area.height), ..area });
        if at.is_empty() {
            return at;
        }
        match self {
            Picture::Protocol(protocol) => Image::new(protocol).allow_clipping(!matches!(**protocol, Protocol::Sixel(_) | Protocol::ITerm2(_))).render(at, buffer),
            Picture::Cells(cells) => cells.draw(at, buffer),
        }
        at
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Wish {
    pub path: String,
    pub columns: u16,
    pub rows: u16,
}

/// The largest box of a picture's shape in `room` pixels.
pub fn fitted(picture: (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let by = (f64::from(room.0) / f64::from(picture.0.max(1))).min(f64::from(room.1) / f64::from(picture.1.max(1)));
    let side = |v: u32, most: u32| ((f64::from(v) * by).round() as u32).clamp(1, most.max(1));
    (side(picture.0, room.0), side(picture.1, room.1))
}

/// A cover as pixels, from the facade at twice the size it is drawn at, so
/// that the facade's quick reduction and its JPEG are not what is seen.
fn read(path: &str, longest: u32) -> Option<RgbImage> {
    let small: PathBuf = chilpa_api::cover_derivative(Path::new(path), longest.saturating_mul(2))?;
    Some(image::ImageReader::open(small).ok()?.with_guessed_format().ok()?.decode().ok()?.into_rgb8())
}

pub fn make(kind: &Kind, wish: &Wish) -> Option<Picture> {
    let (cell_w, cell_h) = kind.cell();
    let (cell_w, cell_h) = (u32::from(cell_w.max(1)), u32::from(cell_h.max(1)));
    let room = (u32::from(wish.columns) * cell_w, u32::from(wish.rows) * cell_h);
    if room.0 == 0 || room.1 == 0 {
        return None;
    }
    match kind {
        Kind::Off => None,
        Kind::Pictures(picker) => {
            let art = read(&wish.path, room.0.max(room.1))?;
            pixels(picker, &art, room, (cell_w, cell_h)).map(|p| Picture::Protocol(Box::new(p)))
        }
        Kind::Cells { shapes, depth, .. } => {
            let art = read(&wish.path, 512)?;
            Some(Picture::Cells(in_cells(&art, room, (cell_w, cell_h), *shapes, *depth)))
        }
    }
}

/// The picture at the terminal's own pixels, on a canvas of whole cells: the
/// terminal never scales it, so its shape is right whatever the cell is.
fn pixels(picker: &Picker, art: &RgbImage, room: (u32, u32), cell: (u32, u32)) -> Option<Protocol> {
    let (width, height) = fitted(art.dimensions(), room);
    let drawn = scale::finished(&scale::resize(art, width, height));
    let size = Size::new(width.div_ceil(cell.0) as u16, height.div_ceil(cell.1) as u16);
    let canvas = (u32::from(size.width) * cell.0, u32::from(size.height) * cell.1);
    let image = if canvas == (width, height) {
        DynamicImage::ImageRgb8(drawn)
    } else {
        let mut on = RgbaImage::new(canvas.0, canvas.1);
        let at = ((canvas.0 - width) / 2, (canvas.1 - height) / 2);
        for (x, y, pixel) in drawn.enumerate_pixels() {
            on.put_pixel(at.0 + x, at.1 + y, image::Rgba([pixel[0], pixel[1], pixel[2], 255]));
        }
        DynamicImage::ImageRgba8(on)
    };
    picker.new_protocol(image, size, Resize::Fit(None)).ok()
}

fn in_cells(art: &RgbImage, room: (u32, u32), cell: (u32, u32), shapes: Shapes, depth: Depth) -> CellPicture {
    let (width, height) = fitted(art.dimensions(), room);
    // Characters cover whole cells: the nearest number of them each way.
    let near = |length: u32, unit: u32| ((f64::from(length) / f64::from(unit)).round() as u32).max(1);
    let (columns, rows) = (near(width, cell.0), near(height, cell.1));
    let (across, down) = shapes.grid();
    cells::picture(&scale::resize(art, columns * across, rows * down), shapes, depth)
}

enum Made {
    Done(Option<Picture>),
    /// Scrolled past before its turn came.
    Passed,
}

/// The thread that makes covers and what it made.
pub struct Gallery {
    kind: Kind,
    ask: Sender<Wish>,
    made: Receiver<(Wish, Made)>,
    ready: HashMap<Wish, Option<Picture>>,
    order: VecDeque<Wish>,
    /// About the bytes of what is in `ready`.
    held: usize,
    /// What was asked for in the last frame and is not made yet.
    waiting: Vec<Wish>,
    /// Counts the times every cover was sent anew; what else is sent once to the terminal follows it.
    pub generation: u64,
}

impl Gallery {
    pub fn new(kind: Kind) -> Gallery {
        let (ask, asked) = channel::<Wish>();
        let (made, taken) = channel();
        let with = kind.clone();
        std::thread::Builder::new()
            .name("chiltuipa-art".into())
            .spawn(move || {
                give_way();
                while let Ok(first) = asked.recv() {
                    // Scrolling asks for more covers than it stops at. Only
                    // those of the last frame are still on screen: all of them, up to a cap.
                    let mut wishes: VecDeque<Wish> = std::iter::once(first).chain(asked.try_iter()).collect();
                    while wishes.len() > ASKED {
                        if let Some(old) = wishes.pop_front() {
                            if made.send((old, Made::Passed)).is_err() { return; }
                        }
                    }
                    for wish in wishes {
                        let picture = Made::Done(make(&with, &wish));
                        // An unreadable cover is an answer too.
                        if made.send((wish, picture)).is_err() { return; }
                    }
                }
            })
            .expect("the art thread starts");
        Gallery { kind, ask, made: taken, ready: HashMap::new(), order: VecDeque::new(), held: 0, waiting: Vec::new(), generation: 0 }
    }

    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    /// The cover at `path` for that many cells: ready, or asked for.
    pub fn get(&mut self, path: &str, columns: u16, rows: u16) -> Option<&Picture> {
        if path.is_empty() || columns == 0 || rows == 0 || matches!(self.kind, Kind::Off) {
            return None;
        }
        let wish = Wish { path: path.to_string(), columns, rows };
        if !self.ready.contains_key(&wish) {
            if !self.waiting.contains(&wish) && self.ask.send(wish.clone()).is_ok() {
                self.waiting.push(wish);
            }
            return None;
        }
        self.order.retain(|w| *w != wish);
        self.order.push_back(wish.clone());
        self.ready.get(&wish)?.as_ref()
    }

    /// Takes what was made since; true if there is something new to draw.
    pub fn collect(&mut self) -> bool {
        let mut new = false;
        for (wish, picture) in self.made.try_iter() {
            self.waiting.retain(|w| *w != wish);
            // One passed over is asked for again if it is still wanted.
            new = true;
            if let Made::Done(picture) = picture {
                // A cover made twice (asked again after a renewal) is in the order once.
                self.order.retain(|w| *w != wish);
                self.order.push_back(wish.clone());
                self.held += weight(&wish, self.kind.cell());
                // A cover made twice (asked again after a renewal) is held once.
                if let Some(_before) = self.ready.insert(wish.clone(), picture) {
                    self.held = self.held.saturating_sub(weight(&wish, self.kind.cell()));
                }
            }
        }
        self.trim(KEPT_BYTES);
        new
    }

    /// Lets the least recently drawn covers go until about `limit` bytes are held; the newest always stays.
    fn trim(&mut self, limit: usize) {
        let cell = self.kind.cell();
        while self.held > limit && self.order.len() > 1 {
            let Some(old) = self.order.pop_front() else { break };
            if self.ready.remove(&old).is_some() {
                self.held = self.held.saturating_sub(weight(&old, cell));
            }
        }
    }

    /// How many covers are ready.
    pub fn ready(&self) -> usize {
        self.ready.len()
    }

    pub fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Every cover again: another cell size, or a cover the listener chose.
    pub fn renew(&mut self, kind: Kind) {
        let generation = self.generation + 1;
        *self = Gallery::new(kind);
        self.generation = generation;
    }
}

/// Lets the player and everything else go first.
fn give_way() {
    // SAFETY: on Linux this changes the calling thread alone.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS as _, 0, 15);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(gallery: &mut Gallery, wish: &Wish) {
        gallery.order.push_back(wish.clone());
        gallery.held += weight(wish, gallery.kind.cell());
        gallery.ready.insert(wish.clone(), None);
    }

    #[test]
    fn the_covers_kept_are_bounded_by_their_bytes_and_the_least_recent_go_first() {
        let wish = |n: usize, columns: u16, rows: u16| Wish { path: format!("/c/{n}"), columns, rows };
        // 16x8 cells of 10x20 pixels: 160x160 pixels, 102 KB each.
        assert_eq!(weight(&wish(0, 16, 8), (10, 20)), 160 * 160 * 4 * 7 / 5);
        let mut gallery = Gallery::new(Kind::Off);
        for n in 0..300 {
            held(&mut gallery, &wish(n, 16, 8));
        }
        gallery.trim(KEPT_BYTES);
        let one = weight(&wish(0, 16, 8), (10, 20));
        assert!(gallery.held <= KEPT_BYTES && gallery.held + one > KEPT_BYTES, "{} bytes held", gallery.held);
        assert_eq!(gallery.ready.len(), KEPT_BYTES / one, "about 230 small covers fit, not 32");
        assert!(gallery.ready.contains_key(&wish(299, 16, 8)) && !gallery.ready.contains_key(&wish(0, 16, 8)));
        // A page of 30 large tiles (20x10 cells) is well inside the bound.
        let mut page = Gallery::new(Kind::Off);
        for n in 0..30 {
            held(&mut page, &wish(n, 20, 10));
        }
        page.trim(KEPT_BYTES);
        assert_eq!(page.ready.len(), 30);
        // One cover heavier than the whole bound still stays: the newest is never dropped.
        let mut huge = Gallery::new(Kind::Off);
        held(&mut huge, &wish(1, 2000, 1000));
        huge.trim(KEPT_BYTES);
        assert_eq!(huge.ready.len(), 1);
    }

    #[test]
    fn a_picture_keeps_its_shape_in_any_cell() {
        assert_eq!(fitted((1400, 1400), (340, 340)), (340, 340));
        assert_eq!(fitted((1500, 1000), (300, 400)), (300, 200));
        assert_eq!(fitted((1000, 1500), (300, 300)), (200, 300));
        for cell in [(10, 20), (9, 19), (14, 29), (8, 16)] {
            let art = RgbImage::new(600, 600);
            let cells = in_cells(&art, (34 * cell.0, 17 * cell.1), cell, Shapes::Octants, Depth::True);
            let shape = f64::from(u32::from(cells.columns) * cell.0) / f64::from(u32::from(cells.rows) * cell.1);
            assert!((shape - 1.0).abs() < 0.04, "{cell:?}: {shape}");
        }
    }
}
