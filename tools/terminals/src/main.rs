//! termcheck: reads what a program sent to a terminal (the byte log of a pty proxy) and a picture of the
//! terminal's window, and says whether the covers are really on the screen, how many pictures were sent and how
//! often the screen was cleared, and whether the terminal was left clean.
//!
//!   termcheck check --log F --cols C --rows R --cell WxH [--from A] [--to B] [--png P] [--origin X,Y]
//!                   [--min-tiles N] [--max-tiles N] [--max-clears N] [--blocks] [--count]
//!   termcheck text  --log F --cols C --rows R --cell WxH [--to B]   (the screen as text)
//!   termcheck clean --log F --cols C --rows R --cell WxH            (modes left on at the end)
//!
//! Prints `key=value` lines; "FAIL ..." lines and exit status 1 when a check fails.

use std::collections::{BTreeMap, BTreeSet};
use unicode_width::UnicodeWidthChar;

/// The colours of the covers the example `terminal_library` writes. Keep in step with it.
const COVERS: [[u8; 3]; 8] = [[18, 170, 88], [200, 64, 196], [238, 152, 12], [28, 118, 228], [124, 200, 22], [232, 38, 118], [120, 70, 190], [150, 90, 40]];
const TOLERANCE: i32 = 24;
const PLACEHOLDER: char = '\u{10EEEE}';
const BLOCKS: &str = "▀▄█▌▐▘▝▖▗▚▞▙▛▜▟▔▁";

#[derive(Clone, Copy, Default)]
struct Cell {
    ch: char,
    pic: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

struct Screen {
    cols: i32,
    rows: i32,
    cell: (i32, i32),
    grid: Vec<Cell>,
    x: i32,
    y: i32,
    next_pic: u32,
    pic_hash: BTreeMap<u32, u64>,
    kitty_id_hash: BTreeMap<u32, u64>,
    kitty_chunking: bool,
    sent: BTreeMap<&'static str, usize>,
    clears: usize,
    modes: BTreeMap<String, bool>,
    kbd: i32,
    /// byte offset the counters were reset at (the start of the step)
    offset: usize,
    from: usize,
    sent_in: usize,
    clears_in: usize,
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Screen {
    fn new(cols: i32, rows: i32, cell: (i32, i32)) -> Screen {
        Screen { cols, rows, cell, grid: vec![Cell { ch: ' ', pic: 0 }; (cols * rows) as usize], x: 0, y: 0, next_pic: 1, pic_hash: BTreeMap::new(), kitty_id_hash: BTreeMap::new(), kitty_chunking: false, sent: BTreeMap::new(), clears: 0, modes: BTreeMap::new(), kbd: 0, offset: 0, from: 0, sent_in: 0, clears_in: 0 }
    }
    fn at(&mut self, x: i32, y: i32) -> Option<&mut Cell> {
        (x >= 0 && y >= 0 && x < self.cols && y < self.rows).then(|| &mut self.grid[(y * self.cols + x) as usize])
    }
    fn sent_one(&mut self, kind: &'static str) {
        if std::env::var_os("TERMCHECK_TRACE").is_some() && self.offset >= self.from { eprintln!("picture {kind} at byte {} cursor {},{}", self.offset, self.x, self.y); }
        *self.sent.entry(kind).or_default() += 1;
        if self.offset >= self.from {
            self.sent_in += 1;
        }
    }
    fn clear_all(&mut self) {
        self.grid.iter_mut().for_each(|c| *c = Cell { ch: ' ', pic: 0 });
        self.clears += 1;
        if self.offset >= self.from {
            self.clears_in += 1;
        }
    }
    fn picture(&mut self, w: i32, h: i32, hash: u64) {
        let id = self.next_pic;
        self.next_pic += 1;
        self.pic_hash.insert(id, hash);
        let (x0, y0) = (self.x, self.y);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                if let Some(c) = self.at(x, y) {
                    c.pic = id;
                }
            }
        }
    }

    fn resize(&mut self, cols: i32, rows: i32) {
        (self.cols, self.rows) = (cols, rows);
        self.grid = vec![Cell { ch: ' ', pic: 0 }; (cols * rows) as usize];
        (self.x, self.y) = (0, 0);
    }

