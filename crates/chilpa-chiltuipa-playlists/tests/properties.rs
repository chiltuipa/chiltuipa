//! The parsers on any text.

use chilpa_chiltuipa_playlists::block::{gathered, moves_needed, steps, target, with_new, Go};
use chilpa_chiltuipa_playlists::tidy::{doubles, new_songs, order_of};
use chilpa_chiltuipa_playlists::m3u::{asks, best, read, Place, Song, MAX_PATH, MAX_SHOWN};
use chilpa_chiltuipa_playlists::{clean, marked, parse, plain, Choice, Command, PickError, Picker, Target, Why, MAX_NAME, MAX_ORIGIN};
use chilpa_chiltuipa_playlists::Song as Known;
use proptest::prelude::*;

/// The list after the single moves.
fn after(len: usize, moves: &[(usize, usize)]) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..len).collect();
    for &(from, to) in moves {
        let row = rows.remove(from);
        rows.insert(to, row);
    }
    rows
}

proptest! {
    #[test]
    fn the_steps_of_any_order_give_it_and_turned_round_take_it_back(order in Just((0..40usize).collect::<Vec<_>>()).prop_shuffle()) {
        let moves = steps(&order);
        prop_assert!(moves.len() < order.len());
        prop_assert_eq!(moves.len(), moves_needed(&order));
        prop_assert_eq!(&after(order.len(), &moves), &order);
        let back: Vec<_> = moves.iter().rev().map(|&(from, to)| (to, from)).collect();
        let both: Vec<_> = moves.into_iter().chain(back).collect();
        prop_assert_eq!(after(order.len(), &both), (0..order.len()).collect::<Vec<_>>());
    }

    #[test]
    fn a_list_without_its_doubles_has_every_song_once(ids in prop::collection::vec(0..12i64, 0..40)) {
        // Number 0 stands for a file the library does not hold.
        let songs: Vec<Known> = ids.iter().enumerate().map(|(at, &id)| Known { id, path: if id == 0 { format!("/loose/{}", at % 3) } else { format!("/{id}") } }).collect();
        let twice = doubles(&songs);
        let once: Vec<Known> = songs.iter().enumerate().filter(|(at, _)| !twice.contains(at)).map(|(_, song)| song.clone()).collect();
        prop_assert!(doubles(&once).is_empty());
        prop_assert!(songs.iter().all(|song| once.contains(song)));
        prop_assert_eq!(new_songs(&[], &songs), once.clone());
        prop_assert!(new_songs(&once, &songs).is_empty());
    }

    #[test]
    fn a_sorted_list_is_reached_by_its_order(ids in prop::collection::vec(1..20i64, 0..40)) {
        let own: Vec<Known> = ids.iter().map(|&id| Known { id, path: format!("/{id}") }).collect();
        let mut shown = own.clone();
        shown.sort_by_key(|song| song.id);
        let order = order_of(&own, &shown).expect("the same songs");
        let moved: Vec<Known> = after(own.len(), &steps(&order)).into_iter().map(|at| own[at].clone()).collect();
        prop_assert_eq!(moved, shown);
    }

    #[test]
    fn a_block_keeps_every_song_and_both_orders(len in 1..60usize, rows in prop::collection::btree_set(0..60usize, 0..20), at in 0..60usize, up in any::<bool>()) {
        for go in [if up { Go::Up } else { Go::Down }, Go::After(at)] {
            let Some(to) = target(len, &rows, go) else { continue };
            prop_assert!(to < len);
            let order = gathered(len, &rows, to);
            let block: Vec<usize> = order.iter().copied().filter(|row| rows.contains(row)).collect();
            let rest: Vec<usize> = order.iter().copied().filter(|row| !rows.contains(row)).collect();
            prop_assert!(block.windows(2).all(|w| w[0] < w[1]) && rest.windows(2).all(|w| w[0] < w[1]));
            prop_assert_eq!(block.len() + rest.len(), len);
            let first = order.iter().position(|row| *row == block[0]).unwrap();
            prop_assert_eq!(&order[first..first + block.len()], &block[..], "one block");
            prop_assert!(steps(&order).len() <= block.len().min(rest.len()));
            if let (Go::After(at), false) = (go, rows.contains(&at)) {
                prop_assert_eq!(order[first - 1], at, "right after the song that was chosen");
            }
        }
    }

    #[test]
    fn new_songs_stand_at_their_places(len in 0..40usize, places in prop::collection::btree_set(0..50usize, 0..12)) {
        let places: Vec<usize> = places.into_iter().enumerate().filter(|(nth, place)| *place <= len + nth).map(|(_, place)| place).collect();
        let order = with_new(len, &places);
        let mut all = order.clone();
        all.sort_unstable();
        prop_assert_eq!(all, (0..len + places.len()).collect::<Vec<_>>());
        for (nth, place) in places.iter().enumerate() {
            prop_assert_eq!(order[*place], len + nth);
        }
    }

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
    fn a_playlist_file_of_any_bytes_is_read_or_refused_and_its_texts_are_plain(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        if let Ok(list) = read(&bytes) {
            prop_assert!(!list.entries.is_empty());
            for entry in &list.entries {
                prop_assert!(entry.shown.chars().count() <= MAX_SHOWN && !entry.shown.chars().any(char::is_control));
                prop_assert!(!entry.said.chars().any(char::is_control));
                if let Place::Files(ways) = &entry.place {
                    prop_assert!(ways.iter().all(|w| !w.is_empty() && w.len() <= MAX_PATH && !w.chars().any(char::is_control)));
                }
                for ask in asks(entry) {
                    prop_assert_eq!(best(&ask, entry.seconds, &[Song::default()]), None, "a song without a name is never the one");
                }
            }
        }
    }

    #[test]
    fn every_line_that_names_something_is_an_entry_and_no_way_leaves_this_computer(lines in prop::collection::vec("[a-z%25CF/\\\\.: ]{1,20}", 1..12)) {
        let named = lines.iter().filter(|l| !l.trim().is_empty()).count();
        match read(lines.join("\n").as_bytes()) {
            Ok(list) => {
                prop_assert_eq!(list.entries.len(), named);
                for entry in list.entries {
                    if let Place::Files(ways) = entry.place {
                        prop_assert!(ways.iter().all(|w| !w.chars().take(2).all(|c| c == '/' || c == '\\') || w.chars().count() < 2), "{:?}", ways);
                    }
                }
            }
            Err(_) => prop_assert_eq!(named, 0),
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
