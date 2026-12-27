//! What the terminal is and what it can show, asked of the terminal.

use crate::art::Kind;
use crate::cells::{Depth, Shapes};
use ratatui_image::picker::{cap_parser::QueryStdioOptions, Picker, ProtocolType};
use std::time::{Duration, Instant};

/// How the listener wants pictures: found out, one way in particular, or none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wanted {
    #[default]
    Auto,
    Kitty,
    Iterm,
    Sixel,
    Cells,
    Off,
}

impl Wanted {
    pub fn named(name: &str) -> Option<Wanted> {
        Some(match name {
            "auto" => Wanted::Auto,
            "kitty" => Wanted::Kitty,
            "iterm" => Wanted::Iterm,
            "sixel" => Wanted::Sixel,
            "cells" => Wanted::Cells,
            "off" => Wanted::Off,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Terminal {
    /// Its name and version as it gives them ("VTE(8401)"), or empty.
    pub name: String,
    pub tmux: bool,
    /// How many colors text may use; none with `NO_COLOR`.
    pub colors: Option<Depth>,
    /// The colour of plain text, when the terminal says it: what a row drawn the other way round lies on.
    pub text: Option<[u8; 3]>,
    /// The background, when the terminal says it.
    pub dark: bool,
    pub art: Kind,
}

impl Terminal {
    /// Whether an emoji can be expected to show: not on the Linux console, not in xterm, not without colours.
    pub fn emoji(&self) -> bool {
        self.colors.is_some() && !self.name.starts_with("XTerm") && !std::env::var("TERM").is_ok_and(|t| t == "linux")
    }

    /// One line for the log and `--probe`.
    pub fn said(&self) -> String {
        let art = match &self.art {
            Kind::Pictures(picker) => format!("{:?} pictures, cell {}x{} px", picker.protocol_type(), picker.font_size().width, picker.font_size().height),
            Kind::Cells { shapes, depth, cell } => format!("characters: {shapes:?} in {depth:?} color, cell {}x{} px", cell.0, cell.1),
            Kind::Off => "no art".into(),
        };
        format!("terminal={:?} tmux={} colors={:?} dark={} art={art}", self.name, self.tmux, self.colors, self.dark)
    }
}

/// Asks the terminal. In raw mode, before anything reads its keys.
pub fn probe(wanted: Wanted) -> Terminal {
    let Answers { mut name, text, background, cell } = ask();
    let tmux = name.starts_with("tmux") || std::env::var("TERM_PROGRAM").is_ok_and(|v| v == "tmux");
    let mut features = String::new();
    if tmux {
        // tmux answers for itself; what it is shown on, it knows.
        let outer = tmux_says("#{client_termtype}|#{client_termfeatures}");
        let (outer, has) = outer.split_once('|').unwrap_or_default();
        (name, features) = (outer.to_string(), has.to_string());
    }
    let colors = colors(&name, tmux.then_some(features.as_str()), |key| std::env::var(key).unwrap_or_default());
    let art = art(wanted, &name, colors, cell);
    Terminal { name, tmux, colors, text, dark: background.is_none_or(|[r, g, b]| 2 * r + 3 * g + b < 3 * 255), art }
}

fn art(wanted: Wanted, name: &str, colors: Option<Depth>, cell: Option<(u16, u16)>) -> Kind {
    if wanted == Wanted::Off {
        return Kind::Off;
    }
    // Far away, the bytes of a picture cost more than packing them.
    let options = QueryStdioOptions { timeout_ms: 1000, kitty_compression: std::env::var_os("SSH_CONNECTION").is_some(), ..Default::default() };
    let mut picker = Picker::from_query_stdio_with_options(options).unwrap_or_else(|_| Picker::halfblocks());
    match wanted {
        Wanted::Kitty => picker.set_protocol_type(ProtocolType::Kitty),
        Wanted::Iterm => picker.set_protocol_type(ProtocolType::Iterm2),
        Wanted::Sixel => picker.set_protocol_type(ProtocolType::Sixel),
        Wanted::Cells => picker.set_protocol_type(ProtocolType::Halfblocks),
        Wanted::Auto | Wanted::Off => {}
    }
    if picker.protocol_type() != ProtocolType::Halfblocks {
        return Kind::Pictures(Box::new(picker));
    }
    let Some(depth) = colors else { return Kind::Off };
    Kind::Cells { shapes: shapes(name), depth, cell: cell.unwrap_or((picker.font_size().width, picker.font_size().height)) }
}

/// The finest shapes the terminal is known to draw itself. A font seldom has
/// the octants, and a missing one shows as a box, so only a terminal seen
/// doing it gets them.
pub fn shapes(name: &str) -> Shapes {
    let version = |prefix: &str| name.strip_prefix(prefix).and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok());
    if version("VTE(").is_some_and(|v| v >= 8400) || version("kitty(").is_some() || version("foot(").is_some() || name.starts_with("ghostty") {
        return Shapes::Octants;
    }
    if name.is_empty() && std::env::var("TERM").is_ok_and(|term| term == "linux") {
        return Shapes::Halves;
    }
    Shapes::Quadrants
}

/// `tmux` is the features of the terminal tmux draws on, inside tmux.
fn colors(name: &str, tmux: Option<&str>, env: impl Fn(&str) -> String) -> Option<Depth> {
    let term = env("TERM");
    if !env("NO_COLOR").is_empty() || term == "dumb" || term.starts_with("vt") || terminfo_has_colors(&term, &env) == Some(false) {
        return None;
    }
    if let Some(features) = tmux {
        // tmux turns 24-bit color into 256 by itself, without dithering.
        return Some(if features.split(',').any(|f| f == "RGB") { Depth::True } else { Depth::Indexed });
    }
    let said = matches!(env("COLORTERM").as_str(), "truecolor" | "24bit") || term.contains("direct");
    // COLORTERM does not travel over ssh; the terminal's name does.
    let known = ["VTE(", "kitty(", "foot(", "ghostty", "WezTerm", "iTerm2", "Konsole", "contour"].iter().any(|k| name.starts_with(k));
    Some(if said || known { Depth::True } else { Depth::Indexed })
}

/// Whether the terminal's entry in the terminfo database says it has colors: `Some(false)` when the entry
/// is there and has no `colors` number below 2, `None` when no entry could be read (then the name is not
/// held against it). Done here, a few lines of the compiled format, because no crate in Chilpa's lock reads it.
fn terminfo_has_colors(term: &str, env: &impl Fn(&str) -> String) -> Option<bool> {
    use std::io::Read;
    const LIMIT: u64 = 64 * 1024;
    let first = term.chars().next()?;
    if term.contains('/') || term.contains('.') {
        return None;
    }
    let home = env("HOME");
    let mut folders: Vec<String> = [env("TERMINFO")].into_iter().filter(|f| !f.is_empty()).collect();
    if !home.is_empty() {
        folders.push(format!("{home}/.terminfo"));
    }
    folders.extend(["/etc/terminfo", "/lib/terminfo", "/usr/share/terminfo", "/usr/lib/terminfo"].map(String::from));
    let read_capped = |path: String| {
        let file = std::fs::File::open(path).ok()?;
        let mut buf = Vec::new();
        file.take(LIMIT).read_to_end(&mut buf).ok()?;
        Some(buf)
    };
    folders.iter().find_map(|folder| {
        let bytes = read_capped(format!("{folder}/{first}/{term}")).or_else(|| read_capped(format!("{folder}/{:x}/{term}", first as u32)))?;
        parse_colors(&bytes)
    })
}

/// The `colors` number (the 14th) of a compiled terminfo entry: true when it is 2 or more.
fn parse_colors(entry: &[u8]) -> Option<bool> {
    let word = |at: usize| entry.get(at..at.checked_add(2)?).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let width = match word(0)? {
        0x011A => 2usize,
        0x021E => 4usize,
        _ => return None,
    };
    let (names, bools, numbers) = (usize::from(word(2)?), usize::from(word(4)?), usize::from(word(6)?));
    let mut at = 12usize.checked_add(names)?.checked_add(bools)?;
    at = at.checked_add(at % 2)?;
    if numbers <= 13 {
        return Some(false);
    }
    let at = at.checked_add(13usize.checked_mul(width)?)?;
    let bytes = entry.get(at..at.checked_add(width)?)?;
    let colors = if width == 2 { i32::from(i16::from_le_bytes([bytes[0], bytes[1]])) } else { i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) };
    Some(colors >= 2)
}

fn tmux_says(what: &str) -> String {
    std::process::Command::new("tmux").args(["display-message", "-p", what]).output().map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default()
}

/// Has tmux draw its client again from what it knows, without a blank.
pub fn refresh_tmux() {
    // Waited for elsewhere: tmux answers when it gets to it.
    std::thread::spawn(|| {
        let _ = std::process::Command::new("tmux").arg("refresh-client").output();
    });
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Answers {
    name: String,
    text: Option<[u8; 3]>,
    background: Option<[u32; 3]>,
    /// A cell in pixels.
    cell: Option<(u16, u16)>,
}

/// A cell in pixels as the terminal has it now, for a font that changed.
pub fn cell() -> Option<(u16, u16)> {
    ask().cell
}

/// The terminal's name (XTVERSION), its text colour and background (OSC 10 and 11), and its size in
/// pixels and in cells: VTE answers those two and not what a cell is, and
/// leaves the pixels out of the pseudo-terminal's own size. The questions end
/// with one every terminal answers, so a silent one costs nothing.
#[cfg(unix)]
fn ask() -> Answers {
    use std::io::Write;
    let mut out = std::io::stdout();
    if out.write_all(b"\x1b[>0q\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[14t\x1b[18t\x1b[c").and_then(|()| out.flush()).is_err() {
        return Answers::default();
    }
    settle(&collect(0, Instant::now() + Duration::from_secs(1)))
}

/// Reads the descriptor until the reply to the last question is whole (and no
/// paste is open), the deadline passes or the descriptor ends.
#[cfg(unix)]
fn collect(fd: i32, deadline: Instant) -> Vec<u8> {
    let mut said = Vec::new();
    while !answered(&said) {
        let left = deadline.saturating_duration_since(Instant::now()).as_millis() as i32;
        let mut wait = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // SAFETY: one pollfd, alive for the call.
        if left == 0 || unsafe { libc::poll(&mut wait, 1, left) } <= 0 {
            break;
        }
        let mut bytes = [0u8; 256];
        // SAFETY: the buffer is as long as it is said to be.
        let read = unsafe { libc::read(fd, bytes.as_mut_ptr().cast(), bytes.len()) };
        if read <= 0 {
            break;
        }
        said.extend_from_slice(&bytes[..read as usize]);
    }
    said
}

/// Keys typed meanwhile were read with the answers: they are kept for the
/// event loop (`typed::replay`), and the answers are read.
#[cfg(unix)]
fn settle(said: &[u8]) -> Answers {
    let (answers, rest) = crate::typed::split_answers(said);
    crate::typed::keep(crate::typed::events_from_bytes(&rest));
    read_answers(&String::from_utf8_lossy(&answers))
}

#[cfg(not(unix))]
fn ask() -> Answers {
    Answers::default()
}

/// Whether the reply to the last question, Device Attributes, is whole, and
/// no bracketed paste is still open.
fn answered(said: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&crate::typed::split_answers(said).0).into_owned();
    !crate::typed::in_paste(said) && text.rfind("\x1b[?").is_some_and(|at| text[at..].contains('c'))
}

fn read_answers(said: &str) -> Answers {
    let name = said.split_once("\x1bP>|").map(|(_, rest)| rest.split('\x1b').next().unwrap_or_default().to_string()).unwrap_or_default();
    let colour = |start: &str| said.split_once(start).and_then(|(_, rest)| {
        let mut parts = rest.split(['/', '\x1b', '\x07']).map(|part| u32::from_str_radix(part.get(..2)?, 16).ok());
        Some([parts.next()??, parts.next()??, parts.next()??])
    });
    let background = colour("]11;rgb:");
    let text = colour("]10;rgb:").map(|c: [u32; 3]| c.map(|v| v as u8));
    // "CSI 4 ; height ; width t" in pixels, "CSI 8 ; rows ; columns t".
    let size = |kind: &str| {
        let (_, rest) = said.split_once(&format!("\x1b[{kind};"))?;
        let (height, width) = rest.split_once('t')?.0.split_once(';')?;
        Some((width.parse::<u16>().ok()?, height.parse::<u16>().ok()?))
    };
    let cell = size("4").zip(size("8")).filter(|(_, (columns, rows))| *columns > 0 && *rows > 0)
        .map(|((width, height), (columns, rows))| (width / columns, height / rows)).filter(|(w, h)| *w > 2 && *h > 4);
    Answers { name, text, background, cell }
}

/// What `probe` would make of these bytes from the terminal: name, background
/// and cell size. For the property tests and the fuzz targets, which cannot
/// ask a terminal.
#[doc(hidden)]
pub fn read_terminal_answers(said: &[u8]) -> (String, Option<[u32; 3]>, Option<(u16, u16)>) {
    let answers = read_answers(&String::from_utf8_lossy(&crate::typed::split_answers(said).0));
    (answers.name, answers.background, answers.cell)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answers_are_read() {
        let said = "\x1bP>|VTE(8401)\x1b\\\x1b]10;rgb:e0e0/e0e0/dfdf\x1b\\\x1b]11;rgb:1e1e/1e1e/2020\x1b\\\x1b[4;748;1100t\x1b[8;34;110t\x1b[?61;1;21;22;28c";
        assert!(answered(said.as_bytes()) && !answered(&said.as_bytes()[..said.len() - 4]));
        assert_eq!(read_answers(said), Answers { name: "VTE(8401)".into(), text: Some([0xe0, 0xe0, 0xdf]), background: Some([0x1e, 0x1e, 0x20]), cell: Some((10, 22)) });
        assert_eq!(read_answers("\x1b[?1;2c"), Answers::default());
    }


    /// The read loop over a pipe, as `ask` reads the terminal: what is typed
    /// while the answer comes ends in `typed::take`, in order, and no answer
    /// text with it. One test, because the kept keys are shared by the process.
    #[cfg(unix)]
    #[test]
    fn keys_typed_while_the_answer_comes_are_kept_by_the_read_loop() {
        use crate::typed::{take, Typed};
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let key = |c: char| Typed::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        let pipe = || {
            let mut fds = [0i32; 2];
            // SAFETY: two descriptors are written to the array.
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
            (fds[0], fds[1])
        };
        let write = |fd: i32, bytes: &[u8]| {
            // SAFETY: the slice is as long as it is said to be; a pipe takes this much at once.
            assert_eq!(unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) }, bytes.len() as isize);
        };
        let close = |(read, write): (i32, i32)| {
            // SAFETY: both were opened above and are closed once.
            unsafe { libc::close(read); libc::close(write) };
        };
        let far = || Instant::now() + Duration::from_secs(30);
        let _ = take();

        // Keys before and after, the reply split over two writes by a second thread.
        let fds = pipe();
        write(fds.1, b"ab\x1bP>|VTE(8401)\x1b\\\x1b[4;748;1100t\x1b[8;34;110t");
        let late = std::thread::spawn(move || write(fds.1, b"c\x1b[A\x1b[?61;1c"));
        let said = collect(fds.0, far());
        late.join().unwrap();
        let answers = settle(&said);
        assert_eq!((answers.name.as_str(), answers.cell), ("VTE(8401)", Some((10, 22))));
        let kept = take();
        assert_eq!(kept[..3], [key('a'), key('b'), key('c')]);
        assert_eq!((kept.len(), kept[3].clone()), (4, Typed::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE))));
        assert!(take().is_empty(), "given once");
        close(fds);

        // A lone Escape just before the reply.
        let fds = pipe();
        write(fds.1, b"\x1b\x1b[?61c");
        let answers = settle(&collect(fds.0, far()));
        assert_eq!(answers, Answers::default());
        assert_eq!(take(), [Typed::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))]);
        close(fds);

        // A reply that stops half way at the deadline: keys kept, no answer text kept.
        let fds = pipe();
        write(fds.1, b"q\x1bP>|VT");
        let said = collect(fds.0, Instant::now() + Duration::from_millis(100));
        assert_eq!(settle(&said).cell, None);
        assert_eq!(take(), [key('q')]);
        close(fds);

        // A paste during the question is one piece, whatever it holds, and the
        // loop waits for its end before it takes the reply as whole.
        let fds = pipe();
        write(fds.1, b"\x1b[200~x\x1b[8;1000;1000t\r:y\x1b[?1c");
        let late = std::thread::spawn(move || write(fds.1, b"\x1b[201~z\x1b[?61c"));
        let said = collect(fds.0, far());
        late.join().unwrap();
        assert_eq!(settle(&said), Answers::default());
        assert_eq!(take(), [Typed::Paste("x\x1b[8;1000;1000t\r:y\x1b[?1c".into()), key('z')]);
        close(fds);

        // The reply is whole but a paste is still open: the loop reads on, to the paste's end.
        // The second write comes after a pause, so a loop that stops at the reply misses it.
        let fds = pipe();
        write(fds.1, b"\x1b[?61c\x1b[200~ab");
        let late = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            write(fds.1, b"cd\x1b[201~z");
        });
        let said = collect(fds.0, far());
        late.join().unwrap();
        assert_eq!(settle(&said), Answers::default());
        assert_eq!(take(), [Typed::Paste("abcd".into()), key('z')]);
        close(fds);

        // The same with no end before the deadline: what came is a paste.
        let fds = pipe();
        write(fds.1, b"\x1b[?61c\x1b[200~ab");
        let said = collect(fds.0, Instant::now() + Duration::from_millis(100));
        assert_eq!(settle(&said), Answers::default());
        assert_eq!(take(), [Typed::Paste("ab".into())]);
        close(fds);
    }

    #[test]
    fn terminfo_colors_are_read_from_the_compiled_entry() {
        let mut entry = vec![0x1A, 0x01, 4, 0, 1, 0, 14, 0, 0, 0, 0, 0];
        entry.extend(b"abc\0");
        entry.push(0);
        entry.push(0);
        entry.extend([0xFF, 0xFF].repeat(13));
        assert_eq!(parse_colors(&entry), None, "no byte for the 14th number: entry cut short");
        entry.extend([0xFF, 0xFF]);
        assert_eq!(parse_colors(&entry), Some(false), "colors absent");
        let n = entry.len();
        entry[n - 2] = 8;
        entry[n - 1] = 0;
        assert_eq!(parse_colors(&entry), Some(true), "colors#8");
        assert_eq!(parse_colors(b"nonsense"), None);
    }

    #[test]
    fn colors_follow_the_terminal_and_no_color() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string()).unwrap_or_default();
        assert_eq!(colors("", None, env(&[("TERM", "xterm-256color"), ("NO_COLOR", "1")])), None);
        assert_eq!(colors("", None, env(&[("TERM", "xterm-256color")])), Some(Depth::Indexed));
        assert_eq!(colors("VTE(8401)", None, env(&[("TERM", "xterm-256color")])), Some(Depth::True), "over ssh, without COLORTERM");
        assert_eq!(colors("VTE(8401)", Some("bpaste,RGB,title"), env(&[("TERM", "tmux-256color")])), Some(Depth::True));
        assert_eq!(colors("VTE(8401)", Some("bpaste"), env(&[("TERM", "tmux-256color"), ("COLORTERM", "truecolor")])), Some(Depth::Indexed), "tmux cuts it to 256 itself");
    }

    #[test]
    fn only_a_terminal_that_draws_octants_gets_them() {
        assert_eq!(shapes("VTE(8401)"), Shapes::Octants);
        assert_eq!(shapes("VTE(7600)"), Shapes::Quadrants);
        assert_eq!(shapes("XTerm(411)"), Shapes::Quadrants);
    }
}
