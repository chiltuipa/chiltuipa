use super::*;
use chilpa_chiltuipa_radio::Station;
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
    Station { name: name.into(), url: url.into(), country: String::new(), genre: String::new(), logo: String::new(), public: false }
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
        mode: Mode::SearchForm { name: "jazz", country: "", genre: "ambient", field: 0, at: 4 },
        stations: &[],
        cursor: 0,
        top: 0,
        active_url: None,
        reader: false,
        directory_host: "example",
    };
    let (lines, cursor, _) = screen(&view, 60, 10);
    let (x, y) = cursor.expect("cursor in the field");
    // Longest label is "Kind / tag:" (11 cols), plus "> " (2 cols) and " " (1 col) = 14 cols.
    assert_eq!(x, 14 + 4, "prefix is 14 columns: {}", lines[usize::from(y)]);

    let genre_view = View {
        mode: Mode::SearchForm { name: "", country: "", genre: "ambient", field: 2, at: 7 },
        ..view
    };
    let (_, cursor2, _) = screen(&genre_view, 60, 10);
    let (x2, _) = cursor2.expect("cursor in the genre field");
    assert_eq!(x2, 14 + 7);
}

#[test]
fn search_results_return_the_list_below_the_header_and_show_host() {
    let rows = [Station {
        name: "One".into(),
        url: "https://one.example/live".into(),
        country: "US".into(),
        genre: "jazz".into(),
        logo: String::new(),
        public: true,
    }];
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
    let (lines, _, list) = screen(&view, 80, 10);
    assert!(list.y >= 2, "header line shifts the list: {list:?}");
    let joined = lines.join("\n");
    assert!(joined.contains("one.example"), "host missing from search row: {joined}");
}

#[test]
fn empty_list_wraps_and_sets_cursor_and_reader_scrolls_by_page() {
    let view = View {
        title: "Radio · Saved stations",
        notice: "",
        question: "",
        asking: false,
        mode: Mode::List,
        stations: &[],
        cursor: 0,
        top: 0,
        active_url: None,
        reader: true,
        directory_host: "example",
    };
    let (lines, cursor, list) = screen(&view, 60, 8);
    let joined = lines.join("\n");
    assert!(joined.contains("or s to search."), "wrapped empty message truncated: {joined}");
    assert_eq!(cursor, Some((list.x, list.y)));

    // Page-wise scrolling in screen-reader mode.
    assert_eq!(list_top(0, 0, 10, 4, true), 0);
    assert_eq!(list_top(3, 0, 10, 4, true), 0);
    assert_eq!(list_top(4, 0, 10, 4, true), 4);
    assert_eq!(list_top(9, 4, 10, 4, true), 8);
}
