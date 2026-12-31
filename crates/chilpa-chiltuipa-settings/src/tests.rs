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
        held: None,
    }
}

fn model() -> Model {
    Model::new(vec![
        entry("library", "Scan", "library.watch", Kind::Toggle, "false", &[]),
        entry("library", "Scan", "library.rescan", Kind::Button, "", &[]),
        entry("audio", "Output", "audio.dsdMode", Kind::Choice, "pcm", &["native", "dop", "pcm"]),
        entry("audio", "Output", "audio.exclusive", Kind::Toggle, "false", &[]),
        entry("appearance", "Window", "appearance.interfaceSize", Kind::Choice, "m", &["s", "m"]),
        entry("library", "Scan", "library.level", Kind::Slider, "98", &[]),
        entry("library", "Scan", "library.name", Kind::Fixed, "x", &[]),
    ])
}

fn set(key: &str, value: &str) -> Request {
    Request::Set { key: key.into(), value: value.into() }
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
    assert!(m.question().unwrap().contains("audio.exclusive") && m.question().unwrap().contains("On"));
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
    assert_eq!(m.input(Input::Char('y')), Request::Maintain { key: "library.rescan".into() });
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
    assert!(m.question().unwrap().contains("next time the program starts"));
    assert_eq!(m.input(Input::Char('y')), set("appearance.interfaceSize", "s"));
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
    m.found(&["audio.exclusive".into(), "audio.dsdMode".into(), "not.a.key".into()]);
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
            assert!(matches!(&lines[at], Line::Row { selected: true, .. }), "room {room}: {lines:?}");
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
    let marks: Vec<&str> = lines.iter().filter_map(|l| if let Line::Row { marks, .. } = l { Some(marks.as_str()) } else { None }).collect();
    assert_eq!(marks, ["", "button", "playback", "playback", "restart", "", "fixed"]);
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
    for key in ["library.ratings", "library.protect", "integrations.offline", "integrations.proxy.enabled", "appearance.renderer", "appearance.interfaceSize", "appearance.gpu", "appearance.font"] {
        let known = chilpa_api::settings_schema::SECTIONS.iter().flat_map(|s| s.groups.iter()).flat_map(|g| g.settings.iter()).any(|s| s.key == key);
        assert!(known, "{key} is not in the schema any more");
    }
    assert_eq!(caution("library", "library.ratings", ""), Caution::Wide);
    assert_eq!(caution("appearance", "appearance.font", ""), Caution::Restart);
    assert_eq!(caution("x", "some.other", "Takes effect the next time Chilpa starts."), Caution::Restart);
    let mut m = Model::new(vec![entry("library", "Show", "library.ratings", Kind::Toggle, "true", &[])]);
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.mode(), Mode::Ask);
    assert!(m.question().unwrap().contains("whole program"));
}

#[test]
fn a_button_question_names_the_verb_and_the_instruction_comes_before_the_description() {
    let mut m = Model::new(vec![Entry { action: "Disconnect".into(), ..entry("integrations", "Discogs", "integrations.discogs.account", Kind::Button, "", &[]) }]);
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
    let mut e = entry("integrations", "GNU FM", "integrations.gnufm.key", Kind::Fixed, secret, &[]);
    assert_eq!(e.shown(), "set");
    let mut m = Model::new(vec![e.clone()]);
    let (lines, _) = m.lines(5);
    let text = format!("{lines:?} {:?} {}", m.current().unwrap().detail(), m.current().unwrap().shown());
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
    assert!(m.current().unwrap().detail().iter().any(|l| l.contains("Left does nothing")));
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
    assert_eq!(saved_notice("Gapless", "true", false, Some(("true", "On"))), "Changed \"Gapless\".");
    assert_eq!(saved_notice("Gapless", "true", false, Some(("false", "Off"))), "Not saved: \"Gapless\" is still \"Off\".");
    assert_eq!(saved_notice("Gapless", "true", false, None), "Not saved: \"Gapless\".");
    assert!(saved_notice("Gapless", "true", true, Some(("true", "On"))).contains("cannot be changed in the terminal"));
}

