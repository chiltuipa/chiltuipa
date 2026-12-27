//! Sixel and iTerm2 pictures lie over the text and stay until text is written over them. What is written again
//! when the pictures of a page change: the cells of a place that a picture left, and nothing else (#281).

use ratatui::{buffer::{Buffer, CellDiffOption}, layout::Rect};

/// The cells of the places in `old` that no place in `new` covers: where a picture was and none is now, or
/// only a smaller one. A place that stays is not in it, so its picture is neither wiped nor sent again.
pub fn wipe(old: &[(String, Rect)], new: &[(String, Rect)]) -> Vec<(u16, u16)> {
    let mut cells = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (_, at) in old {
        for y in at.top()..at.bottom() {
            for x in at.left()..at.right() {
                if !new.iter().any(|(_, now)| now.contains((x, y).into())) && seen.insert((x, y)) {
                    cells.push((x, y));
                }
            }
        }
    }
    cells
}

/// Makes the next write of `buffer` carry the cells of `wipe(old, new)`, which hold text or blanks now and
/// would not be written, being equal to what the last frame had there.
pub fn force(buffer: &mut Buffer, old: &[(String, Rect)], new: &[(String, Rect)]) {
    for (x, y) in wipe(old, new) {
        if let Some(cell) = buffer.cell_mut((x, y)) {
            cell.set_diff_option(CellDiffOption::AlwaysUpdate);
        }
    }
}

/// Whether the picture of `at` is still in the buffer as it was put there: its first cell holds it and every other cell is skipped.
fn whole(buffer: &Buffer, at: Rect) -> bool {
    (at.top()..at.bottom()).all(|y| (at.left()..at.right()).all(|x| {
        let first = (x, y) == (at.x, at.y);
        buffer.cell((x, y)).is_some_and(|cell| if first { matches!(cell.diff_option, CellDiffOption::ForcedWidth(_)) } else { cell.diff_option == CellDiffOption::Skip })
    }))
}

/// True if the picture of `at` is whole in the buffer. If not (text was drawn over some of it), what is left of it is
/// made blank, so that nothing of it is sent or stays: the picture is sent again when it is whole again.
fn hide_unless_whole(buffer: &mut Buffer, at: Rect) -> bool {
    if whole(buffer, at) {
        return true;
    }
    for y in at.top()..at.bottom() {
        for x in at.left()..at.right() {
            if let Some(cell) = buffer.cell_mut((x, y)) {
                if cell.diff_option != CellDiffOption::None {
                    cell.reset();
                }
            }
        }
    }
    false
}

/// Draws the page; with pictures that linger, the cells of the places that were left are written again.
pub fn draw(screen: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<crate::whole::Whole>>, app: &mut crate::app::App, drawn: &mut Vec<(String, Rect)>) -> std::io::Result<()> {
    let lingers = app.gallery.kind().lingers();
    screen.draw(|frame| {
        crate::ui::draw(frame, app);
        if lingers {
            // A popup that was drawn over a picture took cells of it: it is hidden, and comes back when the popup goes.
            app.drawn.retain(|(_, at)| hide_unless_whole(frame.buffer_mut(), *at));
            force(frame.buffer_mut(), drawn, &app.drawn);
        }
    })?;
    if lingers {
        drawn.clone_from(&app.drawn);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: u16, y: u16, w: u16, h: u16) -> (String, Rect) {
        ("cover".to_string(), Rect::new(x, y, w, h))
    }

    #[test]
    fn a_new_picture_or_one_that_stays_or_one_that_is_replaced_wipes_nothing() {
        assert!(wipe(&[], &[at(0, 0, 4, 2)]).is_empty());
        assert!(wipe(&[at(0, 0, 4, 2)], &[at(0, 0, 4, 2)]).is_empty());
        assert!(wipe(&[at(0, 0, 4, 2)], &[("other".into(), Rect::new(0, 0, 4, 2))]).is_empty());
        assert!(wipe(&[at(0, 0, 4, 2)], &[at(0, 0, 6, 3)]).is_empty(), "a bigger one covers it");
        assert!(wipe(&[at(0, 0, 4, 2), at(10, 0, 4, 2)], &[at(0, 0, 4, 2), at(10, 0, 4, 2), at(20, 0, 4, 2)]).is_empty());
    }

    #[test]
    fn what_a_picture_leaves_uncovered_is_wiped_and_only_that() {
        assert_eq!(wipe(&[at(1, 1, 2, 2)], &[]).len(), 4);
        let part = wipe(&[at(0, 0, 4, 2)], &[at(0, 0, 2, 2)]);
        assert_eq!(part, vec![(2, 0), (3, 0), (2, 1), (3, 1)]);
        let moved = wipe(&[at(0, 0, 2, 1), at(5, 0, 2, 1)], &[at(5, 0, 2, 1), at(9, 0, 2, 1)]);
        assert_eq!(moved, vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn the_cells_are_marked_and_the_others_are_not() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 6, 2));
        force(&mut buffer, &[at(0, 0, 3, 1)], &[at(0, 0, 1, 1)]);
        assert_eq!(buffer[(0, 0)].diff_option, CellDiffOption::None);
        assert_eq!(buffer[(1, 0)].diff_option, CellDiffOption::AlwaysUpdate);
        assert_eq!(buffer[(2, 0)].diff_option, CellDiffOption::AlwaysUpdate);
        assert_eq!(buffer[(3, 0)].diff_option, CellDiffOption::None);
    }
}
