//! The sign in front of a search row that says where it comes from (#244): the service's own icon in a
//! terminal that draws pictures, otherwise the sign `source_sign` chose. Icons come from plugins and are untrusted
//! input: a file is read only up to a size, drawn only up to a number of pixels, and anything broken
//! gives no icon, and the sign under it stays.
//!
//! Invariants: an icon is made once for a cell size and colour and sent to the terminal once (the same
//! picture is placed in every row that has it); no text, raster image or file is read from inside an svg.

use crate::art::Kind;
use image::{DynamicImage, RgbaImage};
use ratatui::{buffer::Buffer, layout::{Rect, Size}, widgets::Widget};
use ratatui_image::{picker::ProtocolType, protocol::Protocol, Image, Resize};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use std::path::PathBuf;

use crate::shield::{Held, PLACEHOLDER};

/// Most bytes of an icon file that are read.
pub const MOST_BYTES: u64 = 256 * 1024;
/// Most pixels along a side of a png that are decoded, and of an svg's own size.
pub const MOST_SIDE: u32 = 4096;

/// Our own plain sign of the library: a house, drawn here, nobody's logo.
const HOUSE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 3 2 12h3v9h5v-6h4v6h5v-9h3z" fill="#000"/></svg>"##;

const RECEIVER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill-rule="evenodd"><path d="M6 7 18 2l.7 1.7L11 7h11v14H2V7zM7.5 10.500a3.500 3.500 0 1 0 .01 0zM14 11v2h6v-2zM14 15v2h6v-2z"/></svg>"##;
const HEADPHONES: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 3a10 10 0 0 0-10 10v6a2 2 0 0 0 2 2h3v-8H4.500a7.500 7.500 0 0 1 15 0H17v8h3a2 2 0 0 0 2-2v-6A10 10 0 0 0 12 3z"/></svg>"##;

/// What one icon is made from.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    from: String,
    cell: (u16, u16),
    colour: [u8; 3],
    /// What it lies on: a picture with colours of its own that would vanish there gets a plate.
    back: [u8; 3],
}

/// One made icon: the picture and what the terminal is sent once for it.
struct Made {
    protocol: Protocol,
    transmit: String,
}

#[derive(Default)]
pub struct Icons {
    made: HashMap<Key, Option<Made>>,
    /// Which icons the terminal has been sent since it last forgot its pictures.
    sent: HashSet<Key>,
    /// Where each icon stands in the frame being drawn.
    used: Vec<(Key, Rect)>,
    area: Rect,
    generation: u64,
    /// How many pictures were made (each is sent to the terminal once), and the time the last one took.
    pub uploads: usize,
    pub last_make: Duration,
}

/// The library's sign as an address `Icons::get` understands.
pub const LIBRARY: &str = "library:house";
/// Our own signs of what everybody knows, for a source that has no picture.
pub const RADIO: &str = "library:radio";
pub const PODCASTS: &str = "library:podcasts";

thread_local! {
    static MAKING: Cell<bool> = const { Cell::new(false) };
}

/// Whether this thread is inside the making of an icon, where a panic is caught and is no reason to
/// restore the terminal (the program's panic hook asks).
pub fn making() -> bool {
    MAKING.with(Cell::get)
}

/// Runs `f`; a panic inside it gives None, silently.
pub fn guarded<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    MAKING.with(|m| m.set(true));
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok().flatten();
    MAKING.with(|m| m.set(false));
    out
}

impl Icons {
    /// Whether this terminal can show an icon in two cells: kitty's protocol (through tmux too).
    pub fn can(kind: &Kind) -> bool {
        matches!(kind, Kind::Pictures(picker) if picker.protocol_type() == ProtocolType::Kitty)
    }

    /// The terminal forgot its pictures (a clear, a new theme, a resize): every icon is made and sent anew.
    pub fn forget(&mut self) {
        self.made.clear();
        self.sent.clear();
    }

    /// Before a frame: a different size of the screen or a cover that is sent anew means the same for icons.
    pub fn begin(&mut self, area: Rect, generation: u64) {
        if area != self.area || generation != self.generation {
            self.forget();
        }
        self.area = area;
        self.generation = generation;
        self.used.clear();
    }

