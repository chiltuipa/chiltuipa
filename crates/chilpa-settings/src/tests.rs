use super::*;

fn entry(section: &str, group: &str, key: &str, kind: Kind, value: &str, values: &[&str]) -> Entry {
    Entry {
        section: section.into(),
        place: format!("{section} › {group}"),
        group: group.into(),
        key: key.into(),
        title: key.into(),
        description: format!("what {key} does"),
        action: String::new(),
        kind,
        caution: caution(section, key, ""),
        value: value.into(),
        options: values.iter().map(|v| v.to_uppercase()).collect(),
        values: values.iter().map(|v| v.to_string()).collect(),
    }
}

fn model() -> Model {
    Model::new(vec![
        entry(
            "library",
            "Scan",
            "library.watch",
            Kind::Toggle,
            "false",
            &[],
        ),
        entry("library", "Scan", "library.rescan", Kind::Button, "", &[]),
        entry(
            "audio",
            "Output",
            "audio.dsdMode",
            Kind::Choice,
            "pcm",
            &["native", "dop", "pcm"],
        ),
        entry(
            "audio",
            "Output",
            "audio.exclusive",
            Kind::Toggle,
            "false",
            &[],
        ),
        entry(
            "appearance",
            "Window",
            "appearance.interfaceSize",
            Kind::Choice,
            "m",
            &["s", "m"],
        ),
        entry("library", "Scan", "library.level", Kind::Slider, "98", &[]),
        entry("library", "Scan", "library.name", Kind::Fixed, "x", &[]),
    ])
}

fn set(key: &str, value: &str) -> Request {
    Request::Set {
        key: key.into(),
        value: value.into(),
    }
}

#[test]
fn a_plain_toggle_is_changed_at_once_and_a_playback_one_only_after_y() {
    let mut m = model();
    assert_eq!(m.input(Input::Enter), set("library.watch", "true"));
    m.input(Input::End);
    m.input(Input::Up);
    m.input(Input::Up);
    m.input(Input::Up);
    assert_eq!(m.current().unwrap().key, "audio.exclusive");
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.mode(), Mode::Ask);
    assert!(
        m.question().unwrap().contains("audio.exclusive") && m.question().unwrap().contains("On")
    );
    assert_eq!(m.input(Input::Char('y')), set("audio.exclusive", "true"));
    assert_eq!(m.mode(), Mode::List);
}

#[test]
fn any_other_key_than_y_leaves_the_setting_alone() {
    for key in [Input::Enter, Input::Esc, Input::Char('n'), Input::Right] {
        let mut m = model();
        m.input(Input::Down);
        m.input(Input::Down);
        assert_eq!(m.input(Input::Enter), Request::Nothing);
        assert_eq!(m.input(key), Request::Nothing);
        assert_eq!(m.mode(), Mode::List);
        assert!(m.question().is_none());
        assert!(!m.notice.is_empty());
    }
}

#[test]
fn a_button_always_asks_and_runs_only_after_y() {
    let mut m = model();
    m.input(Input::Down);
    assert_eq!(m.input(Input::Left), Request::Nothing);
    assert_eq!(m.mode(), Mode::List);
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.mode(), Mode::Ask);
    assert_eq!(
        m.input(Input::Char('y')),
        Request::Maintain {
            key: "library.rescan".into()
        }
    );
}

#[test]
fn choices_wrap_both_ways_and_a_restart_key_asks_and_says_so() {
    let mut m = model();
    m.input(Input::Down);
    m.input(Input::Down);
    assert_eq!(m.input(Input::Right), Request::Nothing);
    assert_eq!(m.input(Input::Char('y')), set("audio.dsdMode", "native"));
    m.input(Input::Down);
    m.input(Input::Down);
    assert_eq!(m.input(Input::Left), Request::Nothing);
    assert!(m
        .question()
        .unwrap()
        .contains("next time the program starts"));
    assert_eq!(
        m.input(Input::Char('y')),
        set("appearance.interfaceSize", "s")
    );
}

#[test]
fn a_slider_moves_by_five_and_stays_between_0_and_100() {
    let mut m = model();
    m.input(Input::End);
    m.input(Input::Up);
    assert_eq!(m.current().unwrap().key, "library.level");
    assert_eq!(m.input(Input::Right), set("library.level", "100"));
    assert_eq!(m.input(Input::Left), set("library.level", "93"));
}

#[test]
fn a_fixed_row_says_so_and_asks_for_nothing() {
    let mut m = model();
    m.input(Input::End);
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.mode(), Mode::List);
    assert!(!m.notice.is_empty());
}

#[test]
fn search_shows_the_found_keys_in_order_and_escape_shows_all_again() {
    let mut m = model();
    assert_eq!(m.input(Input::Char('/')), Request::Nothing);
    assert_eq!(m.mode(), Mode::Search);
    assert_eq!(m.input(Input::Char('d')), Request::Search("d".into()));
    m.found(&[
        "audio.exclusive".into(),
        "audio.dsdMode".into(),
        "not.a.key".into(),
    ]);
    assert_eq!(m.count(), 2);
    assert_eq!(m.current().unwrap().key, "audio.exclusive");
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.mode(), Mode::List);
    assert_eq!(m.input(Input::Esc), Request::Search(String::new()));
    m.found(&[]);
    assert_eq!(m.count(), 7);
    assert_eq!(m.input(Input::Esc), Request::Close);
}

