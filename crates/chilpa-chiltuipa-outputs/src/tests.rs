use super::*;

fn item(id: &str, fidelity: &str) -> Item {
    Item { id: id.into(), label: id.to_uppercase(), detail: "usb".into(), fidelity: fidelity.into() }
}

fn groups() -> Vec<Group> {
    vec![
        Group { label: "ALSA".into(), present: true, missing: String::new(), fidelity: "exact".into(), caveat: String::new(), outputs: vec![item("a", "exact"), item("b", "exact")] },
        Group { label: "JACK".into(), present: false, missing: "jackd is not running".into(), fidelity: "depends".into(), caveat: String::new(), outputs: vec![] },
        Group { label: "PipeWire".into(), present: true, missing: String::new(), fidelity: "depends".into(), caveat: "shared with other programs".into(), outputs: vec![item("c", "depends")] },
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
    let row = |selected: bool, text: &str, marks: &str| Line::Row { selected, text: text.into(), marks: marks.into() };
    assert_eq!(
        lines,
        vec![
            Line::Heading("ALSA: unchanged (bit-perfect)".into()),
            row(false, "A · usb · unchanged (bit-perfect)", ""),
            row(true, "B · usb · unchanged (bit-perfect)", "in use"),
            Line::Heading("JACK (not here: jackd is not running)".into()),
            Line::Heading("PipeWire: unchanged when exclusive".into()),
            Line::Note("shared with other programs".into()),
            row(false, "C · usb · unchanged when exclusive", ""),
        ]
    );
    assert_eq!(at, Some(2));
    assert_eq!(p.summary(), "In use: B · ALSA · direct");
}

#[test]
fn each_word_of_the_engine_has_plain_words_and_an_unknown_one_says_nothing() {
    assert_eq!(fidelity_words("never"), "may be converted");
    assert_eq!((fidelity_words(""), fidelity_words("perhaps")), (String::new(), String::new()));
    let stack = |fidelity: &str| Group { label: "Pulse".into(), present: true, missing: String::new(), fidelity: fidelity.into(), caveat: String::new(), outputs: vec![item("d", fidelity)] };
    let shown = |fidelity: &str| Model::new(vec![stack(fidelity)], String::new(), Default::default()).lines(5).0;
    let row = |text: &str| Line::Row { selected: true, text: text.into(), marks: String::new() };
    assert_eq!(shown("never"), [Line::Heading("Pulse: may be converted".into()), row("D · usb · may be converted")]);
    // Not listed yet: the stack and its output stand there without a promise and without a denial.
    assert_eq!(shown(""), [Line::Heading("Pulse".into()), row("D · usb")]);
}

#[test]
fn a_short_window_keeps_the_cursor_row_in_view() {
    let mut p = page();
    p.input(Input::End);
    let (lines, at) = p.lines(3);
    assert_eq!(lines.len(), 3);
    assert!(matches!(lines[at.unwrap()], Line::Row { selected: true, .. }));
}

#[test]
fn no_outputs_means_no_cursor_and_escape_still_closes() {
    let none = vec![Group { label: "ALSA".into(), present: true, missing: String::new(), fidelity: "exact".into(), caveat: String::new(), outputs: vec![] }];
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
fn cast_json_groups_speakers_below_local_and_marks_unavailable_or_in_use() {
    let raw = serde_json::json!({
        "entries": [
            {"act": "local", "text": "USB DAC", "checked": false},
            {"separator": true},
            {"text": "Chromecast", "note": true},
            {"text": "No devices found", "note": true},
            {"separator": true},
            {"text": "DLNA / UPnP", "note": true},
            {"act": "connect", "protocol": "upnp", "id": "uuid:sonos-1", "text": "Sonos Move", "detail": "Playing", "checked": true},
            {"act": "connect", "protocol": "upnp", "id": "uuid:vanished", "text": "Kitchen", "detail": "Model X · Unavailable", "checked": false},
            {"act": "address", "text": "Not listed?"},
            {"separator": true},
            {"act": "discover", "text": "Search"}
        ],
        "searching": false,
        "active": true,
        "name": "Sonos Move",
        "protocol": "DLNA / UPnP",
        "state": "Playing",
        "error": ""
    })
    .to_string();
    let cast = read_cast_json(&raw, false);
    assert!(cast.active);
    assert_eq!(cast.chosen_id, "cast:upnp:uuid:sonos-1");
    assert_eq!(cast.groups.len(), 2);
    assert_eq!(cast.groups[0].outputs.len(), 0);
    assert_eq!(cast.groups[0].caveat, "No devices found");
    assert_eq!(cast.groups[1].outputs[0].label, "Sonos Move");
    assert_eq!(cast.groups[1].outputs[1].detail, "Model X · Unavailable");

    let combined = combine_groups(groups(), &cast);
    let mut model = Model::new(combined, cast.chosen_id.clone(), cast_route(&cast));
    assert_eq!(model.summary(), "In use: Sonos Move · DLNA / UPnP · Playing");
    let (lines, _) = model.lines(30);
    assert!(lines.contains(&Line::Heading("DLNA / UPnP".into())));
    assert!(lines.contains(&Line::Row { selected: true, text: "Sonos Move · Playing".into(), marks: "in use".into() }));
    assert!(lines.contains(&Line::Row { selected: false, text: "Kitchen · Model X · Unavailable".into(), marks: String::new() }));
}

#[test]
fn name_lookup_handles_found_doubled_and_unknown_sentences() {
    let sp = |p: &str, id: &str, label: &str| Item { id: speaker_id(p, id), label: label.into(), detail: String::new(), fidelity: String::new() };
    let all = vec![
        Group { label: "ALSA".into(), present: true, missing: String::new(), fidelity: "exact".into(), caveat: String::new(), outputs: vec![item("hw:0", "exact")] },
        Group { label: "Chromecast".into(), present: true, missing: String::new(), fidelity: String::new(), caveat: String::new(), outputs: vec![sp("chromecast", "cc-1", "Living Room")] },
        Group { label: "UPnP / DLNA".into(), present: true, missing: String::new(), fidelity: String::new(), caveat: String::new(), outputs: vec![sp("dlna", "uuid:1", "Sonos Move"), sp("dlna", "uuid:2", "Living Room")] },
    ];
    assert_eq!(match_name(&all, "\"Sonos Move\""), NameMatch::Found(sp("dlna", "uuid:1", "Sonos Move")));
    let doubled = match_name(&all, "Living Room");
    let err = name_error_sentence("Living Room", &doubled);
    assert!(err.contains("more than one"));
    assert!(err.contains("Living Room (Chromecast)"));
    assert!(err.contains("Living Room (UPnP / DLNA)"));
    assert!(err.contains("Sonos Move"));

    let missing = match_name(&all, "Attic");
    let err = name_error_sentence("Attic", &missing);
    assert!(err.contains("No output named \"Attic\""));
    assert!(err.contains("Sonos Move"));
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
    assert_eq!(p.notice, "The output you were on is gone; the cursor is now on \"B\".");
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
