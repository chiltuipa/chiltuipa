use super::*;
use chilpa_serverlist::Row;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

fn fit(text: &str, width: usize) -> String {
    let cut: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(width)
        .collect();
    format!("{cut:<width$}")
}

fn looks() -> Looks {
    Looks {
        accent: Style::new(),
        dim: Style::new(),
        chosen: Style::new(),
    }
}

fn row(id: i64, name: &str, text: &str, marks: &str) -> Row {
    Row {
        id,
        enabled: true,
        name: name.into(),
        text: text.into(),
        marks: marks.into(),
    }
}

fn screen(model: &Model, width: u16, height: u16) -> (Vec<String>, Option<(u16, u16)>) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| {
            draw(frame, frame.area(), model, &looks(), fit);
        })
        .unwrap();
    let cursor = terminal.get_cursor_position().ok().map(|p| (p.x, p.y));
    let buffer = terminal.backend().buffer().clone();
    let lines = (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect();
    (lines, cursor)
}

fn model(rows: Vec<Row>) -> Model {
    let mut m = Model::new(&[]);
    m.rows = rows;
    m
}

#[test]
fn the_list_shows_each_server_on_two_lines_with_the_cursor_on_the_selected_name() {
    let mut m = model(vec![
        row(1, "Home", "Navidrome · https://h.example · 3 tracks", ""),
        row(
            2,
            "Away",
            "Jellyfin · https://a.example · does not answer",
            "does not answer",
        ),
    ]);
    m.at = 1;
    let (lines, cursor) = screen(&m, 70, 9);
    let marks = "does not answer";
    let away = format!("> {:<w$}  {marks}", "Away", w = 70 - 5 - marks.len());
    assert_eq!(
        lines,
        vec![
            " Music servers",
            " ↑↓ move · a add · s sync · d turn off or on · x remove · Esc close",
            "  Home",
            "    Navidrome · https://h.example · 3 tracks",
            &away,
            "    Jellyfin · https://a.example · does not answer",
            "",
            "",
            "",
        ]
        .into_iter()
        .map(|l: &str| l
            .chars()
            .take(70)
            .collect::<String>()
            .trim_end()
            .to_string())
        .collect::<Vec<_>>()
    );
    assert_eq!(cursor, Some((2, 4)));
}

#[test]
fn the_list_scrolls_to_keep_the_cursor_row_in_view_with_two_and_three_line_rows() {
    let rows: Vec<Row> = (0..6)
        .map(|i| {
            row(
                i,
                &format!("S{i}"),
                if i % 2 == 0 {
                    "short"
                } else {
                    "a long text that has to wrap over more lines than one"
                },
                "",
            )
        })
        .collect();
    let mut m = model(rows);
    for at in 0..6 {
        m.at = at;
        let (lines, cursor) = screen(&m, 24, 8);
        let (_, y) = cursor.expect("a cursor");
        assert!(
            lines[usize::from(y)].starts_with(&format!("> S{at}")),
            "{at}: {lines:?}"
        );
    }
}

#[test]
fn the_removal_question_wraps_and_is_never_cut() {
    let mut m = model(vec![row(1, "Home", "x", "")]);
    m.mode = Some(Mode::Remove(
        1,
        "Remove \"Home\"? These leave the library: tracks 12. y removes, any other key keeps it."
            .into(),
    ));
    let (lines, _) = screen(&m, 30, 9);
    assert_eq!(
        &lines[2..6],
        [
            " Remove \"Home\"? These leave",
            " the library: tracks 12. y",
            " removes, any other key keeps",
            " it."
        ]
    );
}

