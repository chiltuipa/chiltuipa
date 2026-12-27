//! Measures what many small covers cost: bytes written to the terminal and time to make them,
//! for kitty, sixel, iTerm2 and block characters. Usage: covers_measure FOLDER_WITH_JPEGS [COUNT]
// The measurement sets a font size without asking the terminal, which `from_query_stdio` would.
#![allow(deprecated)]
use chiltuipa::art::{make, Kind, Wish};
use chiltuipa::cells::{Depth, Shapes};
use ratatui::{backend::CrosstermBackend, layout::Rect, Terminal};
use ratatui_image::picker::{Picker, ProtocolType};
use std::time::Instant;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
struct Count(Arc<AtomicUsize>);
impl std::io::Write for Count { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0.fetch_add(b.len(), Ordering::SeqCst); Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("folder with jpegs");
    let count: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(40);
    let mut paths: Vec<String> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path().to_string_lossy().into_owned()).filter(|p| p.ends_with(".jpg")).collect();
    paths.sort();
    assert!(!paths.is_empty());
    let cell = (10u16, 20u16);
    println!("{count} covers, cell {}x{} px; bytes are what one frame writes to the terminal", cell.0, cell.1);
    println!("{:<8} {:>7} {:>10} {:>10} {:>12} {:>12} {:>12}", "kind", "cover", "make ms/ea", "paint ms", "1st frame B", "same again B", "scrolled B");
    for (name, ty) in [("kitty", Some(ProtocolType::Kitty)), ("sixel", Some(ProtocolType::Sixel)), ("iterm2", Some(ProtocolType::Iterm2)), ("blocks", None)] {
        for (cols, rows) in [(10u16, 5u16), (16, 8), (20, 10)] {
            let kind = match ty {
                Some(t) => { let mut p = Picker::from_fontsize(ratatui_image::FontSize::new(cell.0, cell.1)); p.set_protocol_type(t); Kind::Pictures(Box::new(p)) }
                None => Kind::Cells { shapes: Shapes::Octants, depth: Depth::True, cell },
            };
            let t0 = Instant::now();
            let pics: Vec<_> = (0..count).map(|i| {
                let wish = Wish { path: paths[i % paths.len()].clone(), columns: cols, rows };
                make(&kind, &wish)
            }).collect();
            let made = t0.elapsed().as_secs_f64() * 1000.0 / count as f64;
            let per = usize::from((200 / (cols + 1)).max(1));
            let (w, h) = (200u16, (rows + 2) * 4);
            let n = Arc::new(AtomicUsize::new(0));
            let mut term = Terminal::with_options(CrosstermBackend::new(Count(n.clone())), ratatui::TerminalOptions { viewport: ratatui::Viewport::Fixed(Rect::new(0, 0, w, h)) }).unwrap();
            let frame = |shift: usize, term: &mut Terminal<CrosstermBackend<Count>>| -> (usize, f64) {
                n.store(0, Ordering::SeqCst);
                let t = Instant::now();
                term.draw(|f| {
                    for (i, p) in pics.iter().enumerate() {
                        let (Some(p), col, row) = (p.as_ref(), (i + shift) % per, (i + shift) / per) else { continue };
                        if row >= 4 { continue; }
                        let area = Rect::new(col as u16 * (cols + 1), row as u16 * (rows + 2), cols, rows);
                        p.draw(area, f.buffer_mut());
                    }
                }).unwrap();
                (n.load(Ordering::SeqCst), t.elapsed().as_secs_f64() * 1000.0)
            };
            let (first, paint) = frame(0, &mut term);
            let (same, _) = frame(0, &mut term);
            let (scrolled, _) = frame(1, &mut term);
            println!("{name:<8} {cols:>3}x{rows:<3} {made:>10.1} {paint:>10.1} {first:>12} {same:>12} {scrolled:>12}");
        }
    }
}
