//! Shelves: the page stays one flat list of rows, and this lays it out.
//!
//! The rows of the page are headings and tiles in one list, so the cursor is
//! one number as in the plain list and everything built on it (open, the
//! mouse, the screen reader) keeps its meaning. A shelf is a heading and the
//! tiles after it. This module cuts the list into shelves, moves the cursor
//! from tile to tile, picks the size of the covers, and says where each tile
//! goes inside an area given in cells. Pure data: no drawing, no I/O.

/// What a row of the page is, as far as layout goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Heading,
    Tile,
}

/// The size of a tile in cells and how the shelves share the window. The cover
/// has `text` lines under it (one or two of the title, one of the artist);
/// `gap` blank columns stand between two tiles, where the text of the neighbour
/// must not reach, and the first tile starts at column `left`; `blank` lines
/// (0 or 1) stand between a shelf and the heading of the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub cover_cols: u16,
    pub cover_rows: u16,
    pub text: u16,
    pub blank: u16,
    pub gap: u16,
    pub left: u16,
    /// Tiles side by side.
    pub across: u16,
    /// Whether a cover may be shown with its lower part cut off (pictures made of text cells can).
    pub cut: bool,
}

impl Tile {
    /// As many tiles of this cover as `width` holds with a blank column on either side of each; what is left over is
    /// shared between the gaps, and the rest of that goes to the two edges.
    pub fn in_width(cover: (u16, u16), text: u16, blank: u16, width: u16, cut: bool) -> Tile {
        let (cover_cols, cover_rows) = cover;
        let across = width.saturating_sub(1) / cover_cols.saturating_add(1);
        let free = width.saturating_sub(across.saturating_mul(cover_cols));
        let gap = (free.saturating_sub(2) / across.saturating_sub(1).max(1)).max(1);
        let left = free.saturating_sub(gap.saturating_mul(across.saturating_sub(1))) / 2;
        Tile { cover_cols, cover_rows, text, blank, gap, left, across, cut }
    }

    /// From one tile to the next.
    pub fn width(&self) -> u16 {
        self.cover_cols.saturating_add(self.gap)
    }

    pub fn height(&self) -> u16 {
        self.cover_rows.saturating_add(self.text)
    }

    /// The lines from one heading to the next.
    pub fn band(&self) -> u16 {
        self.height().saturating_add(1).saturating_add(self.blank)
    }

    /// The whole shelves `height` lines hold; at least one, so that the cursor always has a place.
    pub fn visible(&self, height: u16) -> usize {
        usize::from(height.saturating_add(self.blank) / self.band()).max(1)
    }
}

/// Rows of the largest and of the smallest cover that is tried with a third shelf looking in from below.
const LARGEST: u16 = 12;
const SMALL: u16 = 5;

/// From this many rows on a cover is large: three whole shelves are preferred to a larger one.
const LARGE: u16 = 8;

/// The least that is shown of a shelf that does not fit: its heading and two rows of its covers.
const PEEK: u16 = 3;

/// The smallest window width that gets shelves.
const MIN_WIDTH: u16 = 40;

/// Tiles that must fit across, and across with covers above the small ones.
const MIN_ACROSS: u16 = 3;
const MANY_ACROSS: u16 = 5;

/// The widest gap between larger covers; when they leave more, a smaller size has another tile in the row.
const WIDEST_GAP: u16 = 4;

