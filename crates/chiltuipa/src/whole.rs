//! One write for one frame.
//!
//! Standard output hands on what it gets in pieces of about a thousand bytes, and the terminal library
//! flushes several times in one frame. A terminal that reads between two pieces shows half a frame, and a
//! screen reader may be told half a sentence. Here a frame is collected and written at once.
//!
//! Invariants: nothing reaches the terminal before `send`; what is written beside this (the alternate
//! screen, the mouse) is written between two frames, never inside one.

use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The writer the frames are drawn to. A clone writes to the same frame.
#[derive(Clone, Default)]
pub struct Whole(Rc<RefCell<Vec<u8>>>);

/// Terminal query written right behind a new kitty picture frame so the second frame is sent
/// after the terminal has actually processed the first one, even over a slow link (#275).
pub const QUERY: &[u8] = b"\x1b[c";

impl Whole {
    /// Writes what was collected to `out` in one go.
    /// Returns true if the frame carried a kitty graphics command.
    pub fn send(&self, out: &mut impl Write) -> io::Result<bool> {
        self.send_with_query(out, false)
    }

    /// Writes what was collected to `out` in one go; when `query` is true and the frame carried
    /// a kitty picture, appends `QUERY` in the same write so the terminal's reply marks completion.
    pub fn send_with_query(&self, out: &mut impl Write, query: bool) -> io::Result<bool> {
        let mut frame = std::mem::take(&mut *self.0.borrow_mut());
        if frame.is_empty() {
            return Ok(false);
        }
        let carried = frame.windows(3).any(|at| at == b"\x1b_G");
        if carried && query {
            frame.extend_from_slice(QUERY);
        }
        out.write_all(&frame)?;
        out.flush()?;
        Ok(carried)
    }
}

impl Write for Whole {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    /// The end of a frame is `send`, not a flush.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Standard output without its buffer of lines, which would cut a frame into pieces again.
/// When the cells of a new picture are written once more.
///
/// Measured in a real kitty (25 Dec, #249): the cells that show a kitty picture are not drawn the first
/// time they are written after the picture arrived (in the same write, before it, or 500 ms before). The
/// next write to any of them shows all of it, but only when the terminal has handled the first one in
/// between: at once behind it (0 ms) it does not help, after 5 ms and later it does. So a cover that
/// arrived while nothing else moved (no key) stayed unseen until a key. The second frame costs one cell:
/// the first cell of the picture held the picture's command and now holds only its placeholder.
#[derive(Default)]
pub struct Again {
    fallback: Option<Instant>,
    query_sent: bool,
}

/// Long enough for any terminal to have drawn the first frame, short enough not to be seen.
pub const AFTER: Duration = Duration::from_millis(300);

impl Again {
    /// A frame went out; `carried` says that it brought a picture (the result of `Whole::send`).
    pub fn sent(&mut self, carried: bool, now: Instant) {
        self.sent_with_query(carried, false, now);
    }

    /// A frame went out; `query_sent` says `QUERY` was appended behind the picture frame (#275).
    pub fn sent_with_query(&mut self, carried: bool, query_sent: bool, now: Instant) {
        if carried {
            self.fallback = Some(now + AFTER);
            self.query_sent = query_sent;
        }
    }

    /// True while waiting for the terminal to answer the trailing `QUERY`.
    pub fn awaiting_reply(&self) -> bool {
        self.fallback.is_some() && self.query_sent
    }

    /// Marks the trailing query answered and triggers the second frame immediately.
    pub fn answered(&mut self) -> bool {
        if self.awaiting_reply() {
            self.fallback = None;
            self.query_sent = false;
            return true;
        }
        false
    }

    /// True once, when the fallback time is up: draw the frame again.
    pub fn due(&mut self, now: Instant) -> bool {
        if self.fallback.is_some_and(|at| now >= at) {
            self.fallback = None;
            self.query_sent = false;
            return true;
        }
        false
    }

    pub fn waiting(&self) -> bool {
        self.fallback.is_some()
    }
}

pub fn terminal() -> io::Result<impl Write> {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        Ok(std::fs::File::from(io::stdout().as_fd().try_clone_to_owned()?))
    }
    #[cfg(not(unix))]
    Ok(io::stdout())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts the writes it gets.
    #[derive(Default)]
    struct Counted(Vec<Vec<u8>>);