    fn feed(&mut self, b: &[u8], base: usize) {
        let mut i = 0;
        while i < b.len() {
            self.offset = base + i;
            match b[i] {
                0x1b if i + 1 < b.len() => i += self.escape(&b[i..], base + i),
                b'\r' => (self.x, i) = (0, i + 1),
                b'\n' => (self.y, i) = ((self.y + 1).min(self.rows - 1), i + 1),
                0x08 => (self.x, i) = ((self.x - 1).max(0), i + 1),
                0x00..=0x1f | 0x7f => i += 1,
                _ => {
                    let len = match b[i] { 0..=0x7f => 1, 0xc0..=0xdf => 2, 0xe0..=0xef => 3, _ => 4 }.min(b.len() - i);
                    let ch = std::str::from_utf8(&b[i..i + len]).ok().and_then(|s| s.chars().next()).unwrap_or('\u{fffd}');
                    i += len;
                    let w = ch.width().unwrap_or(0) as i32;
                    let w = if ch == PLACEHOLDER { 1 } else { w };
                    if w > 0 {
                        let (x, y) = (self.x, self.y);
                        if let Some(c) = self.at(x, y) {
                            *c = Cell { ch, pic: 0 };
                        }
                        if w == 2 {
                            if let Some(c) = self.at(x + 1, y) {
                                *c = Cell { ch: ' ', pic: 0 };
                            }
                        }
                        self.x += w;
                    }
                }
            }
        }
    }

    /// One escape sequence at the start of `b`; returns its length.
    fn escape(&mut self, b: &[u8], at: usize) -> usize {
        let find_end = |from: usize| -> (usize, usize) {
            // end of the string: ESC \ or BEL; returns (index of the end, its length)
            let mut j = from;
            while j < b.len() {
                if b[j] == 0x07 { return (j, 1); }
                if b[j] == 0x1b && j + 1 < b.len() && b[j + 1] == b'\\' { return (j, 2); }
                j += 1;
            }
            (b.len(), 0)
        };
        match b[1] {
            b'[' => {
                let mut j = 2;
                while j < b.len() && !(0x40..=0x7e).contains(&b[j]) { j += 1; }
                if j >= b.len() { return b.len(); }
                let params = String::from_utf8_lossy(&b[2..j]).to_string();
                self.csi(&params, b[j] as char);
                j + 1
            }
            b']' => {
                let (end, n) = find_end(2);
                if b[2..end].starts_with(b"1337;File=") {
                    let head = String::from_utf8_lossy(&b[12..end.min(b.len())].iter().copied().take_while(|c| *c != b':').collect::<Vec<u8>>()).to_string();
                    let get = |k: &str| head.split(';').find_map(|p| p.strip_prefix(k)).and_then(|v| v.trim_end_matches("px").parse::<i32>().ok());
                    self.sent_one("iterm");
                    let (w, h) = (get("width=").unwrap_or(1), get("height=").unwrap_or(1));
                    let payload = b[2..end].splitn(2, |c| *c == b':').nth(1).unwrap_or(&[]);
                    self.picture(w, h, fnv1a(payload));
                }
                end + n
            }
            b'P' => {
                let (end, n) = find_end(2);
                let body = &b[2..end];
                if let Some(inner) = body.strip_prefix(b"tmux;") {
                    let mut plain = Vec::new();
                    let mut k = 0;
                    while k < inner.len() { plain.push(inner[k]); k += if inner[k] == 0x1b && inner.get(k + 1) == Some(&0x1b) { 2 } else { 1 }; }
                    self.feed(&plain, at);
                } else if let Some(q) = body.iter().position(|c| *c == b'q') {
                    if body[..q].iter().all(|c| c.is_ascii_digit() || *c == b';') {
                        self.sent_one("sixel");
                        let hash = fnv1a(&body[q + 1..]);
                        let data = String::from_utf8_lossy(&body[q + 1..body.len().min(q + 80)]).to_string();
                        if let Some(r) = data.strip_prefix('"') {
                            let v: Vec<i32> = r.split(|c: char| !c.is_ascii_digit() && c != ';').next().unwrap_or("").split(';').filter_map(|p| p.parse().ok()).collect();
                            if v.len() == 4 {
                                let (cw, ch) = self.cell;
                                self.picture((v[2] + cw - 1) / cw, (v[3] + ch - 1) / ch, hash);
                            }
                        }
                    }
                }
                end + n
            }
            b'_' => {
                let (end, n) = find_end(2);
                if b.get(2) == Some(&b'G') {
                    let text = String::from_utf8_lossy(&b[3..end.min(b.len())]).to_string();
                    let (head, payload) = text.split_once(';').unwrap_or((&text, ""));
                    let keys: BTreeMap<&str, &str> = head.split(',').filter_map(|p| p.split_once('=')).collect();
                    let action = keys.get("a").copied().unwrap_or("t");
                    let more = keys.get("m") == Some(&"1");
                    let continuation = self.kitty_chunking;
                    self.kitty_chunking = more;
                    let img_id = keys.get("i").and_then(|v| v.parse::<u32>().ok());
                    if !continuation && matches!(action, "t" | "T") {
                        self.sent_one("kitty");
                        if let Some(id) = img_id {
                            self.kitty_id_hash.insert(id, fnv1a(payload.as_bytes()));
                        }
                    }
                    if !continuation && matches!(action, "T" | "p") && !keys.contains_key("U") {
                        if let (Some(c), Some(r)) = (keys.get("c").and_then(|v| v.parse().ok()), keys.get("r").and_then(|v| v.parse().ok())) {
                            let hash = img_id.and_then(|id| self.kitty_id_hash.get(&id).copied()).unwrap_or_else(|| fnv1a(payload.as_bytes()));
                            self.picture(c, r, hash);
                        }
                    }
                }
                end + n
            }
            _ => 2,
        }
    }