#[test]
fn the_password_is_drawn_as_dots_and_the_cursor_follows_the_field() {
    let mut m = model(vec![]);
    m.mode = Some(Mode::Setup);
    m.step.name = "signin".into();
    for c in "anna".chars() {
        m.input(Input::Char(c));
    }
    m.input(Input::Tab);
    for c in "hunter2".chars() {
        m.input(Input::Char(c));
    }
    let (lines, cursor) = screen(&m, 40, 8);
    assert_eq!(
        (lines[2].as_str(), lines[3].as_str()),
        (" User: anna", " Password: •••••••")
    );
    assert_eq!(cursor, Some((18, 3)));
    assert!(lines.iter().all(|l| !l.contains("hunter2")));
}

#[test]
fn a_long_address_shows_its_tail_and_the_library_choices_scroll() {
    let mut m = model(vec![]);
    m.mode = Some(Mode::Setup);
    m.step.name = "address".into();
    m.field = "https://very.long.example.invalid:4533/with/a/path".into();
    let (lines, cursor) = screen(&m, 30, 6);
    assert_eq!(lines[2], " Address of the server: a/path");
    assert_eq!(cursor, Some((29, 2)));
    let mut m = model(vec![]);
    m.mode = Some(Mode::Setup);
    m.step.name = "libraries".into();
    m.step.choices = (0..10)
        .map(|i| (i.to_string(), format!("Lib {i}"), String::new()))
        .collect();
    m.picked = vec![true; 10];
    m.picked[9] = false;
    m.choice = 9;
    let (lines, cursor) = screen(&m, 30, 6);
    assert_eq!(lines[5], "> [ ] Lib 9");
    assert_eq!(cursor.map(|c| c.1), Some(5));
}

#[test]
fn it_survives_a_window_of_twenty_by_eight() {
    let m = model(vec![row(
        1,
        "A very long server name indeed",
        "text text text text text text",
        "does not answer",
    )]);
    let (lines, cursor) = screen(&m, 20, 8);
    assert_eq!(lines.len(), 8);
    assert!(cursor.is_some());
}

#[test]
fn tail_window_and_wrap_edges() {
    assert_eq!(tail("abcdef", 3), "def");
    assert_eq!(tail("ab", 5), "ab");
    assert_eq!(tail("abc", 0), "");
    assert_eq!(window(&[2, 2, 2], 2, 4), 1);
    assert_eq!(window(&[3], 0, 1), 0);
    assert_eq!(window(&[], 0, 4), 0);
    assert_eq!(wrap("aa bb cc", 5), ["aa bb", "cc"]);
    assert_eq!(wrap("", 5), Vec::<String>::new());
    assert_eq!(wrap("toolongword", 3), ["toolongword"]);
}

#[test]
fn keys_map_and_chords_are_not_used() {
    use crossterm::event::KeyEvent;
    assert_eq!(
        input(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE)),
        Some(Input::Char('a'))
    );
    assert_eq!(
        input(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)),
        Some(Input::Char('A'))
    );
    assert_eq!(
        input(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)),
        None
    );
    assert_eq!(
        input(KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE)),
        None
    );
    assert_eq!(
        input(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
        Some(Input::Backspace)
    );
}

#[test]
fn every_line_knows_its_server_and_a_question_takes_the_cursor() {
    let mut m = model(vec![
        row(1, "Home", "Navidrome", ""),
        row(2, "Away", "Jellyfin", "off"),
    ]);
    let mut terminal = Terminal::new(TestBackend::new(60, 9)).unwrap();
    let mut said = None;
    terminal
        .draw(|frame| said = Some(draw(frame, frame.area(), &m, &looks(), fit)))
        .unwrap();
    assert_eq!(
        said,
        Some((
            Rect::new(0, 2, 60, 7),
            vec![Some(0), Some(0), Some(1), Some(1)]
        ))
    );
    m.at = 1;
    m.confirm_removal(
        2,
        r#"{"tracks":0,"albums":0,"plays":0,"playlists":0,"touched":0}"#,
    );
    let (lines, cursor) = screen(&m, 60, 9);
    assert_eq!(cursor, Some((1, 2)), "{lines:?}");
    assert!(lines[2].starts_with(" Remove \"Away\"?"), "{lines:?}");
}
