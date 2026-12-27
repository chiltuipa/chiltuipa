use super::*;
use chilpa_radio::Station;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn fit(text: &str, width: usize) -> String {
    let cut: String = text.chars().filter(|c| !c.is_control()).take(width).collect();
    format!("{cut:<width$}")
}

fn looks() -> Looks {
    Looks { accent: Style::new(), dim: Style::new(), chosen: Style::new() }
}

fn station(name: &str, url: &str) -> Station {
    Station { name: name.into(), url: url.into(), country: String::new(), genre: String::new() }
}

fn screen(view: &View<'_>, width: u16, height: u16) -> (Vec<String>, Option<(u16, u16)>, Rect) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    let mut list = Rect::default();
    terminal.draw(|frame| { list = draw(frame, frame.area(), view, &looks(), fit); }).unwrap();
    let cursor = terminal.get_cursor_position().ok().map(|p| (p.x, p.y));
    let buffer = terminal.backend().buffer().clone();
    let lines = (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>().trim_end().to_string()).collect();
    (lines, cursor, list)
}

#[test]
fn the_playing_station_is_named_in_words_when_a_reader_is_on() {
    let stations = [station("Harbor FM", "https://harbor.example/live")];
    let view = View {
        title: "Radio · Saved stations",
        notice: "",
        question: "",
        asking: false,
        mode: Mode::List,
        stations: &stations,
        cursor: 0,
        top: 0,
        active_url: Some("https://harbor.example/live"),
        reader: true,
        directory_host: "de1.api.radio-browser.info",
    };
    let (lines, _, _) = screen(&view, 60, 8);
    let joined = lines.join("\n");
    assert!(joined.contains("Playing"), "{joined}");
    assert!(!joined.contains('▶'), "{joined}");
}

#[test]
fn search_form_cursor_sits_on_the_typed_text() {
    let view = View {
        title: "Radio · Directory search",
        notice: "",
        question: "",
        asking: false,
        mode: Mode::SearchForm { name: "jazz", country: "", genre: "", field: 0, at: 4 },
        stations: &[],
        cursor: 0,
        top: 0,
        active_url: None,
        reader: false,
        directory_host: "example",
    };
    let (_, cursor, _) = screen(&view, 60, 10);
    let (x, _) = cursor.expect("cursor in the field");
    assert_eq!(x, 13 + 4, "prefix is 13 columns");
}

#[test]
fn search_results_return_the_list_below_the_header() {
    let rows = [station("One", "https://one.example/live")];
    let view = View {
        title: "Radio · Directory search",
        notice: "",
        question: "",
        asking: false,
        mode: Mode::SearchResults { head: " Radio Browser (example) · jazz", rows: &rows, cursor: 0, top: 0, busy: false },
        stations: &[],
        cursor: 0,
        top: 0,
        active_url: None,
        reader: false,
        directory_host: "example",
    };
    let (_, _, list) = screen(&view, 60, 10);
    assert!(list.y >= 2, "header line shifts the list: {list:?}");
}
