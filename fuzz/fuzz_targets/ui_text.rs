//! Text from tags, names, plugins and servers, as it is cut to its columns and
//! drawn: no control character or bidi override in a cell, and the width fits.
#![no_main]

use chiltuipa::ui::fit;
use libfuzzer_sys::fuzz_target;
use ratatui::{buffer::Buffer, layout::Rect, text::Line, widgets::Widget};

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fuzz_target!(|data: &[u8]| {
    let Some((&width, rest)) = data.split_first() else { return };
    let width = usize::from(width);
    let text = String::from_utf8_lossy(rest);
    let out = fit(&text, width);
    assert!(!out.chars().any(char::is_control), "{out:?}");
    assert!(!out.chars().any(is_bidi_control), "{out:?}");
    let line = Line::raw(&out);
    assert_eq!(line.width(), width, "{text:?}");
    let area = Rect::new(0, 0, (width.max(1)) as u16, 1);
    let mut buffer = Buffer::empty(area);
    line.render(area, &mut buffer);
    for cell in buffer.content() {
        assert!(!cell.symbol().chars().any(char::is_control));
        assert!(!cell.symbol().chars().any(is_bidi_control));
    }
});