    fn csi(&mut self, params: &str, fin: char) {
        let private = params.starts_with(|c: char| "?><=!".contains(c));
        let nums: Vec<i32> = params.trim_start_matches(|c: char| "?><=!".contains(c)).split(';').map(|p| p.parse().unwrap_or(0)).collect();
        let n = |k: usize, d: i32| nums.get(k).copied().filter(|v| *v != 0).unwrap_or(d);
        match fin {
            'H' | 'f' if !private => (self.y, self.x) = ((n(0, 1) - 1).clamp(0, self.rows - 1), (n(1, 1) - 1).clamp(0, self.cols - 1)),
            'A' => self.y = (self.y - n(0, 1)).max(0),
            'B' => self.y = (self.y + n(0, 1)).min(self.rows - 1),
            'C' => self.x = (self.x + n(0, 1)).min(self.cols - 1),
            'D' => self.x = (self.x - n(0, 1)).max(0),
            'G' => self.x = (n(0, 1) - 1).clamp(0, self.cols - 1),
            'd' => self.y = (n(0, 1) - 1).clamp(0, self.rows - 1),
            'J' if !private => match nums[0] {
                2 | 3 => { self.clear_all(); }
                0 => {
                    let (x, y) = (self.x, self.y);
                    for k in 0..self.cols * self.rows { if k >= y * self.cols + x { self.grid[k as usize] = Cell { ch: ' ', pic: 0 }; } }
                    if (x, y) == (0, 0) { self.clears += 1; if self.offset >= self.from { self.clears_in += 1; } }
                }
                _ => {}
            },
            'K' if !private => {
                let (x0, x1) = match nums[0] { 1 => (0, self.x + 1), 2 => (0, self.cols), _ => (self.x, self.cols) };
                let y = self.y;
                for x in x0..x1 { if let Some(c) = self.at(x, y) { *c = Cell { ch: ' ', pic: 0 }; } }
            }
            'X' => { let (x, y) = (self.x, self.y); for k in 0..n(0, 1) { if let Some(c) = self.at(x + k, y) { *c = Cell { ch: ' ', pic: 0 }; } } }
            'h' | 'l' if params.starts_with('?') => { for m in &nums { self.modes.insert(m.to_string(), fin == 'h'); } }
            'u' if params.starts_with('>') => self.kbd += 1,
            'u' if params.starts_with('<') => self.kbd -= 1,
            _ => {}
        }
    }

