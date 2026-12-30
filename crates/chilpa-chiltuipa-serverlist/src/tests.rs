use super::*;

fn server(id: i64, name: &str) -> ServerRow {
    ServerRow {
        id,
        provider: "subsonic".into(),
        name: name.into(),
        product: "Navidrome 0.64.2".into(),
        address: "https://music.example".into(),
        icon: "server".into(),
        reachable: true,
        enabled: true,
        syncing: false,
        tracks: 3,
        albums: 1,
        orphans: 0,
        state: "3 tracks in 1 records".into(),
        unencrypted: false,
    }
}

fn setup(step: &str) -> ServerSetup {
    ServerSetup { step: step.into(), ..ServerSetup::default() }
}

fn type_in(m: &mut Model, text: &str) {
    text.chars().for_each(|c| {
        m.input(Input::Char(c));
    });
}

fn adding(kind: char) -> Model {
    let mut m = Model::new(&[]);
    m.input(Input::Char('a'));
    m.input(Input::Char(kind));
    m
}

fn row(name: &str, text: &str, marks: &str) -> Row {
    Row { id: 1, enabled: !marks.starts_with("off"), name: name.into(), text: text.into(), marks: marks.into() }
}

#[test]
fn rows_say_what_is_wrong_in_words() {
    let mut a = server(1, "Home");
    a.reachable = false;
    assert_eq!(rows(&[a]), vec![row("Home", "Navidrome 0.64.2 · https://music.example · 3 tracks in 1 records", "does not answer")]);
    let mut b = server(1, "Away");
    b.enabled = false;
    b.unencrypted = true;
    b.product.clear();
    assert_eq!(rows(&[b]), vec![row("Away", "https://music.example · 3 tracks in 1 records", "off, plain http")]);
    let mut c = server(1, "Busy");
    c.syncing = true;
    c.reachable = false;
    assert_eq!(rows(&[c])[0].marks, "syncing");
    assert_eq!(rows(&[server(1, "Fine")])[0].marks, "");
}

#[test]
fn what_a_server_says_is_cleaned_and_its_address_is_drawn_without_secrets() {
    let mut s = server(1, "Ho\u{202E}me\u{200B}\u{1b}[31m");
    s.address = "http://u:p@host:4533/path?api_key=x#frag".into();
    s.state = "Could not reach http://u:p@host/?token=abc now".into();
    let r = rows(&[s]);
    assert_eq!(r[0].name, "Home[31m");
    assert_eq!(r[0].text, "Navidrome 0.64.2 · http://host:4533/path · Could not reach http://host/ now");
    assert_eq!(redact("http://u:p@h/?api_key=x"), "http://h/");
    assert_eq!(redact("h.example:4533"), "h.example:4533");
    assert_eq!(redact("https://h/a?b#c"), "https://h/a");
    assert_eq!(clean("a\u{061C}\u{00AD}\u{FEFF}\u{2066}\u{2069}\u{2060}b\u{200F}"), "ab");
    let mut m = adding('1');
    m.follow(&ServerSetup { error: "No answer from http://u:p@h/?api_key=x\u{202E}".into(), link: "https://plex.tv/link?x=1".into(), ..setup("address") });
    assert_eq!((m.step.error.as_str(), m.step.link.as_str()), ("No answer from http://h/", "https://plex.tv/link"));
}

#[test]
fn the_list_asks_for_sync_turn_off_and_removal_of_the_row_under_the_cursor() {
    let mut m = Model::new(&[server(1, "A"), server(2, "B")]);
    m.input(Input::Down);
    m.input(Input::Down);
    assert_eq!(m.at, 1);
    assert_eq!(m.input(Input::Char('s')), Request::Sync(2));
    assert_eq!(m.notice, "");
    assert_eq!(m.input(Input::Char('d')), Request::Enable(2, false));
    assert_eq!(m.input(Input::Char('x')), Request::AskRemoval(2));
    m.input(Input::Up);
    m.input(Input::Up);
    assert_eq!(m.at, 0);
    assert_eq!(m.input(Input::Esc), Request::Close);
    assert_eq!(m.input(Input::Char('q')), Request::Close);
}

#[test]
fn a_server_that_is_off_is_not_asked_to_sync_and_the_page_says_why() {
    let mut off = server(4, "Away");
    off.enabled = false;
    let mut m = Model::new(&[off]);
    assert_eq!(m.input(Input::Char('s')), Request::Nothing);
    assert_eq!(m.notice, "\"Away\" is off. Turn it on with d to sync it.");
    assert_eq!(m.input(Input::Char('d')), Request::Enable(4, true));
}