    /// After a frame, overlays and all: each icon not yet sent travels in the first of its cells that is
    /// still on screen. An icon covered by a menu waits, and goes with the frame that shows it.
    pub fn finish(&mut self, buffer: &Buffer, held: &mut Held) {
        for (key, at) in std::mem::take(&mut self.used) {
            if self.sent.contains(&key) { continue; }
            let Some(Some(made)) = self.made.get(&key) else { continue };
            if !buffer[(at.x, at.y)].symbol().starts_with(PLACEHOLDER) { continue; }
            held.add(at.x, at.y, made.transmit.clone());
            self.sent.insert(key);
        }
    }

    /// Draws the icon at `url` in the two cells at `at`; false where there is none (the letters go there).
    /// `colour` is what a one-colour icon is drawn in.
    pub fn draw(&mut self, kind: &Kind, url: &str, colour: [u8; 3], back: [u8; 3], at: Rect, buffer: &mut Buffer) -> bool {
        if url.is_empty() || !Self::can(kind) {
            return false;
        }
        let key = Key { from: url.to_string(), cell: kind.cell(), colour, back };
        if !self.made.contains_key(&key) {
            let started = Instant::now();
            let made = guarded(|| make(kind, &key));
            self.last_make = started.elapsed();
            self.uploads += usize::from(made.is_some());
            self.made.insert(key.clone(), made);
        }
        match self.made.get(&key) {
            Some(Some(made)) => {
                Image::new(&made.protocol).render(Rect::new(at.x, at.y, 2, 1), buffer);
                self.used.push((key, Rect::new(at.x, at.y, 2, 1)));
                true
            }
            _ => false,
        }
    }
}

fn make(kind: &Kind, key: &Key) -> Option<Made> {
    let Kind::Pictures(picker) = kind else { return None };
    let (cw, ch) = (u32::from(key.cell.0.max(1)), u32::from(key.cell.1.max(1)));
    let canvas = (2 * cw, ch);
    let (bytes, svg, mono) = match key.from.as_str() {
        LIBRARY => (HOUSE.as_bytes().to_vec(), true, true),
        RADIO => (RECEIVER.as_bytes().to_vec(), true, true),
        PODCASTS => (HEADPHONES.as_bytes().to_vec(), true, true),
        address => read(address)?,
    };
    // The icon is square in the middle of the two cells, a pixel of air above and below.
    let side = canvas.0.min(canvas.1.saturating_sub(2)).max(4);
    let mut icon = if svg { from_svg(&bytes, side)? } else { from_png(&bytes, side)? };
    let mono = mono || one_colour(&icon);
    if mono {
        for p in icon.pixels_mut() {
            p.0 = [key.colour[0], key.colour[1], key.colour[2], p.0[3]];
        }
    }
    let mut on = RgbaImage::new(canvas.0, canvas.1);
    // A dark picture on a dark background (or a light one on a light background) gets a backing of the
    // opposite shade; its own colours stay as they are.
    if !mono && lacks_contrast(&icon, key.back) {
        let shade = if dark(key.back) { 240 } else { 20 };
        let (w, h) = (icon.width() + 2, icon.height() + 2);
        let (x0, y0) = (((canvas.0 - icon.width()) / 2).saturating_sub(1), ((canvas.1 - icon.height()) / 2).saturating_sub(1));
        for y in 0..h {
            for x in 0..w {
                if x0 + x < canvas.0 && y0 + y < canvas.1 { on.put_pixel(x0 + x, y0 + y, image::Rgba([shade, shade, shade, 235])); }
            }
        }
    }
    image::imageops::overlay(&mut on, &icon, i64::from((canvas.0 - icon.width()) / 2), i64::from((canvas.1 - icon.height()) / 2));
    let protocol = picker.new_protocol(DynamicImage::ImageRgba8(on), Size::new(2, 1), Resize::Fit(None)).ok()?;
    // The sequence that sends the picture is in the first cell it is drawn in; take it out of there.
    let mut scratch = Buffer::empty(Rect::new(0, 0, 2, 1));
    Image::new(&protocol).render(Rect::new(0, 0, 2, 1), &mut scratch);
    let first = scratch[(0, 0)].symbol().to_string();
    let transmit = first.split(PLACEHOLDER).next().unwrap_or_default().to_string();
    Some(Made { protocol, transmit })
}

