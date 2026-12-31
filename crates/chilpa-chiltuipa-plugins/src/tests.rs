use super::*;
use crate::read::Approval;

const DOC: &str = r#"{"installed":[
 {"id":"a.one","name":"One","version":"1.0","description":"first","enabled":true,"problem":"","permissions":["read the library"]},
 {"id":"b.two","name":"Two","version":"2.1","description":"","enabled":false,"problem":"does not start","permissions":["use the network: example.org","write a folder"]},
 {"name":"no id"}],
 "approval":null,"error":""}"#;

fn page() -> Model {
    let mut m = Model::new(read(DOC).unwrap());
    m.set_arm(Duration::ZERO);
    m
}

fn review_of(id: &str, permissions: Vec<String>) -> Snapshot {
    let mut s = read(DOC).unwrap();
    s.approval = Some(Approval {
        id: id.into(),
        name: String::new(),
        version: String::new(),
        permissions,
        revision: "rev1".into(),
        complete: true,
        update: false,
        local_update: false,
        path: String::new(),
        repository: String::new(),
    });
    s
}

/// The question as the listener sees it: drawn once in a window.
fn drawn(p: &mut Model, width: usize, height: usize) -> Question {
    p.question(width, height).expect("a question is open")
}

fn ask_to_enable(p: &mut Model, permissions: Vec<String>) {
    p.input(Input::Down);
    assert_eq!(p.input(Input::Toggle), Request::Review("b.two".into()));
    p.update(review_of("b.two", permissions));
}

#[test]
fn rows_without_an_id_are_left_out_and_text_is_kept() {
    let s = read(DOC).unwrap();
    assert_eq!(s.items.len(), 2);
    assert_eq!(
        s.items[1].permissions,
        ["use the network: example.org", "write a folder"]
    );
    assert_eq!(read("not json"), Err(Error::NotJson));
    assert_eq!(read("{}").unwrap(), Snapshot::default());
}