#[test]
fn the_cursor_row_is_always_in_the_lines_and_headings_are_not_rows() {
    let mut m = model();
    for room in [1, 2, 3, 5, 20] {
        m.input(Input::Home);
        for _ in 0..m.count() {
            let (lines, at) = m.lines(room);
            assert!(lines.len() <= room);
            let at = at.expect("cursor row shown");
            assert!(
                matches!(&lines[at], Line::Row { selected: true, .. }),
                "room {room}: {lines:?}"
            );
            m.input(Input::Down);
        }
    }
    let (lines, _) = m.lines(20);
    assert!(matches!(&lines[0], Line::Heading(h) if h == "library › Scan"));
}

#[test]
fn every_kind_of_row_says_what_it_is_without_colour() {
    let mut m = model();
    let (lines, _) = m.lines(20);
    let marks: Vec<&str> = lines
        .iter()
        .filter_map(|l| {
            if let Line::Row { marks, .. } = l {
                Some(marks.as_str())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        marks,
        ["", "button", "playback", "playback", "restart", "", "fixed"]
    );
}

#[test]
fn unmapped_keys_do_not_exist_here_but_space_and_backspace_change_nothing() {
    let mut m = model();
    assert_eq!(m.input(Input::Char(' ')), Request::Nothing);
    assert_eq!(m.input(Input::Backspace), Request::Nothing);
    assert_eq!(m.mode(), Mode::List);
}

#[test]
fn the_wide_switches_ask_first_and_every_listed_key_is_in_the_schema() {
    for key in [
        "library.ratings",
        "library.protect",
        "integrations.offline",
        "integrations.proxy.enabled",
        "appearance.renderer",
        "appearance.interfaceSize",
        "appearance.gpu",
        "appearance.font",
    ] {
        let known = chilpa_api::settings_schema::SECTIONS
            .iter()
            .flat_map(|s| s.groups.iter())
            .flat_map(|g| g.settings.iter())
            .any(|s| s.key == key);
        assert!(known, "{key} is not in the schema any more");
    }
    assert_eq!(caution("library", "library.ratings", ""), Caution::Wide);
    assert_eq!(
        caution("appearance", "appearance.font", ""),
        Caution::Restart
    );
    assert_eq!(
        caution(
            "x",
            "some.other",
            "Takes effect the next time Chilpa starts."
        ),
        Caution::Restart
    );
    let mut m = Model::new(vec![entry(
        "library",
        "Show",
        "library.ratings",
        Kind::Toggle,
        "true",
        &[],
    )]);
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.mode(), Mode::Ask);
    assert!(m.question().unwrap().contains("whole program"));
}

#[test]
fn a_button_question_names_the_verb_and_the_instruction_comes_before_the_description() {
    let mut m = Model::new(vec![Entry {
        action: "Disconnect".into(),
        ..entry(
            "integrations",
            "Discogs",
            "integrations.discogs.account",
            Kind::Button,
            "",
            &[],
        )
    }]);
    m.input(Input::Enter);
    let q = m.question().unwrap();
    assert!(q.starts_with("Disconnect \""), "{q}");
    assert!(q.find("Press y").unwrap() < q.find("what integrations").unwrap());
}

#[test]
fn the_search_text_has_a_limit() {
    let mut m = model();
    m.input(Input::Char('/'));
    for _ in 0..500 {
        m.input(Input::Char('a'));
    }
    assert_eq!(m.query().chars().count(), 80);
}

#[test]
fn a_key_that_is_shown_only_is_never_drawn() {
    let secret = "ghp_x7Kq9TzR2mVb4LpW8sNd3HfY6cJa1EuO5gXi";
    let mut e = entry(
        "integrations",
        "GNU FM",
        "integrations.gnufm.key",
        Kind::Fixed,
        secret,
        &[],
    );
    assert_eq!(e.shown(), "set");
    let mut m = Model::new(vec![e.clone()]);
    let (lines, _) = m.lines(5);
    let text = format!(
        "{lines:?} {:?} {}",
        m.current().unwrap().detail(),
        m.current().unwrap().shown()
    );
    assert!(!text.contains(secret) && !text.contains("x7Kq9"), "{text}");
    e.value = String::new();
    assert_eq!(e.shown(), "not set");
}

#[test]
fn left_on_a_toggle_does_nothing_but_right_and_enter_switch_it() {
    let mut m = model();
    assert_eq!(m.current().unwrap().key, "library.watch");
    assert_eq!(m.input(Input::Left), Request::Nothing);
    assert_eq!(m.mode(), Mode::List);
    assert_eq!(m.input(Input::Right), set("library.watch", "true"));
    assert!(m
        .current()
        .unwrap()
        .detail()
        .iter()
        .any(|l| l.contains("Left does nothing")));
}

#[test]
fn a_search_that_finds_nothing_leaves_no_rows_and_says_so() {
    let mut m = model();
    m.input(Input::Char('/'));
    m.input(Input::Char('z'));
    m.found(&[]);
    assert_eq!(m.count(), 0);
    assert!(m.current().is_none());
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(nothing_found(), "No setting matches.");
    assert_eq!(m.input(Input::Right), Request::Nothing);
}

#[test]
fn the_line_after_a_change_says_changed_only_when_it_reads_back_as_asked() {
    assert_eq!(
        saved_notice("Gapless", "true", false, Some(("true", "On"))),
        "Changed \"Gapless\"."
    );
    assert_eq!(
        saved_notice("Gapless", "true", false, Some(("false", "Off"))),
        "Not saved: \"Gapless\" is still \"Off\"."
    );
    assert_eq!(
        saved_notice("Gapless", "true", false, None),
        "Not saved: \"Gapless\"."
    );
    assert!(saved_notice("Gapless", "true", true, Some(("true", "On")))
        .contains("cannot be changed in the terminal"));
}