    /// The places pictures are in now: pictures, kitty placeholders and (with `blocks`) runs of block characters.
    fn tiles(&self, blocks: bool) -> Vec<Rect> {
        let mut out = Vec::new();
        let mut by_pic: BTreeMap<u32, Rect> = BTreeMap::new();
        for (k, c) in self.grid.iter().enumerate() {
            let (x, y) = (k as i32 % self.cols, k as i32 / self.cols);
            if c.pic != 0 {
                let r = by_pic.entry(c.pic).or_insert(Rect { x, y, w: 1, h: 1 });
                let (x1, y1) = ((r.x + r.w).max(x + 1), (r.y + r.h).max(y + 1));
                *r = Rect { x: r.x.min(x), y: r.y.min(y), w: 0, h: 0 };
                r.w = x1 - r.x;
                r.h = y1 - r.y;
            }
        }
        out.extend(by_pic.into_values());
        type TileKind<'a> = (&'a dyn Fn(char) -> bool, i32, i32);
        let mut kinds: Vec<TileKind<'_>> = vec![(&|c| c == PLACEHOLDER, 1, 1)];
        let is_block = |c: char| BLOCKS.contains(c) || ('\u{1fb00}'..='\u{1fb3b}').contains(&c) || ('\u{1cd00}'..='\u{1cde5}').contains(&c);
        if blocks { kinds.push((&is_block, 4, 2)); }
        for (test, min_w, min_h) in kinds {
            let mut seen = BTreeSet::new();
            for start in 0..self.cols * self.rows {
                if seen.contains(&start) || !test(self.grid[start as usize].ch) { continue; }
                let mut stack = vec![start];
                let mut r = Rect { x: self.cols, y: self.rows, w: 0, h: 0 };
                let (mut x1, mut y1) = (0, 0);
                while let Some(k) = stack.pop() {
                    if !seen.insert(k) { continue; }
                    let (x, y) = (k % self.cols, k / self.cols);
                    r.x = r.x.min(x); r.y = r.y.min(y); x1 = x1.max(x + 1); y1 = y1.max(y + 1);
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx >= 0 && ny >= 0 && nx < self.cols && ny < self.rows && test(self.grid[(ny * self.cols + nx) as usize].ch) { stack.push(ny * self.cols + nx); }
                    }
                }
                r.w = x1 - r.x; r.h = y1 - r.y;
                if r.w >= min_w && r.h >= min_h { out.push(r); }
            }
        }
        out.sort();
        out
    }

    /// Content hash for each tile rectangle, using the picture id stored in its cells (0 for block/placeholder tiles).
    fn tile_hashes(&self, tiles: &[Rect]) -> Vec<(Rect, u64)> {
        tiles.iter().map(|&r| {
            let mut hash = 0u64;
            'outer: for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    let pic = self.grid[(y * self.cols + x) as usize].pic;
                    if pic != 0 {
                        hash = self.pic_hash.get(&pic).copied().unwrap_or(0);
                        break 'outer;
                    }
                }
            }
            (r, hash)
        }).collect()
    }

    fn text(&self) -> String {
        (0..self.rows).map(|y| (0..self.cols).map(|x| { let c = self.grid[(y * self.cols + x) as usize]; if c.ch == PLACEHOLDER { '#' } else { c.ch } }).collect::<String>().trim_end().to_string()).collect::<Vec<_>>().join("\n")
    }
}