/// The tile for a window, or `None` when the lines view must be used (too
/// narrow, or not even the smallest cover fits). `cell` is the pixel width and
/// height of one cell; the columns of a cover are rows * height / width,
/// rounded to an even number and at least 4, so the cover is square in pixels
/// whatever the font. An unknown cell (a zero) counts as 10x20.
///
/// The covers are as large as they can be with two whole shelves (three from
/// `LARGE` on) and the top of the next one in view (`cut`: pictures that can
/// be shown in part; the others show whole shelves only). Room that is left
/// goes to a second title line first, then to a blank line between shelves.
/// A low window has two whole shelves and no third, then one.
pub fn tile_for(width: u16, height: u16, cell: (u16, u16), cut: bool) -> Option<Tile> {
    if width < MIN_WIDTH {
        return None;
    }
    let (cw, ch) = if cell.0 == 0 || cell.1 == 0 { (10u32, 20u32) } else { (u32::from(cell.0), u32::from(cell.1)) };
    let of = |rows: u16, text: u16, blank: u16| {
        let cols = u16::try_from(((u32::from(rows) * ch + cw) / (2 * cw) * 2).max(4)).unwrap_or(u16::MAX);
        let tile = Tile::in_width((cols, rows), text, blank, width, cut);
        (if rows > SMALL { tile.across >= MANY_ACROSS && tile.gap <= WIDEST_GAP } else { tile.across >= MIN_ACROSS }).then_some(tile)
    };
    let next = |blank: u16| if cut { PEEK + blank } else { 0 };
    let roomy = (SMALL..=LARGEST).rev().flat_map(|rows| [(rows, 3, 1), (rows, 3, 0), (rows, 2, 0)]).find_map(|(rows, text, blank)| {
        let shelves = if rows >= LARGE { 3 } else { 2 };
        of(rows, text, blank).filter(|tile| shelves * tile.band() - blank + next(blank) <= height)
    });
    let two = || [SMALL, SMALL - 1].into_iter().find_map(|rows| of(rows, 2, 0).filter(|tile| 2 * tile.band() <= height));
    let one = || of(SMALL, 2, 0).filter(|tile| tile.band() + 2 <= height);
    roomy.or_else(two).or_else(one)
}

/// Which tiles of a shelf are in its window, and whether more is on either side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// Number of the first and last tile shown, counted from 1.
    pub first: usize,
    pub last: usize,
    pub total: usize,
    pub more_left: bool,
    pub more_right: bool,
}

/// Where the window of `across` tiles that starts at tile `offset` is in `shelf`.
pub fn position(shelf: &Shelf, offset: usize, across: usize) -> Position {
    let offset = offset.min(shelf.count.saturating_sub(1));
    let last = (offset + across.max(1)).min(shelf.count);
    Position { first: offset + 1, last, total: shelf.count, more_left: offset > 0, more_right: last < shelf.count }
}

/// One shelf: its heading row and its tiles `first..first + count`, all
/// indexes into the flat list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shelf {
    pub heading: usize,
    pub first: usize,
    pub count: usize,
    /// False for tiles before any heading; `heading` is then equal to `first`.
    pub has_heading: bool,
}

/// Cuts the flat list into shelves. A heading starts one; tiles before any
/// heading make one with no heading; a heading with no tile after it is dropped.
pub fn shelves(rows: &[RowKind]) -> Vec<Shelf> {
    let mut out: Vec<Shelf> = Vec::new();
    let mut open: Option<Shelf> = None;
    for (i, kind) in rows.iter().enumerate() {
        match kind {
            RowKind::Heading => {
                out.extend(open.take().filter(|s| s.count > 0));
                open = Some(Shelf { heading: i, first: i + 1, count: 0, has_heading: true });
            }
            RowKind::Tile => match open.as_mut() {
                Some(s) => s.count += 1,
                None => open = Some(Shelf { heading: i, first: i, count: 1, has_heading: false }),
            },
        }
    }
    out.extend(open.filter(|s| s.count > 0));
    out
}

/// A key's meaning for the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    NextShelf,
    PrevShelf,
    Start,
    End,
    /// A screen of shelves down or up (the number of shelves to go), the same column.
    DownBy(usize),
    UpBy(usize),
    /// The first tile of the first shelf, the last tile of the last.
    Top,
    Bottom,
}

/// The shelf the cursor is in and its place in it; a heading counts as the
/// first tile; beyond the list counts as the last tile.
fn locate(shelves: &[Shelf], cursor: usize) -> Option<(usize, usize)> {
    let last = shelves.len().checked_sub(1)?;
    match shelves.iter().position(|s| cursor < s.first + s.count) {
        Some(n) => Some((n, cursor.saturating_sub(shelves[n].first))),
        None => Some((last, shelves[last].count.saturating_sub(1))),
    }
}