#[test]
fn bidi_and_zero_width_characters_and_huge_texts_are_cut_on_read() {
    let doc = format!(
        r#"{{"installed":[{{"id":"x","name":"Safe\u202egnp.exe\u200b","version":"1","permissions":["{}"]}}]}}"#,
        "a".repeat(5000)
    );
    let s = read(&doc).unwrap();
    assert_eq!(s.items[0].name, "Safegnp.exe");
    assert_eq!(s.items[0].permissions[0].chars().count(), 400);
    let many = format!(
        r#"{{"installed":[{}]}}"#,
        (0..900)
            .map(|n| format!(r#"{{"id":"p{n}"}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    assert_eq!(read(&many).unwrap().items.len(), 500);
}

#[test]
fn turning_off_a_plugin_that_is_on_needs_no_review_and_is_reported_when_it_is_off() {
    let mut p = page();
    assert_eq!(p.input(Input::Toggle), Request::Disable("a.one".into()));
    assert_eq!(p.notice, "Waiting to turn the plugin off.");
    p.update(read(DOC).unwrap());
    assert_eq!(p.notice, "Waiting to turn the plugin off.");
    let mut off = read(DOC).unwrap();
    off.items[0].enabled = false;
    p.update(off);
    assert_eq!(p.notice, "One is off.");
}

#[test]
fn a_yes_before_the_question_was_drawn_or_read_to_the_end_does_nothing() {
    let mut p = page();
    let many: Vec<String> = (0..30).map(|n| format!("permission number {n}")).collect();
    ask_to_enable(&mut p, many);
    // Not drawn yet: a held key that was queued before the question appeared.
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    // Drawn in 5 rows: the head and the foot are pinned, most of the 30 permissions are not on screen.
    let q = drawn(&mut p, 60, 5);
    assert_eq!(
        q.head,
        ["Turn on \"Two\" (b.two)? It asks to be allowed to:"]
    );
    assert_eq!(
        q.body,
        [
            "- permission number 0",
            "- permission number 1",
            "- permission number 2"
        ]
    );
    assert_eq!(
        q.foot,
        "More below: Down scrolls. y and n wait until you have read it all."
    );
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    assert_eq!(p.notice, "Read all of what it asks first: Down scrolls.");
    p.input(Input::End);
    let q = drawn(&mut p, 60, 5);
    assert_eq!(q.body.last().unwrap(), "- permission number 29");
    assert_eq!(q.foot, "Allow this and turn it on? y yes, n no");
    assert_eq!(
        p.input(Input::Yes),
        Request::Enable {
            id: "b.two".into(),
            revision: "rev1".into()
        }
    );
}

#[test]
fn a_yes_in_the_moment_the_question_appears_is_not_meant() {
    let mut p = page();
    p.set_arm(Duration::from_secs(60));
    ask_to_enable(&mut p, vec!["write a folder".into()]);
    drawn(&mut p, 60, 10);
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    assert!(p.allowing());
}

#[test]
fn long_permissions_are_wrapped_not_cut() {
    let mut p = page();
    ask_to_enable(&mut p, vec!["x".repeat(25)]);
    let q = drawn(&mut p, 10, 20);
    assert_eq!(
        q.body,
        [
            "It asks to",
            "be allowed",
            "to:",
            "- xxxxxxxx",
            "xxxxxxxxxx",
            "xxxxxxx"
        ]
    );
}

#[test]
fn both_questions_name_the_plugin_and_its_id() {
    let mut p = page();
    p.input(Input::Remove);
    assert!(drawn(&mut p, 80, 6).head[0].starts_with("Remove \"One\" (a.one)?"));
}

#[test]
fn removing_needs_the_question_drawn_and_then_a_yes() {
    let mut p = page();
    p.input(Input::Remove);
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    drawn(&mut p, 80, 6);
    assert_eq!(p.input(Input::Yes), Request::Uninstall("a.one".into()));
    assert_eq!(p.notice, "Waiting to remove the plugin.");
    let mut gone = read(DOC).unwrap();
    gone.items.remove(0);
    p.update(gone);
    assert_eq!(p.notice, "The plugin was removed.");
}

#[test]
fn no_and_escape_say_so_and_leave_the_page_open() {
    let mut p = page();
    p.input(Input::Remove);
    assert_eq!(p.input(Input::No), Request::Nothing);
    assert_eq!(
        (p.asking(), p.notice.as_str()),
        (false, "The plugin stays.")
    );
    ask_to_enable(&mut p, vec![]);
    assert_eq!(p.input(Input::Esc), Request::CancelPermissions);
    assert_eq!(
        (p.asking(), p.notice.as_str()),
        (false, "The plugin stays off.")
    );
    assert_eq!(p.input(Input::Esc), Request::Close);
}

#[test]
fn a_review_for_another_plugin_does_not_open_the_question() {
    let mut p = page();
    p.input(Input::Down);
    p.input(Input::Toggle);
    p.update(review_of("a.one", vec![]));
    assert!(!p.allowing());
}

#[test]
fn a_failed_review_does_not_trap_the_page() {
    let mut p = page();
    p.input(Input::Down);
    p.input(Input::Toggle);
    let mut s = read(DOC).unwrap();
    s.error = "Invalid plugin id.".into();
    p.update(s);
    assert_eq!(
        (p.asking(), p.notice.as_str()),
        (false, "Invalid plugin id.")
    );
    // An old error that was already showing does not cancel a new review.
    p.input(Input::Toggle);
    let mut s = read(DOC).unwrap();
    s.error = "Invalid plugin id.".into();
    p.update(s);
    assert!(p.asking());
}

#[test]
fn a_review_that_never_comes_is_given_up() {
    let mut p = page();
    p.input(Input::Down);
    p.input(Input::Toggle);
    assert!(!p.tick());
    p.step = Step::Reviewing("b.two".into(), None, Instant::now() - Duration::from_secs(11));
    assert!(p.tick());
    assert_eq!(
        (p.asking(), p.notice.as_str()),
        (false, "No answer. The plugin stays off.")
    );
}

#[test]
fn a_first_install_that_takes_longer_than_30_seconds_still_asks_for_its_permissions() {
    let mut p = page();
    let long_ago = Instant::now() - Duration::from_secs(31);
    p.step = Step::Installing("c.three".into(), long_ago);
    let mut busy = read(DOC).unwrap();
    busy.busy = true;
    p.update(busy);
    assert!(!p.tick(), "Chilpa is still at work");
    p.update(review_of("c.three", vec!["use the network".into()]));
    assert!(p.allowing(), "the question about its permissions opens");

    // Without any work in Chilpa it is still given up.
    let mut p = page();
    p.step = Step::Installing("c.three".into(), long_ago);
    assert!(p.tick());
    assert_eq!((p.asking(), p.notice.as_str()), (false, "No answer."));
}

#[test]
fn an_inspection_that_takes_longer_than_10_seconds_still_opens_its_question() {
    let mut p = page();
    let long_ago = Instant::now() - Duration::from_secs(11);
    p.step = Step::Reviewing("offer".into(), Some("repo1".into()), long_ago);
    p.update(with_proposal(None, true));
    assert!(!p.tick(), "Chilpa is still at work");
    let ready = proposal("repo1", "new", "new.test");
    p.step = Step::Reviewing(ready.catalog_id.clone(), Some("repo1".into()), long_ago);
    p.update(with_proposal(Some(ready), false));
    assert!(p.allowing());
}

#[test]
fn what_waits_to_be_sent_is_not_given_up_and_its_time_starts_when_it_is_sent() {
    let long_ago = Instant::now() - Duration::from_secs(60);
    for step in [Step::Installing("c.three".into(), long_ago), Step::Reviewing("c.three".into(), None, long_ago)] {
        let mut p = page();
        p.step = step;
        p.set_held(true);
        p.update(read(DOC).unwrap());
        assert!(!p.tick() && p.waiting(), "nothing was sent yet");
        p.set_held(false);
        assert!(!p.tick() && p.waiting(), "sent a moment ago");
        p.update(review_of("c.three", vec!["use the network".into()]));
        assert!(p.allowing());
    }
}

#[test]
fn an_error_of_an_earlier_command_does_not_end_a_request_that_still_waits() {
    let ready = proposal("repo1", "new", "new.test");
    let install = Step::Installing("c.three".into(), Instant::now());
    let inspect = Step::Reviewing(ready.catalog_id.clone(), Some("repo1".into()), Instant::now());
    let answers = [review_of("c.three", vec!["use the network".into()]), with_proposal(Some(ready), false)];
    for (step, answer) in [install, inspect].into_iter().zip(answers) {
        let mut p = page();
        p.step = step;
        p.set_held(true);
        let mut other = read(DOC).unwrap();
        other.error = "The repository did not answer.".into();
        p.update(other.clone());
        assert!(p.waiting(), "the error is not about this request");
        p.set_held(false);
        other.busy = true;
        p.update(other);
        p.update(answer);
        assert!(p.allowing(), "the question opens");
    }
}

#[test]
fn a_question_left_from_before_is_not_taken_for_the_one_of_a_zip() {
    let mut p = page();
    p.begin_local_install();
    let mut old = review_of("b.two", vec![]);
    p.set_held(true);
    p.update(old.clone());
    assert!(p.waiting() && !p.allowing());
    p.set_held(false);
    old.busy = true;
    p.update(old);
    assert!(p.waiting() && !p.allowing());
    p.update(review_of("c.three", vec![]));
    assert!(p.allowing());
}

#[test]
fn a_plugin_that_fails_to_turn_on_shows_the_error_and_no_success() {
    let mut p = page();
    ask_to_enable(&mut p, vec![]);
    drawn(&mut p, 60, 10);
    assert!(matches!(p.input(Input::Yes), Request::Enable { .. }));
    let mut s = read(DOC).unwrap();
    s.error = "The plugin could not start.".into();
    p.update(s);
    assert_eq!(p.notice, "The plugin could not start.");
    let mut on = read(DOC).unwrap();
    on.items[1].enabled = true;
    p.update(on);
    assert_eq!(p.notice, "The plugin could not start.");
}

#[test]
fn the_cursor_stays_on_its_plugin_and_a_vanished_one_closes_the_question() {
    let mut p = page();
    p.input(Input::Down);
    p.input(Input::Remove);
    let mut s = read(DOC).unwrap();
    s.items.remove(1);
    p.update(s);
    assert_eq!(p.current().unwrap().id, "a.one");
    assert!(!p.asking());
    assert_eq!(p.notice, "The plugin you were on is gone.");
}

#[test]
fn an_error_that_comes_with_a_vanished_plugin_stays_on_the_page() {
    let mut p = page();
    let failed = r#"{"installed":[],"error":"The plugin repository list is invalid."}"#;
    for _ in 0..2 {
        p.update(read(failed).unwrap());
        assert_eq!(p.notice, "The plugin repository list is invalid.");
    }
}

#[test]
fn a_plugin_shown_in_place_of_a_list_that_failed_is_not_said_to_have_no_settings() {
    let mut early = read(r#"{"installed":[],"error":"The plugin repository list is invalid."}"#).unwrap();
    early.items = read(r#"{"installed":[{"id":"a","name":"A","enabled":true}]}"#).unwrap().items;
    early.early = true;
    let mut p = Model::new(early);
    p.notice.clear();
    assert_eq!(p.input(Input::Settings), Request::Nothing);
    assert_eq!(p.notice, "The plugin repository list is invalid.");
}

#[test]
fn a_document_without_a_list_of_plugins_is_not_an_empty_list() {
    assert!(!read(r#"{"busy":true}"#).unwrap().listed);
    assert!(!Snapshot::default().listed);
    assert!(read(r#"{"installed":[]}"#).unwrap().listed);
}

#[test]
fn a_list_that_is_being_read_says_so_and_a_prompt_stands_in_its_place() {
    let mut p = Model::new(Snapshot::default());
    p.set_reader(true);
    assert_eq!(p.loading_line().as_deref(), Some("Plugins: Loading…"));
    assert!(!p.summary().contains("installed"), "nothing was counted yet: {}", p.summary());
    p.input(Input::Tab);
    assert_eq!(p.loading_line().as_deref(), Some("Catalog: Loading…"));
    p.input(Input::Zip);
    assert_eq!(p.loading_line(), None, "the prompt is shown, so that nobody types into a page that is not there");
    let mut read_empty = Model::new(read(r#"{"installed":[]}"#).unwrap());
    read_empty.set_reader(true);
    assert_eq!(read_empty.summary(), "0 installed, 0 on");
    assert_eq!(page().loading_line(), None, "a list with rows is shown");
}

#[test]
fn nothing_is_called_empty_before_the_centre_gave_its_list_or_an_error() {
    let notes = |p: &mut Model| {
        let mut said = Vec::new();
        for _ in 0..3 {
            said.extend(p.lines(5).0.into_iter().filter_map(|line| if let Line::Note(text) = line { Some(text) } else { None }));
            said.extend(p.detail_lines(60, 20).0.into_iter().filter_map(|line| if let DetailLine::Dim(text) = line { Some(text) } else { None }));
            p.input(Input::Tab);
        }
        said.join("|")
    };
    let mut p = Model::new(read(r#"{"busy":true}"#).unwrap());
    let said = notes(&mut p);
    assert!(said.contains("Loading…") && said.contains("Reading the catalog…"), "{said}");
    assert!(!said.contains("No plugin") && !said.contains("No sign-in"), "{said}");
    assert_eq!(p.summary(), "", "nothing was counted yet");
    for known in [r#"{"installed":[]}"#, r#"{"error":"The plugin repository list is invalid."}"#] {
        let said = notes(&mut Model::new(read(known).unwrap()));
        for note in ["No plugin is installed.", "No plugins in catalog.", "No plugin updates available."] {
            assert!(said.contains(note), "{known}: {said}");
        }
        assert!(!said.contains("Loading…") && !said.contains("Reading the catalog…"), "{known}: {said}");
    }
}

#[test]
fn a_plugin_shown_before_the_list_came_is_not_said_to_have_no_settings() {
    let mut early = read(r#"{"busy":true}"#).unwrap();
    early.items = read(r#"{"installed":[{"id":"a","name":"A","enabled":true}]}"#).unwrap().items;
    let mut p = Model::new(early);
    assert_eq!(p.summary(), "1 installed, 1 on");
    assert_eq!(p.input(Input::Settings), Request::Nothing);
    assert_eq!(p.notice, "Loading…");
    p.update(read(r#"{"installed":[{"id":"a","name":"A","enabled":true}]}"#).unwrap());
    assert_eq!(p.input(Input::Settings), Request::Nothing);
    assert_eq!(p.notice, "This plugin has no settings.");
}

#[test]
fn no_plugins_has_no_cursor_one_note_and_escape_closes() {
    let mut p = Model::new(read(r#"{"installed":[]}"#).unwrap());
    assert!(p.current().is_none());
    assert_eq!(p.input(Input::Toggle), Request::Nothing);
    let (lines, at) = p.lines(5);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1], Line::Note("No plugin is installed.".into()));
    assert_eq!(at, None);
    assert_eq!(p.summary(), "0 installed, 0 on");
    assert_eq!(p.input(Input::Esc), Request::Close);
}

#[test]
fn the_cursor_row_is_always_in_a_short_window() {
    let mut p = page();
    p.input(Input::End);
    let (lines, at) = p.lines(2);
    assert!(lines.len() <= 2);
    assert!(matches!(
        lines[at.unwrap()],
        Line::Row { selected: true, .. }
    ));
}

#[test]
fn a_held_yes_never_counts_but_a_single_one_does() {
    let mut p = Model::new(read(DOC).unwrap());
    p.set_arm(Duration::from_millis(250));
    ask_to_enable(&mut p, vec!["write a folder".into()]);
    // A key held since before the question opened: its first yes comes before it is drawn.
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    drawn(&mut p, 60, 10);
    // Auto-repeat: a yes every 20 ms, far below the 250 a slow machine still tells apart, keeps the page quiet-less, so none counts.
    for _ in 0..8 {
        assert_eq!(p.input(Input::Yes), Request::Nothing);
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(matches!(p.input(Input::Yes), Request::Enable { .. }));
}

#[test]
fn a_window_too_small_for_the_head_the_keys_and_a_line_never_arms() {
    let mut p = page();
    ask_to_enable(&mut p, vec!["write a folder".into()]);
    let q = drawn(&mut p, 60, 2);
    assert_eq!(
        (q.body.len(), q.foot.as_str()),
        (0, "The window is too small to ask. Make it larger.")
    );
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    let q = drawn(&mut p, 60, 3);
    assert_eq!(q.body, ["- write a folder"]);
    assert!(matches!(p.input(Input::Yes), Request::Enable { .. }));
}

#[test]
fn a_head_that_wraps_past_three_rows_is_cut_with_an_ellipsis() {
    let long = format!(
        r#"{{"installed":[{{"id":"{}","name":"{}"}}]}}"#,
        "i".repeat(120),
        "n".repeat(120)
    );
    let mut p = Model::new(read(&long).unwrap());
    p.input(Input::Remove);
    let q = drawn(&mut p, 20, 20);
    assert_eq!(q.head.len(), 3);
    assert!(q.head[2].ends_with('…'));
}

#[test]
fn a_cut_list_or_text_is_marked_and_a_yes_is_refused() {
    let many = format!(
        r#"{{"installed":[{{"id":"b.two"}}],"approval":{{"id":"b.two","revision":"r","permissions":[{}]}}}}"#,
        (0..70)
            .map(|n| format!("\"p{n}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let s = read(&many).unwrap();
    let app_rev = s.approval.clone().unwrap();
    assert_eq!(
        (
            app_rev.permissions.len(),
            app_rev.permissions.last().unwrap().as_str(),
            app_rev.complete
        ),
        (65, "(+6 more not shown)", false)
    );
    let mut p = page();
    p.set_arm(Duration::ZERO);
    p.input(Input::Down);
    p.input(Input::Toggle);
    p.update(s);
    p.input(Input::End);
    drawn(&mut p, 60, 10);
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    assert_eq!(
        p.notice,
        "More permissions are listed than can be shown. The plugin stays off."
    );
    let long = format!(
        r#"{{"approval":{{"id":"x","permissions":["{}"]}}}}"#,
        "a".repeat(500)
    );
    let app_long = read(&long).unwrap().approval.unwrap();
    assert_eq!(
        (
            app_long.permissions[0].chars().count(),
            app_long.permissions[0].ends_with('…'),
            app_long.complete
        ),
        (400, true, false)
    );
}

#[test]
fn tag_characters_line_separators_and_fillers_are_stripped() {
    assert_eq!(clean("a\u{fe0f}b\u{e0100}c", 50), "abc");
    assert_eq!(
        clean("a\u{e0041}b\u{2028}c\u{3164}d\u{600}e\u{fff9}f\u{ad}g", 50),
        "abcdefg"
    );
    assert_eq!(clean("ab\u{200d}c", 50), "abc");
}

#[test]
fn after_a_removal_the_cursor_is_on_the_neighbour() {
    let mut p = page();
    p.input(Input::Remove);
    drawn(&mut p, 80, 6);
    p.input(Input::Yes);
    let mut gone = read(DOC).unwrap();
    gone.items.remove(0);
    p.update(gone);
    assert_eq!(p.current().unwrap().id, "b.two");
}

#[test]
fn catalog_search_system_warnings_and_unavailable_refusal() {
    let doc = r#"{
        "installed": [],
        "native_catalog": [
            {"id":"app.chilpa.radio","name":"Radio","version":"0.1.2","author":"vicrodh","description":"Open radio","repository_id":"native","digest":{"algorithm":"sha256","value":"abcdef012345"}},
            {"id":"app.chilpa.proc","name":"Proc","version":"0.1.0","author":"vicrodh","description":"Process plugin","repository_id":"native","unavailable":"Process plugins need /usr/bin/bwrap, which is not installed."}
        ],
        "process_plugins": {"available": false, "reason": "Process plugins need /usr/bin/bwrap, which is not installed."},
        "web_sign_in": false
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    let warns = p.system_warnings();
    assert!(warns.iter().any(|w| w.contains("bubblewrap")), "{warns:?}");
    assert!(
        warns.iter().any(|w| w.contains("chilpa-web-sign-in")),
        "{warns:?}"
    );
    assert_eq!(p.input(Input::Tab), Request::Nothing);
    assert_eq!(p.tab(), Tab::Catalog);
    // Search narrows catalog
    assert_eq!(p.input(Input::Search), Request::Nothing);
    for c in "proc".chars() {
        p.input(Input::Char(c));
    }
    p.input(Input::Toggle); // Enter ends search
    assert_eq!(p.filtered_catalog().len(), 1);
    // Unavailable entry cannot be installed
    assert_eq!(p.input(Input::Install), Request::Nothing);
    assert!(p.notice.contains("bubblewrap"), "{}", p.notice);
}

#[test]
fn third_party_and_update_with_extra_permissions_require_confirmation() {
    let doc = r#"{
        "installed": [{"id":"a.one","name":"One","version":"1.0","enabled":true,"permissions":[]}],
        "native_catalog": [
            {"id":"ext.one","name":"Third","version":"1.0","repository_id":"third-party","third_party":true,"third_party_by":"bob"},
            {"id":"a.one","name":"One","version":"2.0","repository_id":"native","update":true,"description":"More stations"}
        ]
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.input(Input::Tab); // Catalog
    p.input(Input::Install);
    assert!(p.asking(), "third-party warning must open");
    drawn(&mut p, 80, 10);
    assert_eq!(
        p.input(Input::Yes),
        Request::InstallNative {
            id: "ext.one".into(),
            repository: "third-party".into(),
            permission_revision: None
        }
    );
    // Facade finishes install step before switching tabs
    p.update(read(doc).unwrap());
    // Update requesting more permissions opens Allow with update=true
    p.input(Input::Tab); // Updates
    assert_eq!(p.tab(), Tab::Updates);
    let req = p.input(Input::Update);
    assert_eq!(
        req,
        Request::InstallNative {
            id: "a.one".into(),
            repository: "native".into(),
            permission_revision: None
        }
    );
    let mut rev = read(doc).unwrap();
    rev.approval = Some(Approval {
        id: "a.one".into(),
        name: "One".into(),
        version: "2.0".into(),
        permissions: vec!["new perm".into()],
        revision: "rev2".into(),
        complete: true,
        update: true,
        local_update: false,
        path: String::new(),
        repository: "native".into(),
    });
    p.update(rev);
    assert!(p.allowing());
    let q = drawn(&mut p, 80, 10);
    assert!(
        q.head[0].contains("Update \"One\" (a.one) to 2.0?"),
        "{:?}",
        q.head
    );
    assert_eq!(
        p.input(Input::Yes),
        Request::InstallNative {
            id: "a.one".into(),
            repository: "native".into(),
            permission_revision: Some("rev2".into())
        }
    );
}

#[test]
fn settings_form_keeps_secrets_out_of_values_and_reader_and_wipes_on_submit() {
    let doc = r#"{
        "installed": [{"id":"srv","name":"Srv","version":"1.0","enabled":true,"native":true,"settings":true}],
        "settings_id": "srv",
        "settings_loading_id": null,
        "form": {
            "revision": 1,
            "form": {
                "fields": [
                    {"key":"user","label":"User","description":"","required":true,"control":{"type":"text","max_length":64}},
                    {"key":"pass","label":"Password","description":"","required":true,"control":{"type":"secret","max_length":64}},
                    {"key":"mode","label":"Mode","description":"","required":false,"control":{"type":"select","choices":[{"label":"A","value":"a"},{"label":"B","value":"b"}]}},
                    {"key":"rem","label":"Remember","description":"","required":false,"control":{"type":"toggle"}}
                ],
                "actions": [
                    {"key":"login","label":"Log in","fields":["user","pass","mode","rem"]},
                    {"key":"logout","label":"Log out","fields":[],"destructive":"account"}
                ],
                "unsupported": []
            },
            "values": {"user":"alice","pass":"leaked-echo","mode":"a","rem":false},
            "links": [{"url":"https://auth.example.test/go","label":"Sign in"}]
        }
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    assert_eq!(
        p.input(Input::Settings),
        Request::OpenSettings {
            id: "srv".into(),
            page: None
        }
    );
    p.update(read(doc).unwrap());
    // Secret echoed by a buggy plugin must not survive read()
    let (lines, _) = p.lines(20);
    let rendered = format!("{lines:?}");
    assert!(!rendered.contains("leaked-echo"), "{rendered}");
    // Focus password field and type secret
    p.input(Input::Down);
    for c in "s3cret!".chars() {
        p.input(Input::Char(c));
    }
    let detail = p.reader_detail().unwrap_or_default();
    assert!(
        !detail.contains("s3cret!"),
        "reader leaked secret: {detail}"
    );
    assert!(detail.contains("7 characters"), "{detail}");
    // Cycle select and toggle
    p.input(Input::Down);
    p.input(Input::Right);
    p.input(Input::Down);
    p.input(Input::Space);
    // Skip link, go to Log in action
    p.input(Input::Down);
    p.input(Input::Down);
    let req = p.input(Input::Toggle);
    assert_eq!(
        req,
        Request::SubmitSettings {
            id: "srv".into(),
            action: "login".into(),
            fields: vec!["user".into(), "pass".into(), "mode".into(), "rem".into()],
            revision: serde_json::json!(1),
        }
    );
    let sent = p
        .with_submission(
            "srv",
            "login",
            &["user".into(), "pass".into(), "mode".into(), "rem".into()],
            &serde_json::json!(1),
            |_, json| {
                let v: Value = serde_json::from_str(json).unwrap();
                assert_eq!(v["submission"]["values"]["pass"], "s3cret!");
                assert_eq!(v["submission"]["values"]["mode"], "b");
                assert_eq!(v["submission"]["values"]["rem"], true);
                true
            },
        )
        .unwrap();
    assert!(sent);
    // After submit, secret buffer was wiped
    let (lines_after, _) = p.lines(20);
    assert!(lines_after
        .iter()
        .any(|l| matches!(l, Line::Form(FormLine::Secret { dots: 0, .. }))));
    // Destructive action asks confirmation
    p.input(Input::Down);
    assert_eq!(p.input(Input::Toggle), Request::Nothing);
    assert!(p.asking());
    let q = drawn(&mut p, 80, 10);
    assert!(q.head[0].contains("Confirm \"Log out\" for Srv?"));
    // Account removal needs a second yes, as Chilpa's form contract requires.
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    assert!(p.asking());
    drawn(&mut p, 80, 10);
    assert!(matches!(
        p.input(Input::Yes),
        Request::SubmitSettings { action, .. } if action == "logout"
    ));
}

#[test]
fn native_form_never_keeps_a_secret_dropped_past_the_field_cap() {
    let mut fields = Vec::new();
    for n in 0..128 {
        fields.push(format!(
            r#"{{"key":"f{n}","label":"F{n}","control":{{"type":"text","max_length":32}}}}"#
        ));
    }
    fields.push(
        r#"{"key":"late","label":"Late secret","control":{"type":"secret","max_length":64}}"#
            .into(),
    );
    fields.push(r#"{"key":"","label":"Empty","control":{"type":"secret"}}"#.into());
    fields.push(r#"{"key":"odd","label":"Odd","control":{"type":"secret-unknown"}}"#.into());
    let doc = format!(
        r#"{{"form":{{"revision":1,"form":{{"fields":[{}]}},"values":{{"late":"leaked-late","odd":"leaked-odd","f0":"kept","ghost":"no-field"}}}}}}"#,
        fields.join(",")
    );
    let form = read(&doc).unwrap().form.unwrap();
    assert!(!form.values.contains_key("late"), "{:?}", form.values);
    assert!(!form.values.contains_key("odd"), "{:?}", form.values);
    assert!(!form.values.contains_key("ghost"), "{:?}", form.values);
    assert_eq!(form.values.get("f0").and_then(Value::as_str), Some("kept"));
    assert!(!format!("{form:?}").contains("leaked-late"));
}

#[test]
fn text_and_secret_limits_and_path_values_follow_chilpa() {
    let long_path = format!("file:///tmp/{}", "a".repeat(3000));
    let doc = format!(
        r#"{{"form":{{"revision":1,"form":{{"fields":[
            {{"key":"note","label":"Note","control":{{"type":"text","max_length":999999}}}},
            {{"key":"pass","label":"Pass","control":{{"type":"secret","max_length":999999}}}},
            {{"key":"where","label":"Where","control":{{"type":"path"}}}}
        ]}},"values":{{"note":"{}","where":"{long_path}"}}}}}}"#,
        "n".repeat(70_000)
    );
    let form = read(&doc).unwrap().form.unwrap();
    match &form.fields[0].control {
        crate::read::FormControl::Text { max_length } => {
            assert_eq!(*max_length, crate::read::MAX_VALUE_BYTES)
        }
        other => panic!("{other:?}"),
    }
    match &form.fields[1].control {
        crate::read::FormControl::Secret { max_length } => {
            assert_eq!(*max_length, crate::read::MAX_SECRET_BYTES)
        }
        other => panic!("{other:?}"),
    }
    let note = form.values.get("note").and_then(Value::as_str).unwrap();
    assert!(note.len() <= crate::read::MAX_VALUE_BYTES, "{}", note.len());
    let path = form.values.get("where").and_then(Value::as_str).unwrap();
    assert!(path.len() <= crate::read::MAX_PATH_VALUE, "{}", path.len());
    assert!(
        path.len() > 2048,
        "path must not be cut to the URL cap: {}",
        path.len()
    );
}

#[test]
fn a_typed_path_is_submitted_as_a_file_url() {
    let doc = r#"{
        "installed": [{"id":"srv","name":"Srv","version":"1.0","enabled":true,"settings":true}],
        "settings_id": "srv",
        "form": {
            "revision": 1,
            "form": {
                "fields": [{"key":"folder","label":"Folder","control":{"type":"path","directory":true}}],
                "actions": [{"key":"save","label":"Save","fields":["folder"]}]
            },
            "values": {}
        }
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.input(Input::Settings);
    p.update(read(doc).unwrap());
    #[cfg(windows)]
    let typed = r"C:\tmp\plugin-data";
    #[cfg(not(windows))]
    let typed = "/tmp/plugin-data";
    for c in typed.chars() {
        p.input(Input::Char(c));
    }
    p.input(Input::Down);
    assert!(matches!(
        p.input(Input::Toggle),
        Request::SubmitSettings { .. }
    ));
    p.with_submission(
        "srv",
        "save",
        &["folder".into()],
        &serde_json::json!(1),
        |_, json| {
            let v: Value = serde_json::from_str(json).unwrap();
            #[cfg(windows)]
            let expected = "file:///C:/tmp/plugin-data";
            #[cfg(not(windows))]
            let expected = "file:///tmp/plugin-data";
            assert_eq!(v["submission"]["values"]["folder"], expected);
        },
    );
}

#[test]
fn zip_prompt_stays_open_until_the_path_is_resolved() {
    let mut p = page();
    p.input(Input::Zip);
    for c in "file://example.invalid/plugin.zip".chars() {
        p.input(Input::Char(c));
    }
    assert_eq!(
        p.input(Input::Toggle),
        Request::InstallLocal {
            path: "file://example.invalid/plugin.zip".into(),
            permission_revision: None
        }
    );
    assert!(p.zip_prompt(), "bad path must not enter Installing");
    assert!(!p.installing());
}

#[test]
fn settings_reset_still_needs_only_one_confirmation() {
    let doc = r#"{
        "installed": [{"id":"srv","name":"Srv","version":"1.0","enabled":true,"settings":true}],
        "settings_id": "srv",
        "form": {
            "revision": 1,
            "form": {
                "fields": [],
                "actions": [{"key":"reset","label":"Reset","fields":[],"destructive":"settings"}]
            },
            "values": {}
        }
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.input(Input::Settings);
    p.update(read(doc).unwrap());
    assert_eq!(p.input(Input::Toggle), Request::Nothing);
    drawn(&mut p, 80, 10);
    assert!(
        matches!(p.input(Input::Yes), Request::SubmitSettings { action, .. } if action == "reset")
    );
}

#[test]
fn removing_a_repository_needs_two_confirmations() {
    let doc = r#"{
        "repositories": [{"id":"extra","url":"https://example.test/index.json"}],
        "native_repository": "https://example.test/native.json"
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::from_millis(1));
    p.input(Input::Repositories);
    p.input(Input::End);
    p.input(Input::Remove);
    drawn(&mut p, 80, 8);
    std::thread::sleep(Duration::from_millis(2));
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    assert!(p.asking());
    drawn(&mut p, 80, 8);
    std::thread::sleep(Duration::from_millis(2));
    assert_eq!(
        p.input(Input::Yes),
        Request::RemoveRepository("extra".into())
    );
}

#[test]
fn catalog_reader_keeps_tab_query_and_compatible_offers() {
    let doc = r#"{
        "tab": "valid",
        "query": "Catalog Plugin",
        "catalog": [{
            "id": "com.example.cat",
            "name": "Catalog Plugin",
            "version": "1.0.0",
            "author": "Tester",
            "description": "From mock catalog",
            "repository_id": "extra"
        }]
    }"#;
    let snapshot = read(doc).unwrap();
    assert_eq!(snapshot.catalog_tab, "valid");
    assert_eq!(snapshot.catalog_query, "Catalog Plugin");
    let page = Model::new(snapshot);
    assert!(
        page.filtered_catalog()
            .iter()
            .any(|c| c.id == "com.example.cat"),
        "valid-tab offer missing from Catalog"
    );
}

fn one_plugin(extra: &str) -> Model {
    let doc = format!(
        r#"{{"installed":[{{"id":"p.one","name":"One","version":"1.0","enabled":true{extra}}}]}}"#
    );
    let mut p = Model::new(read(&doc).unwrap());
    p.set_arm(Duration::ZERO);
    p
}

#[test]
fn s_on_a_plugin_without_settings_says_so_and_never_hangs_on_loading() {
    for extra in ["", r#","native":true"#] {
        let mut p = one_plugin(extra);
        assert_eq!(p.input(Input::Settings), Request::Nothing, "{extra}");
        assert!(!p.in_settings(), "{extra}");
        assert!(!p.notice.is_empty(), "{extra}");
    }
}

#[test]
fn s_asks_for_the_form_only_when_the_plugin_has_one_or_an_origin() {
    for extra in [
        r#","settings":true"#,
        r#","origin":{"url":"https://x.test"}"#,
    ] {
        let mut p = one_plugin(extra);
        assert_eq!(
            p.input(Input::Settings),
            Request::OpenSettings {
                id: "p.one".into(),
                page: None
            },
            "{extra}"
        );
        assert!(p.in_settings());
    }
}

#[test]
fn s_on_an_enabled_plugin_with_only_integration_opens_it_without_loading() {
    let mut p = one_plugin(r#","integration_available":true"#);
    assert_eq!(p.input(Input::Settings), Request::Nothing);
    assert!(p.in_settings());
    let form = p.form.as_ref().unwrap();
    assert!(!form.loading);
    assert_eq!(form.tab, form::SettingsTab::Integration);
}

#[test]
fn s_on_an_enabled_plugin_with_only_host_controls_opens_them_without_loading() {
    let mut p = one_plugin(r#","folder_write":true"#);
    assert_eq!(p.input(Input::Settings), Request::Nothing);
    assert!(p.in_settings());
    assert!(!p.form.as_ref().unwrap().loading);
}

fn submitted(
    fields_json: &str,
    values: &str,
    keys: &[&str],
    typing: impl FnOnce(&mut Model),
) -> Value {
    let doc = format!(
        r#"{{
        "installed": [{{"id":"srv","name":"Srv","version":"1.0","enabled":true,"settings":true}}],
        "settings_id": "srv",
        "form": {{"revision": 1,
            "form": {{"fields": [{fields_json}], "actions": []}},
            "values": {values}}}
    }}"#
    );
    let mut p = Model::new(read(&doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.input(Input::Settings);
    p.update(read(&doc).unwrap());
    typing(&mut p);
    let keys: Vec<String> = keys.iter().map(|k| (*k).to_string()).collect();
    let mut out = Value::Null;
    p.with_submission("srv", "save", &keys, &serde_json::json!(1), |_, json| {
        out = serde_json::from_str::<Value>(json).unwrap()["submission"]["values"].clone();
    });
    out
}

#[test]
fn an_untouched_optional_secret_is_left_out_so_it_keeps_its_stored_value() {
    let values = submitted(
        r#"{"key":"pass","label":"Password","required":false,"control":{"type":"secret","max_length":64}},
           {"key":"user","label":"User","required":false,"control":{"type":"text","max_length":64}}"#,
        r#"{"user":"alice"}"#,
        &["pass", "user"],
        |_| {},
    );
    assert!(values.get("pass").is_none(), "{values}");
    assert_eq!(values["user"], "alice");
}

#[test]
fn a_typed_optional_secret_and_a_required_secret_are_submitted() {
    let values = submitted(
        r#"{"key":"pass","label":"Password","required":false,"control":{"type":"secret","max_length":64}}"#,
        "{}",
        &["pass"],
        |p| {
            for c in "pw".chars() {
                p.input(Input::Char(c));
            }
        },
    );
    assert_eq!(values["pass"], "pw");
}

#[test]
fn a_cleared_optional_path_or_number_is_left_out_not_sent_empty() {
    let values = submitted(
        r#"{"key":"dir","label":"Dir","required":false,"control":{"type":"path","directory":true}},
           {"key":"n","label":"N","required":false,"control":{"type":"number","integer":true}}"#,
        r#"{"dir":"","n":""}"#,
        &["dir", "n"],
        |_| {},
    );
    assert!(values.get("dir").is_none(), "{values}");
    assert!(values.get("n").is_none(), "{values}");
}

#[test]
fn a_toggle_or_select_the_document_gave_no_value_is_submitted_as_shown() {
    let values = submitted(
        r#"{"key":"on","label":"On","required":true,"control":{"type":"toggle"}},
           {"key":"mode","label":"Mode","required":true,"control":{"type":"select","choices":[{"label":"A","value":"a"},{"label":"B","value":"b"}]}}"#,
        "{}",
        &["on", "mode"],
        |_| {},
    );
    assert_eq!(values["on"], false);
    assert_eq!(values["mode"], "a");
}

fn with_notices(items: &str) -> Model {
    let mut p = Model::new(read(DOC).unwrap());
    p.set_arm(Duration::ZERO);
    p.update_notifications(read_updates(&format!(r#"{{"items":{items}}}"#)).unwrap());
    p.input(Input::Tab);
    p.input(Input::Tab);
    assert_eq!(p.tab(), Tab::Updates);
    p
}

#[test]
fn updating_a_compatible_plugin_is_inspected_not_installed_as_native() {
    let mut p = with_notices(
        r#"[{"id":"c.three","repository":"repo1","name":"Three","version":"2.0","adapter":"wasm","phase":"available"}]"#,
    );
    assert_eq!(
        p.input(Input::Update),
        Request::Prepare {
            repository: "repo1".into(),
            id: "c.three".into()
        }
    );
}

#[test]
fn a_native_update_notice_still_installs_natively() {
    let mut p = with_notices(
        r#"[{"id":"n.four","repository":"native","name":"Four","version":"2.0","adapter":"native","phase":"available"}]"#,
    );
    assert!(matches!(p.input(Input::Update), Request::InstallNative { id, .. } if id == "n.four"));
}

#[test]
fn an_update_already_installed_is_not_listed_again_and_done_rows_are_not_counted() {
    // a.one is installed at 1.0 (DOC); the notice for 1.0 is stale, the one for 2.0 is pending, b.two is done.
    let p = with_notices(
        r#"[{"id":"a.one","repository":"native","name":"One","version":"1.0","adapter":"native","phase":"available"},
            {"id":"b.two","repository":"native","name":"Two","version":"2.1","adapter":"native","phase":"updated"},
            {"id":"c.new","repository":"native","name":"New","version":"3.0","adapter":"native","phase":"available"}]"#,
    );
    let ids: Vec<String> = p.update_rows().into_iter().map(|r| r.id).collect();
    assert_eq!(ids, ["b.two", "c.new"]);
    assert!(p.summary().contains("1 updates"), "{}", p.summary());
}

#[test]
fn a_form_loading_off_to_the_side_counts_as_busy_and_takes_no_second_submission() {
    let doc = r#"{"installed":[{"id":"srv","name":"Srv","version":"1.0","enabled":true,"native":true,"settings":true}],
        "settings_id":"srv","settings_loading_id":"srv","busy":false}"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    assert!(p.busy());
    p.input(Input::Settings);
    p.update(read(doc).unwrap());
    assert_eq!(p.input(Input::Toggle), Request::Nothing);
}

#[test]
fn the_screen_reader_prompt_says_a_secret_only_as_a_count() {
    let doc = r#"{"installed":[{"id":"srv","name":"Srv","version":"1.0","enabled":true,"settings":true}],
        "settings_id":"srv",
        "form":{"revision":1,"form":{"fields":[{"key":"pass","label":"Password","control":{"type":"secret","max_length":64}}],"actions":[]},"values":{}}}"#;
    let mut p = Model::new(read(doc).unwrap());
    p.input(Input::Settings);
    p.update(read(doc).unwrap());
    for c in "hunter2".chars() {
        p.input(Input::Char(c));
    }
    assert_eq!(p.prompt(), "Password, secret, 7 characters");
}

const OFFER: &str = r#"{"repositories":[{"id":"repo1","url":"https://one.test/i.json"},{"id":"repo2","url":"https://two.test/i.json"}],
    "catalog":[{"id":"c.three","name":"Three","version":"2.0","repository_id":"repo1"}]}"#;

fn proposal(repository: &str, permission: &str, domain: &str) -> crate::read::Proposal {
    crate::read::Proposal {
        id: "Guest".into(),
        catalog_id: "c.three".into(),
        repository_id: repository.into(),
        name: "Three".into(),
        version: "2.0".into(),
        domains: vec![domain.into()],
        permissions: vec![permission.into()],
        limitations: vec![],
        complete: true,
    }
}

fn with_proposal(proposal: Option<crate::read::Proposal>, busy: bool) -> Snapshot {
    let mut s = read(OFFER).unwrap();
    (s.proposal, s.busy) = (proposal, busy);
    s
}

fn inspecting() -> Model {
    let mut p = Model::new(read(OFFER).unwrap());
    p.set_arm(Duration::ZERO);
    p.input(Input::Tab);
    assert_eq!(p.input(Input::Install), Request::Prepare { repository: "repo1".into(), id: "c.three".into() });
    p
}

#[test]
fn the_proposal_of_the_time_before_is_not_shown_while_the_new_inspection_runs() {
    let (old, new) = (proposal("repo1", "old", "old.test"), proposal("repo1", "new", "new.test"));
    let mut p = inspecting();
    p.update(with_proposal(Some(old), true));
    assert!(!p.allowing(), "the old permissions are shown as if they were the new ones");
    assert_eq!(p.input(Input::Yes), Request::Nothing);
    p.update(with_proposal(Some(new), false));
    assert!(p.allowing());
    assert!(drawn(&mut p, 80, 12).body.contains(&"- new".to_string()));
    assert_eq!(p.input(Input::Yes), Request::InstallCompatible { domains: vec!["new.test".into()] });
}

#[test]
fn a_proposal_of_another_repository_is_not_the_one_asked_for() {
    let mut p = inspecting();
    p.update(with_proposal(Some(proposal("repo2", "other", "other.test")), false));
    assert!(!p.allowing(), "the same id from another repository was taken");
}

#[test]
fn a_proposal_that_changes_under_the_question_is_shown_and_asked_again() {
    let mut p = inspecting();
    p.update(with_proposal(Some(proposal("repo1", "old", "old.test")), false));
    drawn(&mut p, 80, 12);
    p.update(with_proposal(Some(proposal("repo1", "new", "new.test")), false));
    assert_eq!(p.input(Input::Yes), Request::Nothing, "a yes to what was not drawn yet");
    assert!(drawn(&mut p, 80, 12).body.contains(&"- new".to_string()));
    assert_eq!(p.input(Input::Yes), Request::InstallCompatible { domains: vec!["new.test".into()] });
    // What the plugin centre no longer holds cannot be installed.
    let mut p = inspecting();
    p.update(with_proposal(Some(proposal("repo1", "old", "old.test")), false));
    p.update(with_proposal(None, false));
    assert!(!p.asking());
}

#[test]
fn a_key_held_from_the_first_yes_on_does_not_answer_the_second_question() {
    let doc = r#"{"repositories": [{"id":"extra","url":"https://example.test/index.json"}], "native_repository": "https://example.test/native.json"}"#;
    // The real waits, as in the program.
    let mut p = Model::new(read(doc).unwrap());
    for input in [Input::Repositories, Input::End, Input::Remove] {
        p.input(input);
    }
    drawn(&mut p, 80, 8);
    std::thread::sleep(ARM + Duration::from_millis(20));
    p.input(Input::Yes);
    assert!(drawn(&mut p, 80, 8).head[0].starts_with("Confirm again"));
    // The key stays down: X.Org's pause before the first repeat, then a repeat every 30 ms.
    std::thread::sleep(Duration::from_millis(660));
    for _ in 0..25 {
        assert_eq!(p.input(Input::Yes), Request::Nothing, "a held key answered the second question");
        std::thread::sleep(Duration::from_millis(30));
    }
    std::thread::sleep(QUIET);
    assert_eq!(p.input(Input::Yes), Request::RemoveRepository("extra".into()));
}

#[test]
fn an_empty_catalog_and_a_search_without_a_match_are_said_also_below_a_warning() {
    let mut p = Model::new(read(r#"{"installed":[],"web_sign_in":false}"#).unwrap());
    p.input(Input::Tab);
    assert!(!p.system_warnings().is_empty());
    assert_eq!(p.prompt(), "Catalog: No plugins in catalog.");
    p.input(Input::Search);
    p.input(Input::Char('x'));
    assert_eq!(p.prompt(), "Catalog: No matching plugins");
}

/// Everything the reader tells of the open question, one Down after the other; a yes before the end does nothing.
fn told(p: &mut Model, width: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    loop {
        drawn(p, 80, 12);
        match p.say(width) {
            Some((piece, true)) => out.push(piece),
            other => {
                assert_eq!(other.unwrap().0, *out.last().unwrap());
                return out;
            }
        }
        assert!(out.len() < 200);
        if !p.telling.all() {
            assert_eq!(p.input(Input::Yes), Request::Nothing, "{out:?}");
        }
        p.input(Input::Down);
    }
}

#[test]
fn a_screen_reader_is_told_a_question_in_whole_pieces_and_a_yes_waits_for_the_last() {
    let many: Vec<String> = (0..12).map(|n| format!("use the network number {n}: music{n}.example.test")).collect();
    let mut p = page();
    p.set_reader(true);
    ask_to_enable(&mut p, many.clone());
    let out = told(&mut p, 72);
    assert!(out[0].starts_with("y yes, n no. Down reads on. Turn on \"Two\" (b.two)?"), "{out:?}");
    assert!(many.iter().all(|m| out.iter().any(|piece| piece.contains(m.as_str()))), "{out:?}");
    assert!(out.last().unwrap().ends_with("Allow this and turn it on? y yes, n no"), "{out:?}");
    assert!(out.iter().all(|piece| unicode_width::UnicodeWidthStr::width(piece.as_str()) <= 72));
    assert!(matches!(p.input(Input::Yes), Request::Enable { .. }));

    // Keys typed ahead pass no piece, and End does not count as having heard what is between.
    let mut p = page();
    p.set_reader(true);
    ask_to_enable(&mut p, many);
    for input in [Input::Down, Input::Down, Input::End] {
        p.input(input);
    }
    drawn(&mut p, 80, 40);
    p.say(72);
    p.input(Input::End);
    p.say(72);
    assert_eq!(p.input(Input::Yes), Request::Nothing);

    // A question that asks before it destroys, and a word longer than the line: nothing is left out.
    let mut p = page();
    p.set_reader(true);
    p.input(Input::Remove);
    let out = told(&mut p, 72).join(" ");
    assert!(out.starts_with("y yes, n no") && out.contains("its account, settings and cached library from Chilpa?"), "{out}");
    assert!(matches!(p.input(Input::Yes), Request::Uninstall(_)));
    let mut p = page();
    p.set_reader(true);
    ask_to_enable(&mut p, vec!["x".repeat(300)]);
    assert_eq!(told(&mut p, 72).concat().matches('x').count(), 300);
}

#[test]
fn a_path_is_an_address_on_every_system_and_a_home_that_is_not_there_is_refused() {
    use crate::read::{typed_path, url_of_path};
    assert_eq!(url_of_path(br"C:\Users\a b\x.zip", true), "file:///C:/Users/a%20b/x.zip");
    assert_eq!(url_of_path(br"\\?\D:\x", true), "file:///D:/x");
    assert_eq!(url_of_path(br"\\server\share\x", true), "file://server/share/x");
    assert_eq!(url_of_path(br"\\?\UNC\server\share\x", true), "file://server/share/x");
    assert_eq!(url_of_path(b"/tmp/a:b\\c", false), "file:///tmp/a%3Ab%5Cc");
    assert_eq!(typed_path("~/x.zip", None), None);
    assert_eq!(typed_path("~/x.zip", Some("".into())), None);
    assert_eq!(typed_path("~/x.zip", Some("/home/me".into())), Some("/home/me/x.zip".into()));
    assert_eq!(file_url_of("file:///tmp/x").as_deref(), Some("file:///tmp/x"));
    #[cfg(not(windows))]
    assert_eq!(file_url_of("file://other.test/x"), None);
}

#[cfg(not(windows))]
#[test]
fn a_form_with_a_path_that_is_none_is_not_sent() {
    let doc = r#"{"installed":[{"id":"srv","name":"Srv","version":"1.0","enabled":true,"settings":true}],
        "settings_id":"srv",
        "form":{"revision":1,"form":{"fields":[{"key":"dir","label":"Dir","control":{"type":"path","directory":true}}],
            "actions":[{"key":"save","label":"Save","fields":["dir"]}]},"values":{}}}"#;
    let mut p = Model::new(read(doc).unwrap());
    p.input(Input::Settings);
    p.update(read(doc).unwrap());
    p.paste("file://other.test/x");
    p.input(Input::Down);
    assert_eq!(p.input(Input::Toggle), Request::Nothing);
    assert_eq!(p.notice, "Could not resolve that path.");
}

#[test]
fn narrow_mode_enter_opens_right_esc_goes_back_and_e_still_toggles() {
    let doc = r#"{
        "installed": [
            {"id":"a.one","name":"One","version":"1.0","author":"Alice","description":"First plugin","enabled":true,"permissions":["perm 1","perm 2","perm 3","perm 4","perm 5","perm 6"]},
            {"id":"b.two","name":"Two","version":"2.0","author":"Bob","description":"Second plugin","enabled":false,"permissions":["perm A"]}
        ]
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.set_width(70);
    assert!(p.narrow());
    assert!(!p.in_narrow_right());

    // Enter opens the right detail pane without toggling.
    assert_eq!(p.input(Input::Enter), Request::Nothing);
    assert!(p.in_narrow_right());

    // Scrolling in narrow right pane works and clamps.
    let (top, more) = p.detail_lines(68, 5);
    assert!(more);
    assert!(matches!(&top[0], DetailLine::Title(t) if t == "One"));
    p.input(Input::PageDown);
    let (next, _) = p.detail_lines(68, 5);
    assert_ne!(top, next);
    p.input(Input::Home);
    let (back_top, _) = p.detail_lines(68, 5);
    assert_eq!(top, back_top);

    // Esc returns to the left list; second Esc closes the page.
    assert_eq!(p.input(Input::Esc), Request::Nothing);
    assert!(!p.in_narrow_right());
    assert_eq!(p.input(Input::Toggle), Request::Disable("a.one".into()));
    assert_eq!(p.input(Input::Esc), Request::Close);
}

#[test]
fn wide_mode_scrolls_right_detail_and_resets_when_selection_changes() {
    let perms: Vec<String> = (0..25).map(|i| format!("\"permission {i}\"")).collect();
    let doc = format!(
        r#"{{"installed":[
            {{"id":"a.one","name":"One","version":"1.0","author":"Alice","description":"First","enabled":true,"permissions":[{}]}},
            {{"id":"b.two","name":"Two","version":"2.0","author":"Bob","description":"Second","enabled":false,"permissions":[]}}
        ]}}"#,
        perms.join(",")
    );
    let mut p = Model::new(read(&doc).unwrap());
    p.set_width(100);
    assert!(!p.narrow());

    let (first, more) = p.detail_lines(66, 8);
    assert!(more);
    assert!(matches!(&first[0], DetailLine::Title(t) if t == "One"));

    p.input(Input::PageDown);
    let (paged, _) = p.detail_lines(66, 8);
    assert_ne!(first, paged);

    // Moving to another plugin resets detail scroll to the top and follows immediately.
    p.input(Input::Down);
    let (second, _) = p.detail_lines(66, 8);
    assert!(matches!(&second[0], DetailLine::Title(t) if t == "Two"));
}

#[test]
fn screen_reader_mode_stays_single_column_under_80_columns() {
    let mut p = page();
    p.set_reader(true);
    p.set_width(70);
    assert!(!p.narrow());
    assert_eq!(p.input(Input::Enter), Request::Disable("a.one".into()));
}

#[test]
fn y_never_counts_when_any_word_of_a_question_head_was_not_shown() {
    let long_name = "Very Long Third Party Audio Streaming Plugin Name";
    let long_author = "Independent Long Author Organization Name";
    let doc = format!(
        r#"{{
            "installed": [{{"id":"com.example.very.long.plugin.identifier.name","name":"{long_name}","version":"1.0","enabled":false,"permissions":["read library"]}}],
            "native_catalog": [{{"id":"ext.long","name":"{long_name}","version":"1.0","repository_id":"third-party","third_party":true,"third_party_by":"{long_author}"}}]
        }}"#
    );
    let mut p = Model::new(read(&doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.input(Input::Tab);
    p.input(Input::Install);
    assert!(p.asking());

    // At 49 cols (right pane of 80-col terminal) and height 16: every word of the warning must appear in head+body.
    let q = drawn(&mut p, 49, 16);
    let shown_words = format!("{} {}", q.head.join(" "), q.body.join(" "));
    assert!(shown_words.contains("not chiltuipa."), "missing tail of warning:\n{q:?}");
    assert!(shown_words.contains(long_author), "missing author:\n{q:?}");

    // At short height (5 rows, only 1 body row), 2+ lines of head overflow cannot all fit yet: y must do nothing until scrolled to the end.
    let mut p_short = Model::new(read(&doc).unwrap());
    p_short.set_arm(Duration::ZERO);
    p_short.input(Input::Tab);
    p_short.input(Input::Install);
    let q_short = drawn(&mut p_short, 36, 5);
    assert!(!q_short.body.is_empty(), "overflow should spill into scrollable body: {q_short:?}");
    assert_eq!(p_short.input(Input::Yes), Request::Nothing, "y must not count before overflow is read");
    p_short.input(Input::End);
    drawn(&mut p_short, 36, 5);
    assert!(matches!(p_short.input(Input::Yes), Request::InstallNative { .. }));

    // Permission question with long name and id: id must be readable before y counts.
    let mut p_allow = Model::new(read(&doc).unwrap());
    p_allow.set_arm(Duration::ZERO);
    p_allow.input(Input::Toggle);
    let mut snap = read(&doc).unwrap();
    snap.approval = Some(Approval {
        id: "com.example.very.long.plugin.identifier.name".into(),
        name: long_name.into(),
        version: "1.0".into(),
        permissions: vec!["access network".into()],
        revision: "rev-x".into(),
        complete: true,
        update: false,
        local_update: false,
        path: String::new(),
        repository: String::new(),
    });
    p_allow.update(snap);
    let q_allow = drawn(&mut p_allow, 49, 16);
    let allow_words = format!("{} {}", q_allow.head.join(" "), q_allow.body.join(" "));
    assert!(allow_words.contains("com.example.very.long.plugin.identifier.name"), "{q_allow:?}");
    assert!(allow_words.contains("access network"), "{q_allow:?}");
}

#[test]
fn narrow_right_enter_does_nothing_while_named_keys_act() {
    let doc = r#"{
        "installed": [{"id":"a.one","name":"One","version":"1.0","enabled":true,"settings":true}],
        "native_catalog": [{"id":"c.cat","name":"Cat","version":"1.0","repository_id":"native"}]
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.update_notifications(read_updates(r#"{"items":[{"id":"a.one","repository":"native","name":"One","version":"2.0","adapter":"native","phase":"available"}]}"#).unwrap());
    p.set_width(70);

    // Installed open right: Enter does nothing; e disables.
    assert_eq!(p.input(Input::Enter), Request::Nothing);
    assert!(p.in_narrow_right());
    assert_eq!(p.input(Input::Enter), Request::Nothing, "Enter must do nothing on open right side");
    assert_eq!(p.input(Input::Toggle), Request::Disable("a.one".into()));
    assert_eq!(p.input(Input::Esc), Request::Nothing);

    // Catalog open right: Enter does nothing; i installs.
    p.input(Input::Tab);
    assert_eq!(p.input(Input::Enter), Request::Nothing);
    assert!(p.in_narrow_right());
    assert_eq!(p.input(Input::Enter), Request::Nothing, "Enter must do nothing on open right side in Catalog");
    assert!(matches!(p.input(Input::Install), Request::InstallNative { id, .. } if id == "c.cat"));
    p.update(read(doc).unwrap());
    assert_eq!(p.input(Input::Esc), Request::Nothing);

    // Updates open right: Enter does nothing; U updates.
    p.input(Input::Tab);
    assert_eq!(p.input(Input::Enter), Request::Nothing);
    assert!(p.in_narrow_right());
    assert_eq!(p.input(Input::Enter), Request::Nothing, "Enter must do nothing on open right side in Updates");
    assert!(matches!(p.input(Input::Update), Request::InstallNative { id, .. } if id == "a.one"));
}

#[test]
fn screen_reader_keeps_row_and_detail_for_updates_and_installed_problems() {
    let doc = r#"{
        "installed": [
            {"id":"a.one","name":"One","version":"1.2.3","author":"Alice","description":"First","enabled":false,"third_party":true,"third_party_by":"Bob","problem":"Missing libfoo","permissions":["use network"]}
        ]
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_reader(true);
    p.update_notifications(read_updates(
        r#"{"items":[
            {"id":"u.fail","repository":"native","name":"FailPlug","version":"2.0.0","adapter":"native","phase":"failed","message":"Checksum mismatch"},
            {"id":"u.rev","repository":"native","name":"RevPlug","version":"3.0.0","adapter":"native","phase":"review","message":"Adds network"},
            {"id":"a.one","repository":"native","name":"One","version":"1.3.0","adapter":"native","phase":"available"}
        ]}"#
    ).unwrap());

    // Installed row & detail.
    let (lines, at) = p.left_lines(10);
    let Line::Row { text, .. } = &lines[at.unwrap()] else { panic!("expected row"); };
    assert!(text.contains("1.2.3"), "missing version in row: {text}");
    assert!(text.contains("Third-party by Bob"), "missing third-party in row: {text}");
    assert!(text.contains("Missing libfoo"), "missing problem in row: {text}");
    let det = p.reader_detail().unwrap_or_default();
    assert!(det.contains("Missing libfoo"), "missing problem in detail: {det}");

    // Updates failed & review rows & detail, plus installed author and permissions.
    p.input(Input::Tab);
    p.input(Input::Tab);
    let (ulines, uat) = p.left_lines(10);
    let Line::Row { text: ut1, marks: um1, .. } = &ulines[uat.unwrap()] else { panic!("expected row"); };
    assert!(ut1.contains("2.0.0"), "missing update version in row: {ut1}");
    assert_eq!(um1, "Update failed; the previous version is kept");
    let udet1 = p.reader_detail().unwrap_or_default();
    assert!(udet1.contains("2.0.0") && udet1.contains("Update failed; the previous version is kept"), "{udet1}");

    p.input(Input::Down);
    let (ulines2, uat2) = p.left_lines(10);
    let Line::Row { text: ut2, marks: um2, .. } = &ulines2[uat2.unwrap()] else { panic!("expected row"); };
    assert!(ut2.contains("3.0.0"), "missing review version in row: {ut2}");
    assert_eq!(um2, "Permission review required");
    let udet2 = p.reader_detail().unwrap_or_default();
    assert!(udet2.contains("3.0.0") && udet2.contains("Permission review required"), "{udet2}");

    p.input(Input::Down);
    let udet3 = p.reader_detail().unwrap_or_default();
    assert!(udet3.contains("Author: Alice"), "updates reader_detail missing author: {udet3}");
    assert!(udet3.contains("It asks to be allowed to: use network"), "updates reader_detail missing permissions: {udet3}");
}

#[test]
fn settings_need_full_width_matches_copy_row_drawing_at_limit() {
    let code_36 = "0123456789abcdef0123456789abcdef1234";
    let code_35 = "0123456789abcdef0123456789abcdef123";
    for (val, right_w, want_full) in [(code_36, 53usize, true), (code_35, 53usize, false)] {
        let doc = format!(
            r#"{{"installed":[{{"id":"demo","name":"Demo","version":"1.0","enabled":true,"settings":true}}],"settings_id":"demo",
                "form":{{"revision":1,"form":{{"fields":[{{"key":"id","label":"ID","control":{{"type":"copy"}}}}]}},"values":{{"id":"{val}"}}}}}}"#
        );
        let snap = read(&doc).unwrap();
        let mut p = Model::new(snap.clone());
        p.input(Input::Settings);
        p.update(snap);
        assert_eq!(p.settings_need_full_width(right_w), want_full, "len={}, right_w={right_w}", val.len());
    }
}

#[test]
fn installed_plugin_detail_reads_state_on_and_state_off() {
    let mut p = page();
    let (on_lines, _) = p.detail_lines(60, 20);
    assert!(on_lines.contains(&DetailLine::Text("State: on".into())), "{on_lines:?}");
    p.input(Input::Down); // Two (enabled: false)
    let (off_lines, _) = p.detail_lines(60, 20);
    assert!(off_lines.contains(&DetailLine::Dim("State: off".into())), "{off_lines:?}");
}

#[test]
fn long_plugin_id_split_at_third_head_line_gets_no_space_in_body() {
    let long_id = "com.example.very.long.plugin.identifier.without.any.spaces.spanning.past.the.third.head.line.end";
    let doc = format!(
        r#"{{"installed":[{{"id":"{long_id}","name":"Plugin Name That Wraps Onto Two Lines Easily","version":"1.0","enabled":false,"permissions":["access network"]}}]}}"#
    );
    let mut p = Model::new(read(&doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.input(Input::Toggle);
    let mut snap = read(&doc).unwrap();
    snap.approval = Some(Approval {
        id: long_id.into(),
        name: "Plugin Name That Wraps Onto Two Lines Easily".into(),
        version: "1.0".into(),
        permissions: vec!["access network".into()],
        revision: "rev-long-id".into(),
        complete: true,
        update: false,
        local_update: false,
        path: String::new(),
        repository: String::new(),
    });
    p.update(snap);
    let q = drawn(&mut p, 32, 20);
    assert_eq!(q.head.len(), 3, "{q:?}");
    assert!(q.head[2].ends_with('…'), "{q:?}");
    let head_prefix = q.head[2].trim_end_matches('…');
    let body_joined = q.body.join("");
    let combined = format!("{}{head_prefix}{body_joined}", q.head[1]);
    assert!(combined.contains(long_id), "long id was broken with a space or dropped:\ncombined={combined}\nq={q:?}");
}

#[test]
fn settings_need_full_width_uses_grapheme_width_for_arabic_pairs() {
    // 18 "لا" pairs: str::width() is 18, grapheme text_width() is 36.
    let label = "لا".repeat(18);
    let code = "1234567890";
    // At right_w = 53, copy_text_room(53, 4) = 43.
    // format!("{label}: {code}") has text_width 36 + 2 + 10 = 48 > 43 (whereas str::width() is 18 + 2 + 10 = 30 <= 43).
    let doc = format!(
        r#"{{"installed":[{{"id":"demo","name":"Demo","version":"1.0","enabled":true,"settings":true}}],"settings_id":"demo",
            "form":{{"revision":1,"form":{{"fields":[{{"key":"id","label":"{label}","control":{{"type":"copy"}}}}]}},"values":{{"id":"{code}"}}}}}}"#
    );
    let snap = read(&doc).unwrap();
    let mut p = Model::new(snap.clone());
    p.input(Input::Settings);
    p.update(snap);
    assert!(p.settings_need_full_width(53));
}

#[test]
fn added_repository_is_shown_on_catalog_row_even_for_updates() {
    let doc = r#"{
        "repositories": [{"id": "extra", "url": "https://plugins.example.test/index.json"}],
        "native_catalog": [
            {"id": "a.one", "name": "One", "version": "1.0", "repository_id": "extra"},
            {"id": "b.two", "name": "Two", "version": "2.0", "repository_id": "extra", "update": true}
        ]
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.input(Input::Tab);
    let (lines, _) = p.lines(10);
    let rows: Vec<_> = lines
        .iter()
        .filter_map(|l| match l {
            Line::Row { text, marks, .. } => Some((text.as_str(), marks.as_str())),
            _ => None,
        })
        .collect();
    assert!(rows[0].0.contains("plugins.example.test/index.json"), "{rows:?}");
    assert!(!rows[0].1.contains("runs here"), "{rows:?}");
    assert!(rows[1].0.contains("plugins.example.test/index.json"), "{rows:?}");
    assert_eq!(rows[1].1, "update");
}

#[test]
fn third_party_warning_lives_in_question_body() {
    let doc = r#"{
        "native_catalog": [{
            "id": "ext.long",
            "name": "Very Long Third Party Plugin Name That Fills Multiple Lines Easily",
            "version": "1.0",
            "repository_id": "third-party",
            "third_party": true,
            "third_party_by": "Independent Author"
        }]
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_arm(Duration::ZERO);
    p.input(Input::Tab);
    p.input(Input::Install);
    let q = drawn(&mut p, 40, 12);
    assert!(
        q.body.join(" ").contains("not chiltuipa."),
        "warning should be in body: {q:?}"
    );
}

#[test]
fn compatible_plugin_question_shows_version() {
    let mut p = inspecting();
    p.update(with_proposal(Some(proposal("repo1", "perm", "ok.test")), false));
    let q = drawn(&mut p, 80, 12);
    assert!(
        q.body.iter().any(|l| l.contains("Version: 2.0")),
        "missing version in compatible question: {q:?}"
    );
}

#[test]
fn submit_settings_refuses_mismatched_plugin_id() {
    let doc = r#"{
        "installed": [{"id":"srv","name":"Srv","version":"1.0","enabled":true,"settings":true}],
        "settings_id": "srv",
        "form": {"revision": 1, "form": {"fields": [{"key":"pass","label":"Pass","required":true,"control":{"type":"secret","max_length":64}}], "actions": []}, "values": {}}
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.input(Input::Settings);
    p.update(read(doc).unwrap());
    for c in "secret".chars() {
        p.input(Input::Char(c));
    }
    let mut called = false;
    let res = p.with_submission("other", "save", &["pass".into()], &serde_json::json!(1), |_, _| {
        called = true;
    });
    assert!(res.is_none());
    assert!(!called);
}

#[test]
fn installed_key_line_fits_with_quit_and_export_prompt_says_save() {
    let mut p = page();
    p.set_width(80);
    let hint = p.keys_hint();
    assert!(hint.contains("Esc close"), "{hint}");
    assert!(
        hint.chars().count() + " · quit Ctrl+Q or :q".chars().count() <= 80,
        "hint too wide for 80 cols: {hint} ({})",
        hint.chars().count()
    );
    p.set_width(160);
    let wide = p.keys_hint();
    assert!(wide.contains("s settings") && wide.contains("u remove"), "{wide}");
    assert_eq!(wide.split(" · ").count(), hint.split(" · ").count(), "the mouse finds the keys by their place");
    p.step = Step::ExportPrompt {
        id: "a.one".into(),
        input: String::new(),
    };
    let eh = p.keys_hint();
    assert!(eh.contains("Enter save"), "{eh}");
    assert!(!eh.contains("Enter install"), "{eh}");
}

#[test]
fn wizard_text_above_first_control_stays_visible_and_device_codes_are_spoken() {
    let doc = r#"{
        "installed": [{"id":"srv","name":"Srv","version":"1.0","enabled":true,"settings":true}],
        "settings_id": "srv",
        "form": {
            "revision": 1,
            "wizard": {"steps": [{"label":"Auth","state":"active"}], "step": 1, "title": "Sign in", "description": "Enter this code on the web page."},
            "form": {
                "fields": [{"key":"code","label":"Device code","required":false,"control":{"type":"copy"}}],
                "actions": []
            },
            "values": {"code": "ABCD-1234"}
        }
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.set_reader(true);
    p.input(Input::Settings);
    p.update(read(doc).unwrap());
    let (lines, at) = p.lines(10);
    assert!(
        lines.iter().any(|l| matches!(l, Line::Form(FormLine::Status { label, .. }) if label.contains("Sign in"))),
        "wizard header scrolled out of reach: {lines:?} at={at:?}"
    );
    assert_eq!(p.prompt(), "Device code: ABCD-1234");
}

#[test]
fn updates_check_clears_notice_when_done_and_working_keeps_installing() {
    let mut p = page();
    p.input(Input::CheckUpdates);
    assert!(p.notice.contains("Checking"), "{}", p.notice);
    p.update_notifications(read_updates(r#"{"checked": 1, "items": []}"#).unwrap());
    assert!(!p.notice.contains("Checking"), "{}", p.notice);
    assert!(p.notice.contains("No plugin updates available."), "{}", p.notice);

    let mut snap = read(r#"{"installed":[],"native_catalog":[{"id":"p.one","name":"One","version":"1.0","repository_id":"native"}]}"#).unwrap();
    let mut q = Model::new(snap.clone());
    q.input(Input::Tab);
    assert!(matches!(q.input(Input::Install), Request::InstallNative { .. }));
    snap.working = true;
    q.update(snap);
    q.step = Step::Installing("p.one".into(), Instant::now() - Duration::from_secs(60));
    assert!(!q.tick(), "slow working download should not time out");
}

#[test]
fn a_held_backspace_never_clears_the_stored_secret() {
    let field = r#"{"key":"pass","label":"Password","required":false,"control":{"type":"secret","max_length":64}}"#;
    // One repeat more or less must not matter.
    for repeats in 4..=9 {
        let values = submitted(field, "{}", &["pass"], |p| {
            for c in "abc".chars() {
                p.input(Input::Char(c));
            }
            for _ in 0..repeats {
                p.input(Input::Backspace);
            }
        });
        assert!(values.get("pass").is_none(), "{repeats}: {values}");
    }
}

#[test]
fn delete_is_taken_back_by_typing_or_backspace_and_ignored_on_a_required_secret() {
    let optional = r#"{"key":"pass","label":"Password","required":false,"control":{"type":"secret","max_length":64}}"#;
    let values = submitted(optional, "{}", &["pass"], |p| {
        p.input(Input::Clear);
        assert_eq!(p.prompt(), "Password, clear");
        p.input(Input::Backspace);
        assert!(p.prompt().contains("Delete clears the stored value"), "{}", p.prompt());
    });
    assert!(values.get("pass").is_none(), "{values}");
    let values = submitted(optional, "{}", &["pass"], |p| {
        p.input(Input::Clear);
        p.input(Input::Char('x'));
    });
    assert_eq!(values["pass"], "x");
    let required = r#"{"key":"pass","label":"Password","required":true,"control":{"type":"secret","max_length":64}}"#;
    let values = submitted(required, "{}", &["pass"], |p| {
        p.input(Input::Char('x'));
        p.input(Input::Clear);
    });
    assert_eq!(values["pass"], "x");
}

#[test]
fn optional_secret_can_be_cleared_with_delete_also_when_held() {
    let values = submitted(
        r#"{"key":"pass","label":"Password","required":false,"control":{"type":"secret","max_length":64}}"#,
        "{}",
        &["pass"],
        |p| {
            for c in "abc".chars() {
                p.input(Input::Char(c));
            }
            p.input(Input::Clear);
            p.input(Input::Clear);
        },
    );
    assert_eq!(values["pass"], "");
}

#[test]
fn catalog_refuses_unavailable_plugin_and_loading_form_refuses_second_submission() {
    let doc = r#"{
        "native_catalog": [{
            "id": "app.chilpa.proc",
            "name": "Proc",
            "version": "1.0",
            "repository_id": "native",
            "unavailable": "Process plugins need /usr/bin/bwrap, which is not installed."
        }]
    }"#;
    let mut p = Model::new(read(doc).unwrap());
    p.input(Input::Tab);
    assert_eq!(p.input(Input::Install), Request::Nothing);
    assert!(p.notice.contains("bubblewrap"), "{}", p.notice);

    let form_doc = r#"{
        "installed": [{"id":"srv","name":"Srv","version":"1.0","enabled":true,"settings":true}],
        "settings_id": "srv",
        "settings_loading_id": "srv",
        "form": {"revision": 1, "form": {"fields": [], "actions": [{"key":"save","label":"Save","fields":[]}]}, "values": {}}
    }"#;
    let mut fp = Model::new(read(form_doc).unwrap());
    fp.input(Input::Settings);
    fp.update(read(form_doc).unwrap());
    assert_eq!(fp.input(Input::Enter), Request::Nothing);
}

#[test]
fn a_plugin_asked_for_before_the_list_came_gets_the_cursor_unless_a_key_was_pressed() {
    let list = r#"{"installed":[{"id":"a","name":"A"},{"id":"b","name":"B"}]}"#;
    for pressed in [false, true] {
        let mut p = Model::new(Snapshot::default());
        p.select("b");
        if pressed {
            p.input(Input::Up);
        }
        p.update(read(list).unwrap());
        assert_eq!(p.current().map(|i| i.id.as_str()), Some(if pressed { "a" } else { "b" }));
        p.select("a");
        p.update(read(list).unwrap());
        assert_eq!(p.current().map(|i| i.id.as_str()), Some("a"), "it was asked for once");
    }
}