#[test]
fn an_empty_list_refuses_every_action_on_a_row() {
    let mut m = Model::new(&[]);
    for c in ['s', 'd', 'x', 'j', 'k', 'z'] {
        assert_eq!(m.input(Input::Char(c)), Request::Nothing, "{c}");
    }
    assert_eq!((m.at, m.mode()), (0, &Mode::List));
}

#[test]
fn removal_names_what_goes_and_needs_a_y_and_keeping_says_so() {
    let mut m = Model::new(&[server(7, "Home")]);
    m.confirm_removal(7, r#"{"name":"Home","tracks":12,"albums":3,"plays":5,"playlists":2,"touched":1}"#);
    let Mode::Remove(7, text) = m.mode() else { panic!("{:?}", m.mode) };
    assert_eq!(text, "Remove \"Home\"? These leave the library: tracks 12, albums 3, playlists 2, plays 5. Playlists of yours that hold its songs lose them. y removes, any other key keeps it.");
    assert_eq!(m.input(Input::Char('n')), Request::Nothing);
    assert_eq!((m.mode(), m.notice.as_str()), (&Mode::List, "Kept \"Home\"."));
    // The library could not say it: no question, so no yes, and the listener is told.
    for unread in ["", "not json", "{}", r#"{"name":"Home","tracks":12,"albums":3,"plays":5,"playlists":2}"#] {
        m.notice.clear();
        m.confirm_removal(7, unread);
        assert_eq!((m.mode(), m.notice.as_str()), (&Mode::List, "What leaves the library with \"Home\" could not be read, so nothing was removed. Try again."), "{unread}");
        assert_eq!(m.input(Input::Char('y')), Request::Nothing);
    }
    m.confirm_removal(7, r#"{"tracks":0,"albums":0,"plays":0,"playlists":0,"touched":0}"#);
    let Mode::Remove(_, text) = m.mode() else { panic!() };
    assert!(!text.contains("Playlists of yours"), "{text}");
    assert_eq!(m.input(Input::Char('y')), Request::Remove(7));
    assert_eq!(m.mode(), &Mode::List);
}

#[test]
fn a_removal_question_for_a_server_that_vanished_is_dropped_and_the_cursor_stays_in_range() {
    let mut m = Model::new(&[server(1, "A"), server(2, "B")]);
    m.input(Input::Down);
    m.confirm_removal(2, r#"{"tracks":0,"albums":0,"plays":0,"playlists":0,"touched":0}"#);
    m.update(&[server(1, "A")]);
    assert_eq!((m.mode(), m.notice.as_str(), m.at), (&Mode::List, "The server is gone from the list.", 0));
    m.update(&[]);
    assert_eq!((m.current(), m.at), (None, 0));
}

#[test]
fn a_password_is_typed_hidden_and_never_in_a_request_or_in_debug() {
    let mut m = adding('1');
    type_in(&mut m, "https://music.example");
    assert_eq!(m.input(Input::Enter), Request::Address("https://music.example".into()));
    m.follow(&setup("signin"));
    assert_eq!(m.field, "", "the address is cleared once the step is past");
    type_in(&mut m, "anna");
    m.input(Input::Tab);
    type_in(&mut m, "hunter2");
    assert_eq!(m.secret_len(), 7);
    let request = m.input(Input::Enter);
    assert_eq!(request, Request::SignIn { user: "anna".into(), as_key: false });
    for text in [format!("{request:?}"), format!("{m:?}"), m.keys(), m.notice.clone(), m.field.clone(), m.user.clone()] {
        assert!(!text.contains("hunter2"), "{text}");
    }
    assert!(m.with_secret(|s| s == "hunter2"));
}

#[test]
fn the_secret_never_grows_is_capped_and_is_wiped_on_pop_and_drop() {
    let mut s = Secret::default();
    assert!(s.push('é'));
    let at = s.0.as_ptr();
    while s.push('x') {}
    assert_eq!((s.0.len(), s.0.as_ptr()), (MAX_FIELD, at), "no growth, no move");
    assert!(!s.push('é'));
    s.pop();
    assert_eq!(s.0.len(), MAX_FIELD - 1);
    assert_eq!(format!("{s:?}"), "Secret(hidden)");
    let mut e = Secret::default();
    e.push('é');
    e.pop();
    assert!(e.is_empty());
    assert_eq!(e.0.capacity(), MAX_FIELD);
    let mut m = adding('1');
    m.follow(&setup("signin"));
    m.input(Input::Tab);
    type_in(&mut m, "ab\u{202E}c");
    assert_eq!(m.secret_len(), 3, "a hidden character is refused");
    m.input(Input::Backspace);
    assert_eq!(m.secret_len(), 2);
}

#[test]
fn typed_fields_are_capped_and_take_no_hidden_characters() {
    let mut m = adding('1');
    type_in(&mut m, &"a".repeat(MAX_FIELD + 10));
    type_in(&mut m, "\u{202E}");
    assert_eq!(m.field.len(), MAX_FIELD);
}

#[test]
fn the_password_is_let_go_when_the_setup_moves_on_fails_or_is_cancelled() {
    for later in [setup("libraries"), setup("done"), setup("idle"), ServerSetup { error: "wrong".into(), ..setup("signin") }] {
        let mut m = adding('2');
        m.follow(&setup("signin"));
        m.input(Input::Tab);
        type_in(&mut m, "secret");
        assert_eq!(m.secret_len(), 6);
        m.follow(&later);
        assert_eq!(m.secret_len(), 0, "kept at {} {}", later.step, later.error);
    }
    let mut m = adding('2');
    m.follow(&setup("signin"));
    m.input(Input::Tab);
    type_in(&mut m, "secret");
    assert_eq!(m.input(Input::Esc), Request::CancelSetup);
    assert_eq!((m.secret_len(), m.mode()), (0, &Mode::List));
}

#[test]
fn the_password_step_sends_on_y_and_cancels_on_n_and_ignores_the_rest() {
    let mut m = adding('1');
    m.follow(&setup("signin"));
    type_in(&mut m, "anna");
    m.input(Input::Tab);
    type_in(&mut m, "pw");
    m.follow(&setup("password"));
    assert_eq!(m.secret_len(), 2, "kept for the question");
    assert_eq!(m.input(Input::Char('x')), Request::Nothing);
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.input(Input::Char('y')), Request::SendPassword { user: "anna".into(), only_here: true });
    assert_eq!(m.input(Input::Char('n')), Request::CancelSetup);
    assert_eq!((m.secret_len(), m.mode()), (0, &Mode::List));
}

#[test]
fn enter_without_a_password_goes_nowhere_and_the_key_switch_is_only_offered_when_the_server_has_keys() {
    let mut m = adding('1');
    m.follow(&setup("signin"));
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    m.input(Input::Tab);
    m.input(Input::Tab);
    assert_eq!(m.focus, 0, "two fields without keys");
    m.input(Input::Up);
    assert_eq!(m.focus, 1);
    m.follow(&ServerSetup { api_key: true, ..setup("signin") });
    m.input(Input::Tab);
    assert_eq!(m.focus, 2);
    m.input(Input::Char(' '));
    assert!(m.as_key);
}

#[test]
fn the_address_needs_something_besides_spaces() {
    let mut m = adding('1');
    type_in(&mut m, "   ");
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    type_in(&mut m, " h ");
    assert_eq!(m.input(Input::Enter), Request::Address("h".into()));
}

#[test]
fn the_kind_menu_ignores_other_keys_and_esc_goes_back() {
    let mut m = Model::new(&[]);
    m.input(Input::Char('a'));
    assert_eq!((m.input(Input::Char('z')), m.mode()), (Request::Nothing, &Mode::Kind));
    assert_eq!((m.input(Input::Esc), m.mode()), (Request::Nothing, &Mode::List));
    m.input(Input::Char('a'));
    assert_eq!(m.input(Input::Char('3')), Request::Begin("plex"));
    assert_eq!(m.step.name, "code");
    m.input(Input::Char('a'));
    assert_eq!(m.mode(), &Mode::Setup);
}

fn choices(names: &[&str]) -> Vec<(String, String, String)> {
    names.iter().map(|n| (n.to_lowercase(), n.to_string(), String::new())).collect()
}

#[test]
fn the_choice_cursor_is_its_own_and_starts_at_the_first_choice() {
    let mut m = Model::new(&[server(1, "A"), server(2, "B")]);
    m.input(Input::Down);
    m.input(Input::Char('a'));
    m.input(Input::Char('3'));
    m.follow(&ServerSetup { choices: choices(&["One", "Two"]), ..setup("servers") });
    assert_eq!((m.at, m.choice), (1, 0));
    assert_eq!(m.input(Input::Enter), Request::Pick("one".into()));
    m.input(Input::Down);
    m.input(Input::Down);
    assert_eq!(m.input(Input::Enter), Request::Pick("two".into()));
}

#[test]
fn libraries_are_all_chosen_at_first_space_turns_one_off_and_none_is_refused() {
    let mut m = adding('1');
    m.follow(&ServerSetup { choices: choices(&["Music", "Live"]), ..setup("libraries") });
    m.input(Input::Down);
    m.input(Input::Char(' '));
    assert_eq!(m.input(Input::Enter), Request::Libraries(vec!["music".into()]));
    m.input(Input::Up);
    m.input(Input::Char(' '));
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    assert_eq!(m.notice, "Choose at least one library.");
}

#[test]
fn a_busy_setup_takes_no_keys_but_escape_and_done_says_which_server_was_added() {
    let mut m = adding('1');
    type_in(&mut m, "x.example");
    m.follow(&ServerSetup { busy: true, ..setup("address") });
    assert_eq!(m.input(Input::Enter), Request::Nothing);
    m.follow(&ServerSetup { product: "Ho\u{202E}me".into(), ..setup("done") });
    assert_eq!((m.mode(), m.notice.as_str()), (&Mode::List, "Added \"Home\"."));
}

#[test]
fn every_state_has_a_key_line() {
    let mut m = Model::new(&[]);
    assert_eq!(m.keys(), "↑↓ move · a add · s sync · d turn off or on · x remove · Esc close");
    m.input(Input::Char('a'));
    assert_eq!(m.keys(), "1 Navidrome or another OpenSubsonic server · 2 Jellyfin · 3 Plex · Esc back");
    m.input(Input::Char('3'));
    assert_eq!(m.keys(), "Waiting for the code to be entered · Esc cancel");
}

#[test]
fn the_prompt_says_what_the_page_waits_for_and_never_the_password() {
    let mut m = Model::new(&[]);
    assert_eq!((m.prompt(), m.typing(), m.asking(), m.selected()), ("No servers yet. Press a to add one.".into(), false, false, None));
    m.input(Input::Char('a'));
    assert_eq!(m.prompt(), m.keys());
    m.input(Input::Char('1'));
    assert_eq!((m.prompt(), m.typing()), ("Address of the server:".into(), true));
    m.step.error = "Nothing answers there.".into();
    assert_eq!(m.prompt(), "Nothing answers there. Address of the server:");
    m.step = Step { name: "signin".into(), api_key: true, ..Step::default() };
    m.focus = 1;
    m.input(Input::Char('s'));
    m.input(Input::Char('7'));
    assert_eq!((m.prompt(), m.typing()), ("Password:".into(), true));
    m.focus = 2;
    assert_eq!((m.prompt(), m.typing()), ("The password is an API key (Space turns it on): no".into(), false));
    m.step = Step { name: "password".into(), ..Step::default() };
    assert!(m.asking() && !m.typing() && m.prompt().starts_with("This server reads only the password itself."), "{}", m.prompt());
    m.step = Step { name: "libraries".into(), choices: vec![("1".into(), "Music".into(), String::new())], ..Step::default() };
    assert_eq!((m.prompt(), m.selected(), m.ticks()), (String::new(), Some(0), true));
}

#[test]
fn page_home_and_end_move_in_the_server_list_and_setup_choices() {
    let servers: Vec<ServerRow> = (0..25).map(|i| server(i + 1, &format!("S{i}"))).collect();
    let mut m = Model::new(&servers);
    assert_eq!(m.at, 0);
    m.input(Input::PageDown);
    assert_eq!(m.at, PAGE_STEP);
    m.input(Input::End);
    assert_eq!(m.at, 24);
    m.input(Input::PageUp);
    assert_eq!(m.at, 24 - PAGE_STEP);
    m.input(Input::Home);
    assert_eq!(m.at, 0);
    m.input(Input::PageUp);
    assert_eq!(m.at, 0);

    let names: Vec<String> = (0..25).map(|i| format!("C{i}")).collect();
    let list: Vec<(String, String, String)> = names.iter().map(|n| (n.to_lowercase(), n.clone(), String::new())).collect();
    for step_name in ["servers", "libraries"] {
        let mut m = adding('1');
        m.follow(&ServerSetup { choices: list.clone(), ..setup(step_name) });
        assert_eq!(m.choice, 0);
        m.input(Input::PageDown);
        assert_eq!(m.choice, PAGE_STEP, "{step_name}");
        m.input(Input::End);
        assert_eq!(m.choice, 24, "{step_name}");
        m.input(Input::PageUp);
        assert_eq!(m.choice, 24 - PAGE_STEP, "{step_name}");
        m.input(Input::Home);
        assert_eq!(m.choice, 0, "{step_name}");
    }
}

#[test]
fn the_cursor_goes_to_a_server_that_is_in_the_list_and_stays_for_one_that_is_not() {
    let mut m = Model::new(&[server(1, "Attic"), server(2, "Cellar")]);
    m.select(2);
    assert_eq!(m.current().unwrap().name, "Cellar");
    m.select(9);
    assert_eq!(m.current().unwrap().name, "Cellar");
}
