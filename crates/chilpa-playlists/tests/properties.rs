//! The parsers on any text.

use chilpa_playlists::{
    clean, marked, parse, plain, Choice, Command, PickError, Picker, Target, Why, MAX_NAME,
    MAX_ORIGIN,
};
use proptest::prelude::*;

proptest! {
    #[test]
    fn a_clean_name_is_trimmed_plain_and_stays_the_same(text in ".{0,300}") {
        if let Ok(name) = clean(&text) {
            prop_assert_eq!(name.trim(), name.as_str());
            prop_assert!(!name.is_empty() && name.chars().count() <= MAX_NAME);
            prop_assert!(!name.chars().any(char::is_control));
            prop_assert_eq!(clean(&name), Ok(name.clone()));
        }
    }

    #[test]
    fn the_command_parser_never_panics_and_names_come_out_clean(text in "\\PC{0,120}", verb in prop::sample::select(vec!["playlist new ", "playlist create ", "playlist add ", "playlists ", "playlist "])) {
        let _ = parse(&text);
        match parse(&format!("{verb}{text}")) {
            Ok(Some(Command::New(name))) => prop_assert_eq!(clean(&name), Ok(name.clone())),
            Ok(Some(Command::Add(typed))) => prop_assert!(!typed.chars().any(char::is_control)),
            _ => {}
        }
    }

    #[test]
    fn a_line_not_about_playlists_is_left_alone(text in "[a-oq-z][a-z ]{0,30}") {
        prop_assume!(!text.starts_with("playlist"));
        prop_assert_eq!(parse(&text), Ok(None));
    }

    #[test]
    fn the_picker_cursor_stays_on_a_row_and_a_choice_is_one_of_the_rows(
        names in prop::collection::vec("[A-Za-z ]{1,12}", 0..6),
        typed in "\\PC{0,20}",
        downs in 0usize..10,
    ) {
        let targets: Vec<Target> = names.iter().enumerate().map(|(i, name)| Target { id: i as i64 + 1, name: name.clone(), present: 0, accepts: i % 2 == 0, origin: String::new(), why: None }).collect();
        let mut picker = Picker::new(targets.clone(), &typed);
        for _ in 0..downs {
            picker.down();
        }
        let rows = picker.rows();
        prop_assert!(rows.is_empty() || picker.cursor() < rows.len());
        match picker.choice() {
            Ok(Choice::Existing(id)) => prop_assert!(targets.iter().any(|t| t.id == id && t.accepts)),
            Ok(Choice::New(name)) => prop_assert_eq!(clean(&name), Ok(name.clone())),
            Err(_) => {}
        }
    }

    #[test]
    fn an_origin_is_plain_short_and_at_the_end(detail in "[A-Za-z0-9 ]{0,20}", origin in "\\PC{0,120}\u{1b}?\n?") {
        let line = marked(&detail, &origin);
        let said = plain(&origin, MAX_ORIGIN);
        prop_assert!(!line.chars().any(char::is_control));
        prop_assert!(said.chars().count() <= MAX_ORIGIN);
        if said.is_empty() {
            prop_assert_eq!(line, detail);
        } else {
            prop_assert!(line.ends_with(&said));
        }
        prop_assert_eq!(plain(&said, MAX_ORIGIN), said.clone());
    }

    #[test]
    fn a_playlist_that_cannot_take_tracks_is_never_chosen_and_says_why(name in "[A-Za-z]{1,10}", why in prop::sample::select(vec![Why::ReadOnly, Why::NotNow, Why::OtherSource, Why::NotHere])) {
        let target = Target { id: -7, name: name.clone(), present: 0, accepts: false, origin: "Home".into(), why: Some(why) };
        let picker = Picker::new(vec![target], &name);
        prop_assert_eq!(picker.choice(), Err(PickError::NotAccepted(name, why)));
    }
}