/// The new cursor, always on a tile when there is one. Sideways stays at the
/// ends of a shelf; up and down keep the column, or take the nearest tile
/// when the other shelf is shorter, and stay at the first and last shelf;
/// `Start` and `End` go to the first and last tile of the shelf; the shelf
/// moves go to the first tile of the next or previous shelf. With no shelves
/// the cursor is returned as it was.
pub fn step(shelves: &[Shelf], cursor: usize, mv: Move) -> usize {
    let Some((n, col)) = locate(shelves, cursor) else { return cursor };
    let at = |n: usize, col: usize| shelves[n].first + col.min(shelves[n].count.saturating_sub(1));
    match mv {
        Move::Left => at(n, col.saturating_sub(1)),
        Move::Right => at(n, col + 1),
        Move::Up => at(n.saturating_sub(1), col),
        Move::Down => at((n + 1).min(shelves.len() - 1), col),
        Move::NextShelf if n + 1 < shelves.len() => at(n + 1, 0),
        Move::NextShelf => at(n, col),
        Move::PrevShelf if n > 0 => at(n - 1, 0),
        Move::PrevShelf => at(n, col),
        Move::Start => at(n, 0),
        Move::End => at(n, usize::MAX),
        Move::DownBy(by) => at((n + by).min(shelves.len() - 1), col),
        Move::UpBy(by) => at(n.saturating_sub(by), col),
        Move::Top => at(0, 0),
        Move::Bottom => at(shelves.len() - 1, usize::MAX),
    }
}

/// What to draw: a flat row and the cell of its top left corner inside the
/// page area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub row: usize,
    pub x: u16,
    pub y: u16,
    /// The lines that are seen of it: less than the tile's height for a shelf cut by the lower edge.
    pub lines: u16,
    pub heading: bool,
}

/// What the page remembers between frames, so that it moves only as much as
/// needed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scroll {
    /// The first shelf shown.
    pub top: usize,
    /// The first tile shown of each shelf, indexed by shelf.
    pub offsets: Vec<usize>,
}

/// Places the shelves in an area of `width` x `height` cells. The cursor's
/// shelf is kept in view (with one shelf above and below when at least three
/// fit), and the cursor's tile inside its shelf's window; other shelves keep
/// their remembered offset. Whole shelves come first; under them the next one
/// looks in with its heading and the upper part of its tiles when the tile can
/// be cut and there is room for `PEEK` lines, so the page shows that it goes
/// on; the cursor is never in that one. No heading stands over an empty area.
/// The order is the drawing order.
///
/// With `paged` (sixel and iTerm2, where every picture is sent again whenever
/// the page moves) nothing moves by a step: the first tile of a shelf is a
/// multiple of the tiles across, and the first shelf shown is a multiple of
/// the shelves that fit, so a key press sends new pictures only when the
/// cursor crosses into the next page.
pub fn layout(shelves: &[Shelf], tile: &Tile, cursor: usize, width: u16, height: u16, paged: bool, scroll: &mut Scroll) -> Vec<Placed> {
    let mut placed = Vec::new();
    if shelves.is_empty() || width == 0 || height == 0 {
        return placed;
    }
    let (cursor_shelf, cursor_col) = locate(shelves, cursor).unwrap_or((0, 0));
    let band = usize::from(tile.band());
    let across = usize::from(tile.across);
    let visible = tile.visible(height);

    // Down the page: move only as far as the cursor's shelf (and its margin) needs.
    if paged {
        scroll.top = cursor_shelf / visible * visible;
    } else {
        let margin_up = usize::from(visible >= 3 && cursor_shelf > 0);
        let margin_down = usize::from(visible >= 3 && cursor_shelf + 1 < shelves.len());
        let mut top = scroll.top.min(shelves.len() - 1);
        if cursor_shelf < top + margin_up {
            top = cursor_shelf - margin_up;
        }
        if cursor_shelf + margin_down >= top + visible {
            top = cursor_shelf + margin_down + 1 - visible;
        }
        scroll.top = top.min(shelves.len().saturating_sub(visible)).min(cursor_shelf);
    }

    // Along each shelf.
    scroll.offsets.resize(shelves.len(), 0);
    for (s, off) in shelves.iter().zip(scroll.offsets.iter_mut()) {
        *off = if paged {
            (*off).min(s.count.saturating_sub(1)) / across.max(1) * across.max(1)
        } else {
            (*off).min(s.count.saturating_sub(across.max(1)))
        };
    }
    if across > 0 {
        let off = &mut scroll.offsets[cursor_shelf];
        if paged {
            *off = cursor_col.checked_div(across).unwrap_or(0) * across;
        } else if cursor_col < *off {
            *off = cursor_col;
        } else if cursor_col >= *off + across {
            *off = cursor_col + 1 - across;
        }
    }

    for (n, shelf) in shelves.iter().enumerate().skip(scroll.top) {
        let nth = n - scroll.top;
        let Ok(y) = u16::try_from(nth * band) else { break };
        let room = height.saturating_sub(y);
        // Whole, or the one shelf that looks in from below.
        if room < tile.height() + 1 && !(tile.cut && nth == visible && room >= PEEK) {
            break;
        }
        if shelf.has_heading {
            placed.push(Placed { row: shelf.heading, x: 0, y, lines: 1, heading: true });
        }
        let lines = tile.height().min(room - 1);
        let off = scroll.offsets[n];
        for k in 0..across.min(shelf.count.saturating_sub(off)) {
            if let Ok(x) = u16::try_from(usize::from(tile.left) + k * usize::from(tile.width())) {
                placed.push(Placed { row: shelf.first + off + k, x, y: y + 1, lines, heading: false });
            }
        }
    }
    placed
}

