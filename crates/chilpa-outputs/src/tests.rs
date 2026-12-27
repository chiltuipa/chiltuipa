use super::*;

fn item(id: &str, fidelity: &str) -> Item {
    Item {
        id: id.into(),
        label: id.to_uppercase(),
        detail: "usb".into(),
        fidelity: fidelity.into(),
    }
}

fn groups() -> Vec<Group> {
    vec![
        Group {
            label: "ALSA".into(),
            present: true,
            missing: String::new(),
            fidelity: "exact".into(),
            caveat: String::new(),
            outputs: vec![item("a", "exact"), item("b", "exact")],
        },
        Group {
            label: "JACK".into(),
            present: false,
            missing: "jackd is not running".into(),
            fidelity: "depends".into(),
            caveat: String::new(),
            outputs: vec![],
        },
        Group {
            label: "PipeWire".into(),
            present: true,
            missing: String::new(),
            fidelity: "depends".into(),
            caveat: "shared with other programs".into(),
            outputs: vec![item("c", "depends")],
        },
    ]
}

fn page() -> Model {
    Model::new(groups(), "b".into(), ("B".into(), "ALSA · direct".into()))
}

#[test]
fn the_cursor_starts_on_the_output_in_use() {
    assert_eq!(page().current().unwrap().id, "b");
}

#[test]
fn enter_asks_to_use_the_output_and_moving_never_selects() {
    let mut p = page();
    assert_eq!(p.input(Input::Down), Request::Nothing);
    assert_eq!(p.current().unwrap().id, "c");
    assert_eq!(p.input(Input::Enter), Request::Use("c".into()));
    assert_eq!(p.input(Input::Esc), Request::Close);
}

#[test]
fn the_cursor_stays_on_outputs_between_the_ends() {
    let mut p = page();
    p.input(Input::Home);
    p.input(Input::Up);
    assert_eq!(p.current().unwrap().id, "a");
    p.input(Input::End);
    p.input(Input::Down);
    assert_eq!(p.current().unwrap().id, "c");
}

#[test]
fn the_page_repeats_what_the_engine_said_and_marks_in_words() {
    let mut p = page();
    let (lines, at) = p.lines(20);
    let row = |selected: bool, text: &str, marks: &str| Line::Row {
        selected,
        text: text.into(),
        marks: marks.into(),
    };
    assert_eq!(
        lines,
        vec![
            Line::Heading("ALSA (Chilpa says: exact)".into()),
            row(false, "A · usb [exact]", ""),
            row(true, "B · usb [exact]", "in use"),
            Line::Heading("JACK (not here: jackd is not running)".into()),
            Line::Heading("PipeWire (Chilpa says: depends)".into()),
            Line::Note("shared with other programs".into()),
            row(false, "C · usb [depends]", ""),
        ]
    );
    assert_eq!(at, Some(2));
    assert_eq!(p.summary(), "In use: B · ALSA · direct");
}

#[test]
fn a_short_window_keeps_the_cursor_row_in_view() {
    let mut p = page();
    p.input(Input::End);
    let (lines, at) = p.lines(3);
    assert_eq!(lines.len(), 3);
    assert!(matches!(
        lines[at.unwrap()],
        Line::Row { selected: true, .. }
    ));
}

#[test]
fn no_outputs_means_no_cursor_and_escape_still_closes() {
    let none = vec![Group {
        label: "ALSA".into(),
        present: true,
        missing: String::new(),
        fidelity: "exact".into(),
        caveat: String::new(),
        outputs: vec![],
    }];
    let mut p = Model::new(none, String::new(), Default::default());
    assert!(p.current().is_none());
    assert_eq!(p.input(Input::Enter), Request::Nothing);
    assert_eq!(p.input(Input::Esc), Request::Close);
    assert!(format!("{:?}", p.lines(5).0).contains("nothing is plugged"));
}

#[test]
fn an_update_keeps_the_cursor_on_the_same_output() {
    let mut p = page();
    p.input(Input::Down);
    let mut g = groups();
    g[0].outputs.remove(0);
    p.update(g, "c".into(), Default::default());
    assert_eq!(p.current().unwrap().id, "c");
}

#[test]
fn enter_on_an_empty_list_says_so() {
    let mut p = Model::new(vec![], String::new(), Default::default());
    assert_eq!(p.input(Input::Enter), Request::Nothing);
    assert_eq!(p.notice, "There is no output to use.");
}

#[test]
fn when_the_output_under_the_cursor_goes_away_the_cursor_moves_to_the_one_in_use_and_says_so() {
    let mut p = page();
    p.input(Input::Down);
    assert_eq!(p.current().unwrap().id, "c");
    let mut g = groups();
    g[2].outputs.clear();
    p.update(g, "b".into(), Default::default());
    assert_eq!(p.current().unwrap().id, "b");
    assert_eq!(
        p.notice,
        "The output you were on is gone; the cursor is now on \"B\"."
    );
    // Nothing is left to stand on.
    let mut q = page();
    q.update(vec![], String::new(), Default::default());
    assert!(q.current().is_none());
    assert_eq!(q.notice, "The output you were on is gone.");
}

#[test]
fn an_update_that_keeps_the_output_says_nothing() {
    let mut p = page();
    p.update(groups(), "b".into(), Default::default());
    assert_eq!(p.notice, "");
    assert_eq!(p.current().unwrap().id, "b");
}
