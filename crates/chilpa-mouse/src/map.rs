//! Where things were drawn in the last frame.

/// A rectangle of cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Area {
    pub fn new(x: u16, y: u16, width: u16, height: u16) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(&self, x: u16, y: u16) -> bool {
        // Sums in u32: an area at the edge of the u16 range must not wrap.
        let (x, y) = (u32::from(x), u32::from(y));
        x >= u32::from(self.x)
            && x < u32::from(self.x) + u32::from(self.width)
            && y >= u32::from(self.y)
            && y < u32::from(self.y) + u32::from(self.height)
    }
}

/// A list drawn one row to a line: `count` rows, the first on screen is `first`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub area: Area,
    pub first: usize,
    pub count: usize,
}

/// What a click at a place is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The tab at this place among the tabs.
    Tab(usize),
    /// The row at this place in the list (not on screen: in the list).
    Row(usize),
    /// A place in the progress line, from 0 (its start) to 1000 (its end).
    Progress(u16),
}

/// The places of the last frame. Rebuilt on every draw: it is cleared first,
/// so what is not drawn any more cannot be hit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Map {
    pub tabs: Vec<(Area, usize)>,
    pub list: Option<List>,
    pub progress: Option<Area>,
}

impl Map {
    pub fn clear(&mut self) {
        self.tabs.clear();
        self.list = None;
        self.progress = None;
    }

    /// What is at a cell. Areas do not overlap in a frame; if a caller's do,
    /// tabs win over the progress line, which wins over the list.
    pub fn hit(&self, x: u16, y: u16) -> Option<Target> {
        if let Some((_, at)) = self.tabs.iter().find(|(area, _)| area.contains(x, y)) {
            return Some(Target::Tab(*at));
        }
        if let Some(bar) = self.progress.filter(|bar| bar.contains(x, y)) {
            return Some(Target::Progress(place(bar, x)));
        }
        let list = self.list.filter(|list| list.area.contains(x, y))?;
        let row = list.first.checked_add(usize::from(y - list.area.y))?;
        (row < list.count).then_some(Target::Row(row))
    }

    pub fn over_list(&self, x: u16, y: u16) -> bool {
        self.list.is_some_and(|list| list.area.contains(x, y))
    }
}

/// The middle of the cell, as a thousandth of the line.
fn place(bar: Area, x: u16) -> u16 {
    let cell = u32::from(x - bar.x);
    let width = u32::from(bar.width.max(1));
    ((2 * cell + 1) * 1000 / (2 * width)).min(1000) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Map {
        Map {
            tabs: vec![(Area::new(11, 0, 8, 1), 0), (Area::new(19, 0, 9, 1), 1)],
            list: Some(List {
                area: Area::new(0, 1, 40, 10),
                first: 5,
                count: 12,
            }),
            progress: Some(Area::new(6, 20, 50, 1)),
        }
    }

    #[test]
    fn a_click_is_on_what_was_drawn_there() {
        let map = map();
        assert_eq!(map.hit(12, 0), Some(Target::Tab(0)));
        assert_eq!(map.hit(19, 0), Some(Target::Tab(1)));
        assert_eq!(map.hit(5, 1), Some(Target::Row(5)));
        assert_eq!(map.hit(5, 3), Some(Target::Row(7)));
        assert_eq!(map.hit(5, 6), Some(Target::Row(10)));
        assert_eq!(map.hit(5, 8), None, "row 12 is past the last of 12");
        assert_eq!(map.hit(40, 3), None, "right of the list");
        assert_eq!(map.hit(5, 12), None);
    }

    #[test]
    fn the_progress_line_is_read_from_start_to_end() {
        let map = map();
        assert_eq!(map.hit(6, 20), Some(Target::Progress(10)));
        assert_eq!(map.hit(55, 20), Some(Target::Progress(990)));
        assert_eq!(map.hit(5, 20), None);
        assert_eq!(map.hit(56, 20), None);
    }

    #[test]
    fn the_edge_of_the_range_does_not_wrap() {
        let map = Map {
            list: Some(List {
                area: Area::new(65535, 65535, 5, 5),
                first: usize::MAX,
                count: usize::MAX,
            }),
            ..Map::default()
        };
        assert_eq!(
            map.hit(65535, 65535),
            None,
            "the sum of first and the line does not wrap"
        );
        assert!(Area::new(65535, 0, 9, 1).contains(65535, 0));
    }

    #[test]
    fn a_first_row_near_the_top_of_the_range_does_not_wrap_with_a_line_offset() {
        let map = Map {
            list: Some(List {
                area: Area::new(0, 3, 10, 5),
                first: usize::MAX - 2,
                count: usize::MAX,
            }),
            ..Map::default()
        };
        assert_eq!(map.hit(0, 3), Some(Target::Row(usize::MAX - 2)));
        assert_eq!(map.hit(0, 4), Some(Target::Row(usize::MAX - 1)));
        assert_eq!(
            map.hit(0, 7),
            None,
            "the sum of first and the line does not wrap"
        );
    }
}