#[test]
fn a_row_with_a_page_of_its_own_opens_it_and_says_so() {
    for (key, page) in [
        ("sources.server/7", Page::Server(7)),
        ("sources.addServer", Page::NewServer),
        ("sources.plugin/app.example", Page::Plugin(Some("app.example".into()))),
        ("sources.token/app.example", Page::Plugin(Some("app.example".into()))),
        ("plugins.installed", Page::Plugin(None)),
        ("audio.device", Page::Outputs),
        ("audio.hifiWizard", Page::Outputs),
        ("audio.wizard", Page::Outputs),
        ("library.folders", Page::Folders(None)),
        ("library.folder//mnt/Attic/Music", Page::Folders(Some("/mnt/Attic/Music".into()))),
        ("blacklist.manage", Page::Blacklist),
    ] {
        let mut m = Model::new(vec![entry("x", "Y", key, kind_of(key, "status", false), "Connected", &[])]);
        assert!(m.current().unwrap().detail().iter().any(|l| l == "Enter opens the page."), "{key}");
        let (lines, _) = m.lines(5);
        assert!(matches!(&lines[1], Line::Row { marks, value, opens: true, .. } if marks == "opens page" && value == "Connected"), "{lines:?}");
        assert_eq!(m.input(Input::Left), Request::Nothing, "{key}: Left opens nothing");
        assert_eq!(m.input(Input::Enter), Request::Open(page), "{key}");
    }
    assert_eq!(page_of("sources.server/x"), None);
    assert_eq!(page_of("playback.gapless"), None);
}

#[test]
fn a_text_is_typed_from_what_is_there_and_escape_leaves_it() {
    let mut m = Model::new(vec![entry("integrations", "Koito", "integrations.koito.url", Kind::Text, "http://a", &[])]);
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!((m.mode(), m.typing()), (Mode::Type, Some(("integrations.koito.url", "http://a".to_string()))));
    m.input(Input::Backspace);
    assert_eq!(m.paste("\nb/q\nsecond line"), Request::Nothing);
    assert_eq!(m.typing().unwrap().1, "http://b/q");
    assert_eq!(m.input(Input::Enter), Request::Typed { key: "integrations.koito.url".into() });
    assert_eq!((m.mode(), m.take_typed(str::to_string)), (Mode::List, "http://b/q".to_string()));
    assert_eq!(m.take_typed(str::to_string), "", "it is handed on once");
    m.input(Input::Enter);
    assert_eq!(m.input(Input::Esc), Request::Nothing);
    assert_eq!((m.mode(), m.take_typed(str::to_string)), (Mode::List, String::new()));
    assert!(!m.notice.is_empty());
}

#[test]
fn a_typed_secret_is_dots_and_an_empty_one_changes_nothing() {
    let mut m = Model::new(vec![entry("integrations", "Discogs", "integrations.discogs.token", Kind::Secret, "", &[])]);
    m.input(Input::Enter);
    m.paste("s3cr\u{e9}t");
    assert_eq!(m.typing().unwrap().1, "\u{2022}".repeat(6));
    let request = m.input(Input::Enter);
    let (lines, _) = m.lines(5);
    assert!(!format!("{request:?} {lines:?} {} {:?}", m.notice, m.current().unwrap().detail()).contains("cr\u{e9}t"));
    assert_eq!(m.take_typed(str::to_string), "s3cr\u{e9}t");
    m.input(Input::Enter);
    m.input(Input::Char(' '));
    assert_eq!(m.input(Input::Enter), Request::Nothing, "nothing was typed");
    assert!(!m.notice.is_empty());
}

#[test]
fn a_row_that_waits_for_another_setting_goes_to_it_out_of_a_search_too() {
    let mut m = Model::new(vec![
        entry("audio", "Output", "audio.exclusive", Kind::Toggle, "false", &[]),
        entry("audio", "Output", "audio.forceRate", Kind::Fixed, "false", &[]),
        entry("library", "Protection", "library.protect.sidecars", Kind::Fixed, "false", &[]),
        Entry { held: Some("Off for a reason.".into()), ..entry("integrations", "Lyrics", "integrations.lyrics.service", Kind::Fixed, "false", &[]) },
    ]);
    m.input(Input::Char('/'));
    m.input(Input::Char('r'));
    m.found(&["audio.forceRate".into()]);
    m.input(Input::Enter);
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!((m.current().unwrap().key.as_str(), m.query(), m.count()), ("audio.exclusive", "", 4));
    assert!(m.notice.contains("audio.forceRate"), "{}", m.notice);
    // Nothing on the page to go to, and one that the program holds off itself: the row says what it is.
    for said in ["cannot be changed", "Off for a reason."] {
        m.input(Input::Down);
        m.input(Input::Down);
        let key = m.current().unwrap().key.clone();
        m.input(Input::Enter);
        assert_eq!(m.current().unwrap().key, key);
        assert!(m.notice.contains(said), "{}", m.notice);
        m.input(Input::Up);
    }
}