/// Runs of cells (at least 3 by 2) that are one cover colour, in a picture of the window.
fn pixel_tiles(img: &image::RgbImage, origin: (i32, i32), cell: (i32, i32)) -> Vec<Rect> {
    let (cols, rows) = ((img.width() as i32 - origin.0) / cell.0, (img.height() as i32 - origin.1) / cell.1);
    let mut kind = vec![None; (cols * rows) as usize];
    for cy in 0..rows {
        for cx in 0..cols {
            let mut hits = [0u32; 8];
            for y in 0..cell.1 { for x in 0..cell.0 {
                let p = img.get_pixel((origin.0 + cx * cell.0 + x) as u32, (origin.1 + cy * cell.1 + y) as u32).0;
                for (c, col) in COVERS.iter().enumerate() { if near(p, *col) { hits[c] += 1; } }
            } }
            let (best, n) = hits.iter().enumerate().max_by_key(|(_, n)| **n).map(|(i, n)| (i, *n)).unwrap();
            if n * 10 >= (cell.0 * cell.1) as u32 * 8 { kind[(cy * cols + cx) as usize] = Some(best); }
        }
    }
    let mut seen = vec![false; kind.len()];
    let mut out = Vec::new();
    for start in 0..kind.len() {
        if seen[start] || kind[start].is_none() { continue; }
        let mut stack = vec![start as i32];
        let (mut x0, mut y0, mut x1, mut y1) = (cols, rows, 0, 0);
        while let Some(k) = stack.pop() {
            if seen[k as usize] { continue; }
            seen[k as usize] = true;
            let (x, y) = (k % cols, k / cols);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < cols && ny < rows && !seen[(ny * cols + nx) as usize] && kind[(ny * cols + nx) as usize] == kind[start] { stack.push(ny * cols + nx); }
            }
        }
        if x1 - x0 >= 3 && y1 - y0 >= 2 { out.push(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }); }
    }
    out.sort();
    out
}