    impl Write for Counted {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.push(bytes.to_vec());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_frame_drawn_by_the_terminal_library_is_one_write() {
        let whole = Whole::default();
        let backend = ratatui::backend::CrosstermBackend::new(whole.clone());
        let options = ratatui::TerminalOptions { viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 100, 30)) };
        let mut screen = ratatui::Terminal::with_options(backend, options).unwrap();
        let mut out = Counted::default();
        for text in ["Playing: Dew ".repeat(200), "Paused: Dew ".repeat(200)] {
            screen.draw(|frame| {
                frame.render_widget(ratatui::widgets::Paragraph::new(text.clone()).wrap(Default::default()), frame.area());
                frame.set_cursor_position((3, 4));
            }).unwrap();
            whole.send(&mut out).unwrap();
        }
        assert!(!whole.send(&mut out).unwrap());
        assert_eq!(out.0.len(), 2, "one for each frame, none for nothing");
        assert!(out.0[0].len() > 2000);
    }

    /// A new kitty picture is written once with its command, and drawn again unchanged it is one cell
    /// with the placeholder alone; the second frame is sent once, after the time is up, and not again.
    #[test]
    #[allow(deprecated)] // the only way to give a picker a font size without asking a terminal
    fn a_new_picture_is_followed_by_a_second_frame_for_kitty() {
        use ratatui_image::picker::{Picker, ProtocolType};
        let mut picker = Picker::from_fontsize(ratatui_image::FontSize::new(13, 30));
        picker.set_protocol_type(ProtocolType::Kitty);
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(26, 60, image::Rgba([200, 10, 10, 255])));
        let protocol = picker.new_protocol(image, ratatui::layout::Size::new(2, 2), ratatui_image::Resize::Fit(None)).unwrap();
        let picture = crate::art::Picture::Protocol(Box::new(protocol));
        let whole = Whole::default();
        let backend = ratatui::backend::CrosstermBackend::new(whole.clone());
        let options = ratatui::TerminalOptions { viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 10, 5)) };
        let mut screen = ratatui::Terminal::with_options(backend, options).unwrap();
        let mut out = Counted::default();
        let mut again = Again::default();
        let start = Instant::now();
        let mut frame = |again: &mut Again, out: &mut Counted, at: Instant| {
            screen.draw(|frame| { picture.draw(frame.area(), frame.buffer_mut()); }).unwrap();
            let carried = whole.send(out).unwrap();
            again.sent(carried, at);
        };
        frame(&mut again, &mut out, start);
        assert!(again.waiting(), "a picture went out and nobody will draw its cells again");
        assert!(!again.due(start + AFTER / 2), "drawn again before the terminal could handle the first");
        assert!(again.due(start + AFTER), "never drawn again");
        frame(&mut again, &mut out, start + AFTER);
        assert!(!again.waiting() && !again.due(start + AFTER * 9), "the second frame brought another");
        let text: Vec<String> = out.0.iter().map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        assert_eq!(text.len(), 2, "the picture and one more frame: {text:?}");
        assert!(text[0].contains("\x1b_G") && text[0].contains('\u{10EEEE}'));
        assert!(text[1].contains('\u{10EEEE}') && !text[1].contains("_G"), "the second frame is the placeholder alone: {:?}", text[1]);
    }

    #[test]
    fn query_answer_triggers_second_frame_early_and_silent_terminal_falls_back() {
        let whole = Whole::default();
        let mut out = Counted::default();
        // Write a minimal frame carrying a kitty graphics introducer with query=true.
        whole.clone().write_all(b"\x1b_Ga=T\x1b\\").unwrap();
        let carried = whole.send_with_query(&mut out, true).unwrap();
        assert!(carried);
        assert!(out.0[0].ends_with(QUERY), "query written right behind first frame");

        // Answered before AFTER triggers redraw immediately and clears the timer.
        let mut again = Again::default();
        let start = Instant::now();
        again.sent_with_query(carried, true, start);
        assert!(again.awaiting_reply());
        assert!(again.answered());
        assert!(!again.waiting());
        assert!(!again.awaiting_reply());
        assert!(!again.due(start + AFTER));

        // Silent terminal that never answers falls back to AFTER.
        again.sent_with_query(true, true, start);
        assert!(!again.due(start + AFTER / 2));
        assert!(again.due(start + AFTER));
        assert!(!again.waiting());
    }
}