#[test]
fn a_search_finds_a_server_by_its_name_and_by_what_the_schema_calls_them_all() {
    let named = |key: &str, title: &str| Entry { title: title.into(), ..entry("sources", "Servers", key, Kind::Link, "", &[]) };
    let mut m = Model::new(vec![entry("library", "Scan", "library.rescan", Kind::Button, "", &[]), named("sources.server/1", "Attic Box"), named("sources.server/2", "Cellar"), named("sources.addServer", "Add a new server")]);
    m.input(Input::Char('/'));
    "cellar".chars().for_each(|c| { m.input(Input::Char(c)); });
    m.found(&[]);
    assert_eq!((m.count(), m.current().unwrap().key.as_str()), (1, "sources.server/2"));
    m.found(&["library.rescan".into(), "sources.servers".into()]);
    assert_eq!(m.count(), 4);
    assert_eq!(m.current().unwrap().key, "sources.server/2");
}

#[test]
fn a_search_finds_a_folder_by_its_path_and_a_removed_album_by_its_title() {
    let folder = |path: &str| Entry { title: "Music".into(), description: path.into(), ..entry("library", "Folders", &format!("library.folder/{path}"), Kind::Link, "", &[]) };
    let album = Entry { title: "Morning Field".into(), action: "Bring back".into(), ..entry("library", "Records", "library.removedAlbum/7", kind_of("library.removedAlbum/7", "button", false), "", &[]) };
    let mut m = Model::new(vec![entry("library", "Folders", "library.folders", Kind::Link, "", &[]), folder("/mnt/attic/Music"), folder("/mnt/cellar/Music"), album]);
    m.input(Input::Char('/'));
    m.paste("cellar mus");
    m.found(&[]);
    assert_eq!((m.count(), m.current().unwrap().key.as_str()), (1, "library.folder//mnt/cellar/Music"));
    m.found(&["library.folders".into()]);
    assert_eq!(m.count(), 3, "the schema's one key stands for each folder");
    m.input(Input::Esc);
    m.input(Input::Char('/'));
    m.paste("morning");
    m.found(&[]);
    assert_eq!((m.count(), m.current().unwrap().shown().as_str()), (1, "Bring back"));
    m.input(Input::Enter);
    m.input(Input::Enter);
    assert!(m.question().unwrap().starts_with("Bring back \"Morning Field\""), "{:?}", m.question());
    assert_eq!(m.input(Input::Char('y')), Request::Maintain { key: "library.removedAlbum/7".into() });
    assert_eq!((removed_album("library.removedAlbum/7"), removed_album("library.removedAlbums")), (Some(7), None));
}

#[test]
fn a_folder_comes_first_by_its_own_name_and_after_the_settings_by_the_rest_of_its_path() {
    let folder = |path: &str, name: &str| Entry { title: name.into(), description: path.into(), ..entry("library", "Folders", &format!("library.folder/{path}"), Kind::Link, "", &[]) };
    let keys = |m: &Model| m.shown.iter().map(|&at| m.entries[at].key.clone()).collect::<Vec<_>>();
    let (below, own) = ("library.folder//mnt/blacklist/Music", "library.folder//mnt/Blacklist");
    let mut m = Model::new(vec![folder("/mnt/blacklist/Music", "Music"), folder("/mnt/Blacklist", "Blacklist"), entry("blacklist", "Manage", "blacklist.manage", Kind::Link, "", &[])]);
    m.input(Input::Char('/'));
    m.paste("blacklist");
    m.found(&["blacklist.manage".into()]);
    assert_eq!(keys(&m), [own, "blacklist.manage", below]);
    // The cursor stood on the first row, the folder further down now: it does not stay there, or Enter would open the wrong page.
    assert_eq!(m.current().unwrap().key, own);
    // The words may be spread over the path and the name: that is a match by the path, too.
    m.input(Input::Esc);
    m.input(Input::Char('/'));
    m.paste("blacklist mus");
    m.found(&["blacklist.manage".into()]);
    assert_eq!(keys(&m), ["blacklist.manage", below]);
    // Nothing better: the cursor stays on the folder.
    m.select_key(below);
    m.found(&[]);
    assert_eq!((keys(&m), m.current().unwrap().key.as_str()), (vec![below.to_string()], below));
}