fn near(p: [u8; 3], c: [u8; 3]) -> bool {
    (0..3).all(|k| (i32::from(p[k]) - i32::from(c[k])).abs() <= TOLERANCE)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|k| args.get(k + 1)).cloned();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let num = |name: &str, d: i64| opt(name).map_or(d, |v| v.parse().unwrap_or_else(|_| panic!("{name} needs a number")));
    let pair = |name: &str, d: (i32, i32), sep: char| opt(name).map_or(d, |v| { let (a, b) = v.split_once(sep).unwrap_or_else(|| panic!("{name} needs A{sep}B")); (a.parse().unwrap(), b.parse().unwrap()) });
    let skip = num("--skip", 0) as usize;
    let log = std::fs::read(opt("--log").expect("--log")).expect("the log");
    let log = log[skip.min(log.len())..].to_vec();
    let cell = pair("--cell", (10, 20), 'x');
    let mut screen = Screen::new(num("--cols", 100) as i32, num("--rows", 30) as i32, cell);
    // `--resize OFFSET:COLSxROWS` (repeatable): the window changed size there; the screen is empty after it
    let resizes: Vec<(usize, i32, i32)> = args.windows(2).filter(|w| w[0] == "--resize").map(|w| { let (o, s) = w[1].split_once(':').expect("OFFSET:COLSxROWS"); let (c, r) = s.split_once('x').expect("COLSxROWS"); (o.parse().unwrap(), c.parse().unwrap(), r.parse().unwrap()) }).collect();
    let from = (num("--from", 0) as usize).saturating_sub(skip);
    let to = (num("--to", (log.len() + skip) as i64) as usize).saturating_sub(skip).min(log.len());
    screen.from = from;
    let feed_range = |screen: &mut Screen, a: usize, b: usize| {
        let mut at = a;
        let mut cuts: Vec<&(usize, i32, i32)> = resizes.iter().filter(|r| r.0 > a && r.0 < b).collect();
        cuts.sort();
        for (o, c, r) in cuts { screen.feed(&log[at..*o], at); screen.resize(*c, *r); at = *o; }
        if at < b { screen.feed(&log[at..b], at); }
    };
    if let Some((_, c, r)) = resizes.iter().find(|r| r.0 == 0) { screen.resize(*c, *r); }
    let (before, before_hashes) = if from > 0 {
        feed_range(&mut screen, 0, from.min(to));
        let t = screen.tiles(flag("--blocks"));
        let h: BTreeSet<(Rect, u64)> = screen.tile_hashes(&t).into_iter().collect();
        (t, h)
    } else { (Vec::new(), BTreeSet::new()) };
    screen.from = from;
    (screen.sent_in, screen.clears_in) = (0, 0);
    if to > from { feed_range(&mut screen, from, to); }
    let blocks = flag("--blocks");
    match cmd {
        "text" => println!("{}", screen.text()),
        "clean" => {
            // modes the program switches on must be off again; the cursor (25) must be shown
            let loud = ["47", "1047", "1049", "1000", "1002", "1003", "1005", "1006", "1015", "1004", "2004"];
            let on: Vec<&String> = screen.modes.iter().filter(|(k, v)| if k.as_str() == "25" { !**v } else { **v && loud.contains(&k.as_str()) }).map(|(k, _)| k).collect();
            println!("modes_left_on={}", on.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","));
            println!("keyboard_levels_left={}", screen.kbd);
            if screen.kbd < 0 { println!("note: {} keyboard-protocol pop(s) without a push (the program pops on leaving even where it pushed nothing)", -screen.kbd); }
            if !on.is_empty() || screen.kbd > 0 { println!("FAIL the terminal was left with modes on"); std::process::exit(1); }
        }
        "check" => {
            let mut tiles = screen.tiles(blocks);
            // Characters in colour (no picture protocol): the places are where the colours are, found in the picture of the window.
            let pixel_mode = flag("--pixel-tiles");
            if pixel_mode { tiles = pixel_tiles(&image::open(opt("--png").expect("--png")).expect("the picture").to_rgb8(), pair("--origin", (0, 0), ','), cell); }
            let new_places = if pixel_mode {
                tiles.iter().filter(|t| !before.contains(t)).count()
            } else {
                screen.tile_hashes(&tiles).into_iter().filter(|th| !before_hashes.contains(th)).count()
            };
            println!("tiles={} new_places={new_places} sent={} clears={} sent_by={:?}", tiles.len(), screen.sent_in, screen.clears_in, screen.sent);
            let mut fail = Vec::new();
            if tiles.len() < num("--min-tiles", 0) as usize { fail.push(format!("only {} places with a picture, wanted {}", tiles.len(), num("--min-tiles", 0))); }
            if tiles.len() > num("--max-tiles", 1000) as usize { fail.push(format!("{} places with a picture, at most {}", tiles.len(), num("--max-tiles", 1000))); }
            if screen.clears_in > num("--max-clears", 1000) as usize { fail.push(format!("{} screen clears, at most {}", screen.clears_in, num("--max-clears", 1000))); }
            if flag("--count") && screen.sent_in > new_places { fail.push(format!("{} pictures sent for {new_places} new places", screen.sent_in)); }
            if opt("--png").is_none() { for (k, t) in tiles.iter().enumerate() { println!("tile {k} at {},{} {}x{}", t.x, t.y, t.w, t.h); } }
            if let Some(png) = opt("--png") {
                // pictures
                let img = image::open(&png).expect("the picture").to_rgb8();
                let (ox, oy) = pair("--origin", (0, 0), ',');
                let mut covered = vec![false; (img.width() * img.height()) as usize];
                let mut found = BTreeSet::new();
                let mut blank = 0usize;
                for (k, t) in tiles.iter().enumerate() {
                    if t.w * t.h < 8 { println!("tile {k} at {},{} {}x{}: an icon, not a cover", t.x, t.y, t.w, t.h); continue; }
                    let (x0, y0) = (ox + t.x * cell.0, oy + t.y * cell.1);
                    let (mut total, mut best, mut dark) = (0u32, [0u32; 8], 0u32);
                    for y in y0.max(0)..(y0 + t.h * cell.1).min(img.height() as i32) {
                        for x in x0.max(0)..(x0 + t.w * cell.0).min(img.width() as i32) {
                            total += 1;
                            let p = img.get_pixel(x as u32, y as u32).0;
                            if p.iter().all(|v| *v < 40) { dark += 1; }
                            for (c, col) in COVERS.iter().enumerate() { if near(p, *col) { best[c] += 1; } }
                        }
                    }
                    let dark_frac = f64::from(dark) / f64::from(total.max(1));
                    let (idx, n) = best.iter().enumerate().max_by_key(|(_, n)| **n).map(|(i, n)| (i, *n)).unwrap();
                    let frac = f64::from(n) / f64::from(total.max(1));
                    println!("tile {k} at {},{} {}x{}: colour {idx} on {:.0} percent", t.x, t.y, t.w, t.h, frac * 100.0);
                    if frac < 0.30 && dark_frac >= 0.6 { blank += 1; println!("tile {k}: no cover, drawn as a dark placeholder"); } else if frac < 0.30 { fail.push(format!("place {k} ({},{}) shows no cover colour ({:.0} percent)", t.x, t.y, frac * 100.0)); } else { found.insert(idx); }
                    for y in (y0 - cell.1).max(0)..(y0 + (t.h + 1) * cell.1).min(img.height() as i32) {
                        for x in (x0 - cell.0).max(0)..(x0 + (t.w + 1) * cell.0).min(img.width() as i32) { covered[(y as u32 * img.width() + x as u32) as usize] = true; }
                    }
                }
                let mut stray = 0;
                for (k, p) in img.pixels().enumerate() { if !covered[k] && COVERS.iter().any(|c| near(p.0, *c)) { stray += 1; } }
                if blank > num("--max-blank", 1) as usize { fail.push(format!("{blank} places show no cover, at most {}", num("--max-blank", 1))); }
                println!("colours_found={} stray_pixels={stray}", found.len());
                if stray > num("--max-stray", 30) as usize { fail.push(format!("{stray} pixels of a cover colour where no picture belongs")); }
            }
            for f in &fail { println!("FAIL {f}"); }
            std::process::exit(i32::from(!fail.is_empty()));
        }
        _ => { eprintln!("termcheck check|text|clean ..."); std::process::exit(2); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sixel_at(col: u32, row: u32, data: &str) -> Vec<u8> {
        format!("\x1b[{row};{col}H\x1bPq\"1;1;40;40{data}\x1b\\").into_bytes()
    }

    #[test]
    fn same_sixel_same_rect_is_not_new_place() {
        let mut s = Screen::new(40, 20, (10, 20));
        let first = sixel_at(1, 1, "#0;2;100;0;0~");
        s.feed(&first, 0);
        let before: BTreeSet<(Rect, u64)> = s.tile_hashes(&s.tiles(false)).into_iter().collect();
        s.from = first.len();
        s.sent_in = 0;
        let second = sixel_at(1, 1, "#0;2;100;0;0~");
        s.feed(&second, first.len());
        let after = s.tile_hashes(&s.tiles(false));
        let new_places = after.into_iter().filter(|th| !before.contains(th)).count();
        assert_eq!(s.sent_in, 1);
        assert_eq!(new_places, 0, "re-sending the identical cover at the same rect must fail --count");
    }

    #[test]
    fn different_sixel_same_rect_is_new_place() {
        let mut s = Screen::new(40, 20, (10, 20));
        let first = sixel_at(1, 1, "#0;2;100;0;0~");
        s.feed(&first, 0);
        let before: BTreeSet<(Rect, u64)> = s.tile_hashes(&s.tiles(false)).into_iter().collect();
        s.from = first.len();
        s.sent_in = 0;
        let second = sixel_at(1, 1, "#0;2;0;100;0~");
        s.feed(&second, first.len());
        let after = s.tile_hashes(&s.tiles(false));
        let new_places = after.into_iter().filter(|th| !before.contains(th)).count();
        assert_eq!(s.sent_in, 1);
        assert_eq!(new_places, 1, "a different cover at the same rect on a page turn must count as new");
    }

    #[test]
    fn idle_no_send_has_zero_new_places() {
        let mut s = Screen::new(40, 20, (10, 20));
        let first = sixel_at(1, 1, "#0;2;100;0;0~");
        s.feed(&first, 0);
        let before: BTreeSet<(Rect, u64)> = s.tile_hashes(&s.tiles(false)).into_iter().collect();
        s.from = first.len();
        s.sent_in = 0;
        s.feed(b"\x1b[10;1Hstatus", first.len());
        let after = s.tile_hashes(&s.tiles(false));
        let new_places = after.into_iter().filter(|th| !before.contains(th)).count();
        assert_eq!(s.sent_in, 0);
        assert_eq!(new_places, 0);
    }
}