/// Whether the opaque part of `icon` is as dark as a dark background  or as light as a light one.
fn lacks_contrast(icon: &RgbaImage, back: [u8; 3]) -> bool {
    let (mut sum, mut weight) = (0f64, 0f64);
    for p in icon.pixels() {
        let a = f64::from(p.0[3]) / 255.0;
        sum += a * (0.2126 * f64::from(p.0[0]) + 0.7152 * f64::from(p.0[1]) + 0.0722 * f64::from(p.0[2]));
        weight += a;
    }
    if weight < 1.0 { return false; }
    let luma = sum / weight;
    if dark(back) { luma < 70.0 } else { luma > 185.0 }
}

fn dark(back: [u8; 3]) -> bool {
    crate::ui::theme::luminance(back) < 0.18
}

/// Whether what is drawn is a shape in one grey, whatever the file says: such a picture has no colour of its own.
fn one_colour(icon: &RgbaImage) -> bool {
    let (mut least, mut most) = (255u8, 0u8);
    for p in icon.pixels().filter(|p| p.0[3] > 200) {
        let [r, g, b, _] = p.0;
        if r.max(g).max(b) - r.min(g).min(b) > 24 { return false; }
        (least, most) = (least.min(g), most.max(g));
    }
    most >= least && most - least < 64
}

/// The file of an icon address: its bytes, whether it is an svg, whether it is to be drawn in one colour.
fn read(address: &str) -> Option<(Vec<u8>, bool, bool)> {
    let url = url::Url::parse(address).ok().filter(|u| u.scheme() == "file")?;
    let path: PathBuf = url.to_file_path().ok()?;
    let svg = match path.extension()?.to_str()? {
        "svg" => true,
        "png" => false,
        _ => return None,
    };
    let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file() && m.len() <= MOST_BYTES)?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(&path).ok()?, MOST_BYTES), &mut bytes).ok()?;
    let mono = url.query_pairs().any(|(k, v)| k == "monochrome" && v == "1");
    Some((bytes, svg, mono))
}

fn from_png(bytes: &[u8], side: u32) -> Option<RgbaImage> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MOST_SIDE);
    limits.max_image_height = Some(MOST_SIDE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let png = reader.decode().ok()?.into_rgba8();
    let (w, h) = crate::art::fitted(png.dimensions(), (side, side));
    Some(image::imageops::resize(&png, w, h, image::imageops::FilterType::Lanczos3))
}

fn from_svg(bytes: &[u8], side: u32) -> Option<RgbaImage> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options::default();
    // Nothing is fetched from inside an icon: no file, no data picture.
    let resolvers = usvg::Resolvers { image_href: usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _, _| None), resolve_string: Box::new(|_, _, _| None) } };
    let tree = usvg::Tree::from_data(bytes, &options, &resolvers).ok()?;
    let size = tree.size();
    if !(size.width() > 0.0 && size.height() > 0.0) || size.width() > MOST_SIDE as f32 || size.height() > MOST_SIDE as f32 {
        return None;
    }
    // Where the picture is drawn at its own size and shape.
    let scale = (side as f32 / size.width()).min(side as f32 / size.height());
    let (w, h) = (((size.width() * scale).round() as u32).clamp(1, side), ((size.height() * scale).round() as u32).clamp(1, side));
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height()), &mut pixmap.as_mut());
    // tiny-skia keeps colours premultiplied.
    let mut out = RgbaImage::new(w, h);
    for (to, from) in out.pixels_mut().zip(pixmap.pixels()) {
        let c = from.demultiply();
        to.0 = [c.red(), c.green(), c.blue(), c.alpha()];
    }
    Some(out)
}

/// The colour a picture is known by: the mean of its coloured pixels. None for a grey one, for one drawn in
/// the ink of the page, and for whatever `read` and the decoders refuse.
pub fn tone(address: &str) -> Option<[u8; 3]> {
    if address.is_empty() { return None; }
    guarded(|| {
        let (bytes, svg, mono) = read(address)?;
        if mono { return None; }
        let icon = if svg { from_svg(&bytes, 24)? } else { from_png(&bytes, 24)? };
        let (mut sum, mut weight) = ([0f64; 3], 0f64);
        for p in icon.pixels() {
            let [r, g, b, a] = p.0;
            let colourful = f64::from(r.max(g).max(b) - r.min(g).min(b)) / 255.0;
            let part = if colourful < 0.15 { 0.0 } else { colourful * colourful * f64::from(a) / 255.0 };
            for (to, v) in sum.iter_mut().zip([r, g, b]) { *to += part * f64::from(v); }
            weight += part;
        }
        (weight > 1.0).then(|| sum.map(|v| (v / weight).round() as u8))
    })
}