#[test]
fn a_row_that_only_tells_goes_to_the_row_that_acts_on_it() {
    let mut m = Model::new(vec![
        entry("storage", "Usage", "storage.remote", Kind::Info, "12 MiB", &[]),
        entry("storage", "Cleanup", "storage.clear.remote", Kind::Button, "", &[]),
        entry("library", "Analysis", "library.analysis.inventory", Kind::Info, "", &[]),
        entry("library", "Analysis", "library.analysis", Kind::Button, "", &[]),
        entry("library", "Records", "library.removedAlbums", Kind::Info, "", &[]),
    ]);
    assert_eq!(m.input(Input::Left), Request::Nothing);
    assert_eq!(m.current().unwrap().key, "storage.remote", "Left goes nowhere");
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.current().unwrap().key, "storage.clear.remote");
    assert!(m.notice.contains("storage.remote"), "{}", m.notice);
    m.input(Input::Down);
    assert_eq!(m.input(Input::Enter), Request::Inventory);
    assert_eq!(m.current().unwrap().key, "library.analysis");
    m.input(Input::Down);
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.current().unwrap().key, "library.removedAlbums");
    assert!(m.notice.contains("nothing to change"), "{}", m.notice);
}

#[test]
fn every_row_that_a_telling_row_goes_to_is_in_the_schema() {
    let known = |key: &str| chilpa_api::settings_schema::SECTIONS.iter().flat_map(|s| s.groups.iter()).flat_map(|g| g.settings.iter()).any(|s| s.key == key);
    for key in ["library.analysis.inventory", "storage.total", "storage.remote", "storage.embedded", "storage.derivatives", "storage.other"] {
        assert!(known(key) && known(acts_on(key).unwrap()), "{key}");
    }
    assert!(NOT_HERE.iter().all(|key| known(key)));
}

#[test]
fn a_section_read_again_brings_new_rows_drops_gone_ones_and_keeps_search_and_cursor() {
    let row = |key: &str| entry("sources", "Servers", key, Kind::Link, "", &[]);
    let mut m = Model::new(vec![entry("library", "Scan", "library.rescan", Kind::Button, "", &[]), row("sources.server/1"), row("sources.server/2"), entry("updates", "A", "updates.check", Kind::Button, "", &[])]);
    m.input(Input::Down);
    m.input(Input::Down);
    assert!(!m.replace("sources", vec![row("sources.server/1"), row("sources.server/2")]), "the same again");
    assert!(m.replace("sources", vec![row("sources.server/2"), row("sources.server/3")]));
    assert_eq!((m.current().unwrap().key.as_str(), m.count()), ("sources.server/2", 4));
    // The one under the cursor is gone: the cursor stays on the line.
    m.replace("sources", vec![row("sources.server/3")]);
    assert_eq!((m.current().unwrap().key.as_str(), m.count()), ("sources.server/3", 3));
    m.input(Input::Char('/'));
    m.input(Input::Char('s'));
    m.found(&["sources.servers".into()]);
    m.replace("sources", vec![row("sources.server/3"), row("sources.server/4")]);
    assert_eq!((m.query(), m.count()), ("s", 1));
}

#[test]
fn an_address_that_no_browser_took_is_shown_until_the_next_key_or_until_the_row_has_none() {
    let web = |address: &str| entry("integrations", "Last.fm", "integrations.lastfm.account", Kind::Web, address, &[]);
    let mut m = Model::new(vec![web("https://a.example/1"), entry("library", "Scan", "library.rescan", Kind::Button, "", &[])]);
    assert_eq!(m.input(Input::Enter), Request::Browse { address: "https://a.example/1".into() });
    assert_eq!(m.address(), None, "a browser may have taken it");
    m.show_address();
    m.notice = "Copy it.".into();
    // Read again while the page waits: the address is the one of now.
    m.replace("integrations", vec![web("https://a.example/2")]);
    assert_eq!((m.address(), m.notice.as_str()), (Some("https://a.example/2"), "Copy it."));
    m.input(Input::Down);
    m.input(Input::Up);
    assert_eq!(m.address(), None);
    m.show_address();
    m.notice = "Copy it.".into();
    m.replace("integrations", vec![entry("integrations", "Last.fm", "integrations.lastfm.account", Kind::Button, "", &[])]);
    assert_eq!((m.address(), m.notice.as_str()), (None, ""), "connected: there is nothing left to copy");
}