/// The row of the tile under a cell (the mouse), if any; a heading or a blank
/// cell gives none.
pub fn tile_at(placed: &[Placed], x: u16, y: u16, tile: &Tile) -> Option<usize> {
    placed.iter().filter(|p| !p.heading).find(|p| {
        x >= p.x && u32::from(x) < u32::from(p.x) + u32::from(tile.width()) && y >= p.y && u32::from(y) < u32::from(p.y) + u32::from(p.lines)
    }).map(|p| p.row)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list of shelves with the given tile counts, each after a heading.
    fn rows_of(counts: &[usize]) -> Vec<RowKind> {
        counts.iter().flat_map(|&c| std::iter::once(RowKind::Heading).chain(std::iter::repeat_n(RowKind::Tile, c))).collect()
    }

    fn tile_rows(rows: &[RowKind]) -> Vec<usize> {
        rows.iter().enumerate().filter(|(_, k)| **k == RowKind::Tile).map(|(i, _)| i).collect()
    }

    /// The lines the shelves have in a window of `rows`: all but the tabs, the player with its rule, the keys and the
    /// line of the cursor's tile.
    fn body(rows: u16) -> u16 {
        rows - 8
    }

    #[test]
    fn the_covers_of_common_windows() {
        for ((w, rows), cell, (cover, text, blank), whole) in [
            ((129, 29), (13, 30), ((14, 6), 2, 0), 2),
            ((100, 30), (10, 20), ((12, 6), 2, 0), 2),
            ((80, 24), (10, 20), ((10, 5), 2, 0), 2),
            ((120, 40), (10, 20), ((14, 7), 3, 1), 2),
            ((160, 45), (10, 20), ((16, 8), 2, 0), 3),
            ((200, 60), (10, 20), ((22, 11), 3, 1), 3),
        ] {
            let t = tile_for(w, body(rows), cell, true).expect("fits");
            assert_eq!(((t.cover_cols, t.cover_rows), t.text, t.blank), (cover, text, blank), "{w}x{rows}");
            assert_eq!(t.visible(body(rows)), whole, "{w}x{rows}");
        }
    }

    #[test]
    fn a_window_of_129x29_shows_two_whole_shelves_and_the_top_of_a_third() {
        let s = shelves(&rows_of(&[20, 20, 20, 20, 20]));
        let h = body(29);
        let tile = tile_for(129, h, (13, 30), true).expect("fits");
        let placed = layout(&s, &tile, s[0].first, 129, h, false, &mut Scroll::default());
        let heads: Vec<u16> = placed.iter().filter(|p| p.heading).map(|p| p.y).collect();
        assert_eq!(heads, [0, 9, 18]);
        let lines: Vec<u16> = [0, 1, 2].map(|n| placed.iter().find(|p| p.row == s[n].first).expect("tile").lines).to_vec();
        assert_eq!(lines, [8, 8, 2], "the third shelf shows two rows of its covers");
        assert_eq!(placed.iter().filter(|p| !p.heading && p.y == 1).count(), 8, "eight covers side by side");
        // What cannot be cut (sixel, iTerm2) shows the two whole shelves only, and no heading over nothing.
        let whole = Tile { cut: false, ..tile };
        let placed = layout(&s, &whole, s[0].first, 129, h, true, &mut Scroll::default());
        assert_eq!(placed.iter().filter(|p| p.heading).count(), 2);
        assert!(placed.iter().filter(|p| !p.heading).all(|p| p.lines == tile.height()));
    }

    #[test]
    fn the_width_that_is_left_is_shared() {
        for w in 40..=300u16 {
            for cols in [10u16, 12, 14, 18, 28] {
                let t = Tile::in_width((cols, 5), 2, 0, w, true);
                let used = t.across * cols + (t.across - 1) * t.gap;
                let right = w - t.left - used;
                assert!(t.gap >= 1 && t.left >= 1 && right >= 1, "{w} {t:?}");
                assert!(right.abs_diff(t.left) <= 1, "the edges are alike: {w} {t:?}");
                assert!(w < (t.across + 1) * (cols + 1) + 1, "no room for one more: {w} {t:?}");
            }
        }
    }

    #[test]
    fn at_least_two_whole_shelves_from_24_lines_on_and_never_a_heading_over_nothing() {
        let s = shelves(&rows_of(&[9, 9, 9, 9, 9, 9, 9]));
        for cut in [true, false] {
            for (w, rows) in [80u16, 100, 129, 160, 200, 300].into_iter().flat_map(|w| (18..=100u16).map(move |rows| (w, rows))) {
                let h = body(rows);
                let tile = tile_for(w, h, (13, 30), cut).expect("shelves");
                for cursor in [s[0].first, s[3].first, s[6].first + 8] {
                    let placed = layout(&s, &tile, cursor, w, h, false, &mut Scroll::default());
                    let mut whole = 0;
                    for p in placed.iter().filter(|p| p.heading) {
                        let shelf = s.iter().find(|x| x.heading == p.row).expect("shelf");
                        let first = placed.iter().find(|t| !t.heading && t.row >= shelf.first && t.row < shelf.first + shelf.count).expect("a tile under the heading");
                        assert!(first.lines >= 2 && first.y == p.y + 1, "{w}x{rows} {first:?}");
                        assert!(cut || first.lines == tile.height(), "{w}x{rows} {first:?}");
                        whole += usize::from(first.lines == tile.height());
                    }
                    assert!(rows < 24 || whole >= 2, "{w}x{rows} {tile:?}: {whole}");
                    let on = placed.iter().find(|p| p.row == cursor).expect("the cursor");
                    assert_eq!(on.lines, tile.height(), "the cursor is on a whole tile: {w}x{rows}");
                }
            }
        }
    }

    #[test]
    fn no_shelves_when_too_small() {
        for (w, h) in [(39, 100), (80, 9), (0, 0), (40, 9)] {
            assert_eq!(tile_for(w, h, (10, 20), true), None, "{w}x{h}");
        }
        assert!(tile_for(40, 10, (10, 20), true).is_some());
    }

    #[test]
    fn covers_stay_square_in_pixels() {
        for cell in [(8u16, 16u16), (10, 20), (14, 29)] {
            for (w, h) in [(80, 17), (120, 33), (200, 53), (300, 90)] {
                let t = tile_for(w, h, cell, true).expect("fits");
                let (pw, ph) = (f64::from(t.cover_cols) * f64::from(cell.0), f64::from(t.cover_rows) * f64::from(cell.1));
                assert!((pw / ph - 1.0).abs() <= 0.05, "{cell:?} {t:?}");
                assert!(t.cover_cols.is_multiple_of(2) && t.cover_cols >= 4);
            }
        }
    }

    #[test]
    fn the_list_is_cut_into_shelves() {
        use RowKind::{Heading as H, Tile as T};
        assert_eq!(shelves(&[]), []);
        assert_eq!(shelves(&[H, H]), []);
        let got = shelves(&[T, T, H, H, T, H]);
        assert_eq!(got, [
            Shelf { heading: 0, first: 0, count: 2, has_heading: false },
            Shelf { heading: 3, first: 4, count: 1, has_heading: true },
        ]);
        assert_eq!(shelves(&rows_of(&[3, 2]))[1], Shelf { heading: 4, first: 5, count: 2, has_heading: true });
    }

    #[test]
    fn the_cursor_moves_by_column_and_stays_at_the_ends() {
        let rows = rows_of(&[3, 1, 4]);
        let s = shelves(&rows); // headings 0, 4, 6; tiles 1-3, 5, 7-10
        assert_eq!(step(&s, 2, Move::Left), 1);
        assert_eq!(step(&s, 1, Move::Left), 1);
        assert_eq!(step(&s, 3, Move::Right), 3);
        assert_eq!(step(&s, 2, Move::Down), 5, "nearest tile in a shorter shelf");
        assert_eq!(step(&s, 5, Move::Down), 7);
        assert_eq!(step(&s, 9, Move::Up), 5);
        assert_eq!(step(&s, 3, Move::Up), 3);
        assert_eq!(step(&s, 10, Move::Down), 10);
        assert_eq!(step(&s, 8, Move::NextShelf), 8, "last shelf stays");
        assert_eq!(step(&s, 3, Move::PrevShelf), 3, "first shelf stays");
        assert_eq!(step(&s, 2, Move::NextShelf), 5);
        assert_eq!(step(&s, 9, Move::PrevShelf), 5);
        assert_eq!(step(&s, 9, Move::Start), 7);
        assert_eq!(step(&s, 8, Move::End), 10);
        assert_eq!(step(&s, 0, Move::Right), 2, "a heading counts as the first tile");
        assert_eq!(step(&s, 4, Move::Down), 7, "heading of the middle shelf is its first tile, Down keeps column 0");
        assert_eq!(step(&s, 99, Move::Left), 9, "beyond the list counts as the last tile");
        assert_eq!(step(&[], 5, Move::Down), 5);
    }

    #[test]
    fn every_tile_is_reachable_and_the_cursor_never_leaves_the_list() {
        for counts in [vec![1], vec![5], vec![3, 1, 4], vec![2, 2, 2, 2], vec![1, 7, 1, 7, 3]] {
            let rows = rows_of(&counts);
            let s = shelves(&rows);
            let tiles = tile_rows(&rows);
            let mut seen = std::collections::BTreeSet::new();
            let mut stack = vec![tiles[0]];
            while let Some(c) = stack.pop() {
                if !seen.insert(c) {
                    continue;
                }
                for mv in [Move::Right, Move::Down] {
                    let n = step(&s, c, mv);
                    assert!(n < rows.len() && rows[n] == RowKind::Tile, "{counts:?} {c} {mv:?} -> {n}");
                    stack.push(n);
                }
            }
            assert_eq!(seen.into_iter().collect::<Vec<_>>(), tiles, "{counts:?}");
        }
    }

    #[test]
    fn layout_keeps_the_cursor_in_view_inside_the_area_without_overlap() {
        let counts = [12, 3, 20, 1, 9, 9, 15];
        let rows = rows_of(&counts);
        let s = shelves(&rows);
        let tiles = tile_rows(&rows);
        for (w, h) in [(80u16, 17u16), (120, 33), (200, 53), (60, 16), (45, 20), (200, 100)] {
            let Some(tile) = tile_for(w, h, (10, 20), true) else { continue };
            for &start in &[tiles[0], tiles[tiles.len() / 2], *tiles.last().expect("tiles")] {
                let mut scroll = Scroll::default();
                let mut cursor = start;
                for (i, mv) in [Move::Right, Move::Right, Move::Down, Move::Down, Move::Left, Move::Up, Move::End, Move::NextShelf, Move::Start].iter().cycle().take(60).enumerate() {
                    cursor = step(&s, cursor, *mv);
                    let placed = layout(&s, &tile, cursor, w, h, false, &mut scroll);
                    let after_first = scroll.clone();
                    let again = layout(&s, &tile, cursor, w, h, false, &mut scroll);
                    assert_eq!(placed, again, "deterministic {w}x{h} step {i}");
                    assert_eq!(after_first, scroll, "scroll settled {w}x{h} step {i}");
                    assert!(placed.iter().any(|p| p.row == cursor && !p.heading), "cursor {cursor} placed at {w}x{h} step {i}");
                    let heading = s.iter().find(|x| cursor >= x.first && cursor < x.first + x.count).expect("shelf").heading;
                    assert!(placed.iter().any(|p| p.heading && p.row == heading), "heading of the cursor's shelf");
                    for p in &placed {
                        let (pw, ph) = if p.heading { (1, 1) } else { (tile.cover_cols + 1, p.lines) };
                        assert!(u32::from(p.x) + u32::from(pw) <= u32::from(w) && u32::from(p.y) + u32::from(ph) <= u32::from(h), "inside {p:?}");
                    }
                    let tiles_placed: Vec<&Placed> = placed.iter().filter(|p| !p.heading).collect();
                    for (a, pa) in tiles_placed.iter().enumerate() {
                        for pb in &tiles_placed[a + 1..] {
                            let apart = pa.x + tile.width() <= pb.x || pb.x + tile.width() <= pa.x || pa.y + tile.height() <= pb.y || pb.y + tile.height() <= pa.y;
                            assert!(apart, "overlap {pa:?} {pb:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn layout_moves_only_as_far_as_needed_and_remembers_other_shelves() {
        let rows = rows_of(&[10, 10, 10, 10, 10]);
        let s = shelves(&rows);
        let tile = Tile::in_width((10, 5), 3, 1, 34, false); // 11 wide, 8 high, band 10
        let (w, h) = (34, 32); // 3 across, 3 whole shelves
        let mut scroll = Scroll::default();
        let p = layout(&s, &tile, s[0].first, w, h, false, &mut scroll);
        assert_eq!(scroll.top, 0);
        assert_eq!(p.iter().filter(|p| !p.heading).count(), 9);
        // Go right in shelf 0 up to tile 4: window moves just enough.
        let p = layout(&s, &tile, s[0].first + 4, w, h, false, &mut scroll);
        assert_eq!(scroll.offsets[0], 2);
        assert_eq!(p.iter().find(|p| p.row == s[0].first + 4).map(|p| p.x), Some(23));
        // Down to shelf 1 and 2: shelf 1 is kept with a margin, no scroll yet.
        layout(&s, &tile, s[1].first + 4, w, h, false, &mut scroll);
        assert_eq!(scroll.top, 0);
        layout(&s, &tile, s[2].first, w, h, false, &mut scroll);
        assert_eq!(scroll.top, 1, "shelf 3 exists, so shelf 2 keeps one shelf of margin below");
        layout(&s, &tile, s[3].first, w, h, false, &mut scroll);
        assert_eq!(scroll.top, 2);
        layout(&s, &tile, s[0].first + 4, w, h, false, &mut scroll);
        assert_eq!(scroll.top, 0);
        assert_eq!(scroll.offsets[0], 2, "remembered");
        assert_eq!(scroll.offsets[1], 2, "remembered");
    }

    #[test]
    fn mouse_finds_the_tile_under_a_cell() {
        let rows = rows_of(&[4]);
        let s = shelves(&rows);
        let tile = Tile::in_width((10, 5), 3, 1, 45, false); // 4 across from column 1
        let mut scroll = Scroll::default();
        let p = layout(&s, &tile, 1, 45, 10, false, &mut scroll);
        assert_eq!(tile_at(&p, 1, 0, &tile), None, "heading line");
        assert_eq!(tile_at(&p, 0, 1, &tile), None, "the edge");
        assert_eq!(tile_at(&p, 1, 1, &tile), Some(1));
        assert_eq!(tile_at(&p, 11, 8, &tile), Some(1), "blank column and the last text line belong to the tile");
        assert_eq!(tile_at(&p, 12, 1, &tile), Some(2));
        assert_eq!(tile_at(&p, 44, 9, &tile), None);
        assert_eq!(tile_at(&p, 5, 9, &tile), None);
    }

    #[test]
    fn the_position_of_a_window_in_a_shelf() {
        let shelf = Shelf { heading: 0, first: 1, count: 24, has_heading: true };
        assert_eq!(position(&shelf, 0, 8), Position { first: 1, last: 8, total: 24, more_left: false, more_right: true });
        assert_eq!(position(&shelf, 2, 8), Position { first: 3, last: 10, total: 24, more_left: true, more_right: true });
        assert_eq!(position(&shelf, 16, 8), Position { first: 17, last: 24, total: 24, more_left: true, more_right: false });
        assert_eq!(position(&Shelf { count: 5, ..shelf }, 0, 8), Position { first: 1, last: 5, total: 5, more_left: false, more_right: false });
        assert_eq!(position(&shelf, 99, 0).last, 24, "nothing panics on silly input");
    }

    #[test]
    fn paged_shelves_move_by_whole_pages_only() {
        let counts = [24, 5, 17, 8, 30, 3, 9];
        let rows = rows_of(&counts);
        let s = shelves(&rows);
        let tile = Tile::in_width((10, 5), 3, 1, 45, false); // 11 wide
        let (w, h) = (45u16, 21u16); // 4 across, band 10: 2 shelves
        let (across, visible) = (4usize, 2usize);
        let mut scroll = Scroll::default();
        let mut cursor = tile_rows(&rows)[0];
        let mut tops = std::collections::BTreeSet::new();
        let mut shifted = 0;
        for (i, mv) in [Move::Right, Move::Right, Move::Down, Move::Right, Move::Down, Move::End, Move::Up, Move::Left, Move::NextShelf, Move::Start].iter().cycle().take(200).enumerate() {
            cursor = step(&s, cursor, *mv);
            let before = scroll.offsets.clone();
            let placed = layout(&s, &tile, cursor, w, h, true, &mut scroll);
            assert!(scroll.top.is_multiple_of(visible), "top {} step {i}", scroll.top);
            tops.insert(scroll.top);
            for (n, off) in scroll.offsets.iter().enumerate() {
                assert!(off.is_multiple_of(across), "shelf {n} offset {off} step {i}");
            }
            if before.len() == scroll.offsets.len() && before != scroll.offsets {
                shifted += 1;
                let moved = before.iter().zip(&scroll.offsets).filter(|(a, b)| a != b).count();
                assert_eq!(moved, 1, "only the cursor's shelf turns its page");
            }
            assert!(placed.iter().any(|p| p.row == cursor && !p.heading), "cursor {cursor} in view step {i}");
            let again = layout(&s, &tile, cursor, w, h, true, &mut scroll);
            assert_eq!(placed, again);
        }
        assert!(tops.len() > 1 && shifted > 1, "the test did move: {tops:?} {shifted}");
        // The smooth mode, same keys, ends at offsets that are not whole pages.
        let mut smooth = Scroll::default();
        let mut c = tile_rows(&rows)[0];
        for _ in 0..3 {
            c = step(&s, c, Move::Right);
            layout(&s, &tile, c, w, h, false, &mut smooth);
        }
        assert_eq!(smooth.offsets[0], 0);
        c = step(&s, c, Move::Right);
        layout(&s, &tile, c, w, h, false, &mut smooth);
        assert_eq!(smooth.offsets[0], 1, "smooth: one step");
        let mut paged = Scroll::default();
        layout(&s, &tile, c, w, h, true, &mut paged);
        assert_eq!(paged.offsets[0], 4, "paged: the whole next page");
    }

    #[test]
    fn empty_and_zero_sizes_do_not_panic() {
        let tile = Tile::in_width((10, 5), 2, 0, 80, true);
        let mut scroll = Scroll::default();
        assert!(layout(&[], &tile, 0, 80, 24, false, &mut scroll).is_empty());
        let s = shelves(&rows_of(&[3]));
        for (w, h) in [(0, 0), (0, 24), (80, 0), (5, 5), (11, 8), (10, 100)] {
            let _ = layout(&s, &tile, 99, w, h, false, &mut scroll);
            let _ = layout(&s, &tile, 99, w, h, true, &mut scroll);
        }
        let none = Tile::in_width((0, 0), 0, 0, 0, true);
        let _ = layout(&s, &none, 1, 80, 24, false, &mut scroll);
        let _ = layout(&s, &none, 1, 80, 24, true, &mut scroll);
        assert_eq!(tile_at(&[], 0, 0, &tile), None);
    }
}
