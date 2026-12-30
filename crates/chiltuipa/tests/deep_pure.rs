//! Property tests for the code that takes input from outside and needs no
//! facade: the text that is drawn, the terminal's keys and answers, the config
//! file, the sizes of pictures and the grouping of editions.
//!
//! Everything here goes through public functions only, so the modules behind
//! them can be split without touching this file. It holds no file, thread or facade (those are in deep_app.rs), so
//! it can also run under Miri with the smaller cases of `cfg(miri)`; no Miri job runs it yet.
//!
//! The case count is proptest's own: 256 by default, `PROPTEST_CASES` for the
//! nightly run.

use chiltuipa::cells::{self, Cell, Depth, Shapes};
use chiltuipa::config::Config;
use chiltuipa::editions::{self, Song};
use chiltuipa::keys::{plain_terminal_sends, same_byte, to_qt};
use chiltuipa::scale::{self, Linear};
use chiltuipa::{art, term, ui};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MediaKeyCode, ModifierKeyCode};
use proptest::prelude::*;
use ratatui::{buffer::Buffer, layout::Rect, text::Line, widgets::Widget};
use unicode_width::UnicodeWidthStr;

fn config() -> ProptestConfig {
    ProptestConfig {
        // Miri interprets every operation and reads no file.
        cases: if cfg!(miri) { 4 } else { ProptestConfig::default().cases },
        ..ProptestConfig::default()
    }
}

/// What must never reach a cell: a control character (C0, DEL, C1, and so ESC)
/// or a character that reorders the text around it.
fn dangerous(c: char) -> bool {
    c.is_control() || is_bidi(c)
}

fn is_bidi(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Text as a tag, a file name, a plugin or a server may hold it: anything, and
/// a good deal of what a terminal acts on.
fn hostile_text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        8 => any::<char>().prop_map(String::from),
        6 => proptest::sample::select(vec![
            "a", "Z", " ", "0", "\u{1b}", "\u{1b}[31m", "\u{1b}]52;c;aGk=\u{7}", "\u{1b}P>|x\u{1b}\\", "\u{9b}31m", "\u{85}", "\u{7}",
            "\u{7f}", "\n", "\r", "\t", "\0", "\u{8}", "\u{202e}", "\u{202d}", "\u{2066}", "\u{2069}", "\u{200e}", "\u{200f}", "\u{61c}",
            "\u{200b}", "\u{200d}", "\u{feff}", "\u{2028}", "\u{2029}", "e\u{301}", "\u{301}", "\u{ff21}", "夜", "の", "庭", "😀",
            "❤", "❤\u{fe0f}", "👨\u{200d}👩\u{200d}👧", "🇩🇪", "…", "\u{e0041}",
        ]).prop_map(String::from),
    ];
    proptest::collection::vec(piece, 0..(if cfg!(miri) { 8 } else { 40 })).prop_map(|parts| parts.concat())
}

fn small_width() -> impl Strategy<Value = usize> {
    prop_oneof![8 => 0usize..24, 2 => 0usize..400]
}

fn draw_line(text: &str, width: usize) -> Buffer {
    let area = Rect::new(0, 0, width.clamp(1, 400) as u16, 1);
    let mut buffer = Buffer::empty(area);
    Line::raw(ui::fit(text, usize::from(area.width))).render(area, &mut buffer);
    buffer
}

fn cells_of(buffer: &Buffer) -> impl Iterator<Item = &str> {
    buffer.content().iter().map(|cell| cell.symbol())
}

proptest! {
    #![proptest_config(config())]

    // --- the text that is drawn ------------------------------------------

    /// No control character, so no ESC, no C1 and no BEL, comes out of `fit`,
    /// and the result fills its columns exactly, as the terminal counts them.
    #[test]
    fn fit_drops_every_control_character_and_fills_its_width(text in hostile_text(), width in small_width()) {
        let out = ui::fit(&text, width);
        prop_assert!(!out.chars().any(char::is_control), "{out:?}");
        let columns = out.width();
        prop_assert_eq!(columns, width, "{:?} in {} columns gave {:?}", text, width, out);
    }

    /// Text that fits and holds nothing to drop comes back as it is.
    #[test]
    fn fit_keeps_plain_text_that_fits(text in "[ -~夜の庭é]{0,30}", extra in 0usize..8) {
        let width = text.width() + extra;
        let out = ui::fit(&text, width);
        prop_assert_eq!(out.trim_end(), text.trim_end());
        prop_assert_eq!(out.width(), width);
    }

    /// What is cut is cut with the ellipsis, and never to nothing but it.
    #[test]
    fn fit_marks_a_cut(text in "[a-z夜の庭]{1,60}", width in 1usize..30) {
        prop_assume!(text.width() > width);
        let out = ui::fit(&text, width);
        prop_assert!(out.trim_end().ends_with('…'), "{out:?}");
        prop_assert!(out.width() <= width);
    }

    /// The cells of a drawn line hold no control character, in whatever
    /// width the line is drawn.
    #[test]
    fn a_drawn_line_has_no_control_character_in_any_cell(text in hostile_text(), width in 1usize..80) {
        let buffer = draw_line(&text, width);
        for symbol in cells_of(&buffer) {
            prop_assert!(!symbol.chars().any(char::is_control), "{symbol:?} from {text:?}");
        }
    }

    /// The same for the characters that reorder the text around them.
    ///
    /// Fault found by this property: `fit` and the paste of the command line
    /// drop what `char::is_control` calls a control character and nothing
    /// else, so U+202E (right-to-left override) and the other bidirectional
    /// controls of tags, file names and server texts reach the screen and
    /// reorder what follows. Both drop them now.
    #[test]
    fn a_drawn_line_has_no_bidi_control_in_any_cell(text in hostile_text(), width in 1usize..80) {
        let buffer = draw_line(&text, width);
        for symbol in cells_of(&buffer) {
            prop_assert!(!symbol.chars().any(is_bidi), "{symbol:?} from {text:?}");
        }
    }

    /// A terminal counts a cell for each grapheme (an emoji with a variation
    /// selector is two cells wide where its base character alone is one), so
    /// the line must not be wider than the room as the string counts it.
    ///
    /// Fault this property found: `fit` added up the width of single
    /// characters, which is narrower than the string's for "❤\u{fe0f}" and
    /// the like, so a line of them is drawn wider than the room it was cut
    /// for.
    #[test]
    fn fit_never_draws_wider_than_its_room(text in hostile_text(), width in small_width()) {
        let out = ui::fit(&text, width);
        prop_assert!(out.width() <= width, "{:?} is {} columns for {}: {:?}", text, out.width(), width, out);
    }

    // --- the terminal's keys ---------------------------------------------

    #[test]
    fn any_key_event_is_translated_or_refused_and_never_panics(event in key_event()) {
        let qt = to_qt(&event);
        let _ = same_byte(&event);
        match (event.code, qt) {
            (KeyCode::Char(typed), Some(key)) => {
                prop_assert_eq!(key.text, typed.to_string());
                prop_assert!(key.key == 0 || typed.is_ascii());
                prop_assert!(key.key >= 0);
            }
            (KeyCode::F(_) | KeyCode::Media(_) | KeyCode::Modifier(_) | KeyCode::Null | KeyCode::CapsLock | KeyCode::Insert
                | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End, qt) => prop_assert!(qt.is_none()),
            (_, Some(key)) => prop_assert!(key.text.is_empty()),
            (_, None) => {}
        }
    }

    #[test]
    fn a_shortcut_as_shown_never_panics_whatever_it_says(shown in hostile_text()) {
        let sends = plain_terminal_sends(&shown);
        prop_assert!(sends || shown.starts_with("Ctrl + "), "{shown:?} is plain unless it is a Ctrl shortcut");
    }

    #[test]
    fn a_shortcut_with_a_prefix_never_panics(prefix in proptest::sample::select(vec!["Ctrl + ", "Ctrl + Shift + ", "Ctrl + Alt + ", "Alt + ", ""]), rest in hostile_text()) {
        let sends = plain_terminal_sends(&format!("{prefix}{rest}"));
        prop_assert!(sends || prefix.starts_with("Ctrl + "), "{prefix:?}{rest:?}");
    }

    // --- what the terminal answers ----------------------------------------

    #[test]
    fn any_bytes_from_a_terminal_are_read_without_a_panic(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let (_, _, cell) = term::read_terminal_answers(&bytes);
        if let Some((width, height)) = cell {
            prop_assert!(width > 2 && height > 4);
        }
    }

    /// Keys typed among the terminal's answers all come out, in order, and the answers are not touched.
    #[test]
    fn keys_typed_among_the_answers_are_all_kept(keys in proptest::collection::vec(proptest::sample::select(vec!["a", "Z", "7", " ", "é", "\r", "\x1b[A", "\x1b[5~", "\x1bOB", "\x1b[1;5C", "\x1bx", "\x1b", "\x1b]", "\x1bP"]), 6), put in proptest::collection::vec(any::<bool>(), 6)) {
        let answers = ["\x1bP>|VTE(8401)\x1b\\", "\x1b]11;rgb:1e1e/1e1e/2020\x1b\\", "\x1b[4;748;1100t", "\x1b[8;34;110t", "\x1b[?61;1;21;22;28c"];
        let (mut said, mut typed) = (String::new(), String::new());
        for slot in 0..6 {
            if put[slot] {
                said.push_str(keys[slot]);
                typed.push_str(keys[slot]);
            }
            if let Some(answer) = answers.get(slot) {
                said.push_str(answer);
            }
        }
        let (found, rest) = chiltuipa::typed::split_answers(said.as_bytes());
        prop_assert_eq!(found, answers.concat().into_bytes());
        prop_assert_eq!(rest, typed.into_bytes());
    }

    /// Answers cut from the real shape, with the pieces in any order and the
    /// numbers anything, are the likelier trouble.
    #[test]
    fn answers_made_of_the_right_pieces_are_read_without_a_panic(
        pieces in proptest::collection::vec(proptest::sample::select(vec![
            "\x1bP>|", "VTE(8401)", "\x1b\\", "\x1b]11;rgb:", "1e1e/", "ffff/", "2020", "\x07", "\x1b[4;", "\x1b[8;", "748;", "1100", "t", ";", "0", "65535", "70000", "-1",
            "\x1b[?61;1c", "\x1b[?", "c", "é", "/", "zz",
        ]), 0..24),
    ) {
        let said = pieces.concat();
        let (_, _, cell) = term::read_terminal_answers(said.as_bytes());
        if let Some((width, height)) = cell {
            prop_assert!(width > 2 && height > 4, "{said:?} gave a cell of {width}x{height}");
        }
    }

    #[test]
    fn a_terminal_name_of_any_kind_gets_shapes_and_an_art_choice_never_a_panic(name in hostile_text()) {
        let shapes = term::shapes(&name);
        if name.starts_with("ghostty") {
            prop_assert_eq!(shapes, Shapes::Octants);
        }
        let wanted = term::Wanted::named(&name);
        let known = ["auto", "kitty", "iterm", "sixel", "cells", "off"].contains(&name.as_str());
        prop_assert_eq!(wanted.is_some(), known, "{:?}", name);
    }

    // --- the config file --------------------------------------------------

    #[test]
    fn any_config_text_is_read_without_a_panic_and_comes_back_the_same(text in hostile_text()) {
        let config = Config::parse(&text);
        prop_assert_eq!(Config::parse(&config.write()), config.clone());
        prop_assert_eq!(Config::parse(&config.write()).write(), config.write());
    }

    #[test]
    fn config_lines_of_the_right_shape_follow_their_last_word(
        lines in proptest::collection::vec(("(keyline|keylin|#keyline| keyline |Keyline|)", "(=|)", "(on|off|false|true|no|yes|0|1| off |OFF|)"), 0..8),
    ) {
        let text: String = lines.iter().map(|(key, eq, value)| format!("{key}{eq}{value}\n")).collect();
        let config = Config::parse(&text);
        let last = lines.iter().rev().find(|(key, eq, _)| key.trim() == "keyline" && eq.starts_with('='));
        match last {
            Some((_, _, value)) => prop_assert_eq!(config.keyline, !matches!(value.trim(), "off" | "false" | "no" | "0")),
            None => prop_assert!(config.keyline, "the default is on: {text:?}"),
        }
    }

    // --- sizes of pictures -------------------------------------------------

    #[test]
    fn a_picture_of_any_size_fits_any_room_and_is_never_empty(picture in (any::<u32>(), any::<u32>()), room in (any::<u32>(), any::<u32>())) {
        let (width, height) = art::fitted(picture, room);
        prop_assert!(width >= 1 && height >= 1);
        prop_assert!(width <= room.0.max(1) && height <= room.1.max(1), "{picture:?} in {room:?} gave {width}x{height}");
    }

    #[test]
    fn a_picture_keeps_its_shape_in_a_room_that_allows_it(picture in (500u32..5000, 500u32..5000), room in (50u32..5000, 50u32..5000)) {
        let (width, height) = art::fitted(picture, room);
        let (wanted, got) = (f64::from(picture.0) / f64::from(picture.1), f64::from(width) / f64::from(height));
        // Each side is rounded to a whole pixel, at most half a pixel off.
        let slack = 1.0 / f64::from(width.min(height)) + 1e-9;
        prop_assert!((got / wanted - 1.0).abs() <= slack, "{picture:?} in {room:?} gave {width}x{height}");
        prop_assert!(width == room.0 || height == room.1, "neither side fills the room: {picture:?} in {room:?} gave {width}x{height}");
    }

    #[test]
    fn a_value_survives_the_trip_through_light_and_odd_values_do_not_panic(value in any::<u8>(), light in any::<f32>()) {
        prop_assert_eq!(scale::to_srgb(scale::to_linear(value)), value);
        let _ = scale::to_srgb(light);
        let e = scale::encoded(light);
        prop_assert!(light.is_nan() || (0.0..=1.0).contains(&e), "{light} gave {e}");
    }

    #[test]
    fn resizing_gives_the_size_asked_for_and_keeps_light_in_range(
        source in (1u32..(if cfg!(miri) { 4 } else { 40 }), 1u32..(if cfg!(miri) { 4 } else { 40 })),
        target in (0u32..(if cfg!(miri) { 6 } else { 90 }), 0u32..(if cfg!(miri) { 6 } else { 90 })),
        seed in any::<u8>(),
    ) {
        let art = image::RgbImage::from_fn(source.0, source.1, |x, y| image::Rgb([(x as u8).wrapping_mul(seed), (y as u8).wrapping_add(seed), seed ^ (x ^ y) as u8]));
        let light = scale::resize(&art, target.0, target.1);
        let wanted = if target == source { source } else { (target.0.max(1), target.1.max(1)) };
        prop_assert_eq!(light.dimensions(), wanted);
        let back = scale::finished(&light);
        prop_assert_eq!(back.dimensions(), wanted);
    }

    /// A picture without a single pixel is one no decoder gives, but the
    /// resizer is asked for it all the same by a bad cover.
    #[test]
    fn resizing_a_picture_with_no_pixels_does_not_panic(
        (width, height) in prop_oneof![(Just(0u32), 0u32..3), (0u32..3, Just(0u32))],
        to in (0u32..4, 0u32..4),
    ) {
        let light = scale::resize(&image::RgbImage::new(width, height), to.0, to.1);
        prop_assert!(light.width() <= to.0.max(1).max(width) && light.height() <= to.1.max(1).max(height));
    }

    #[test]
    fn cells_of_any_picture_are_whole_and_drawn_inside_their_area(
        size in (0u32..(if cfg!(miri) { 5 } else { 21 }), 0u32..(if cfg!(miri) { 9 } else { 25 })),
        shape in proptest::sample::select(vec![Shapes::Octants, Shapes::Quadrants, Shapes::Halves]),
        depth in proptest::sample::select(vec![Depth::True, Depth::Indexed]),
        values in proptest::collection::vec(prop_oneof![9 => 0.0f32..=1.0, 1 => proptest::sample::select(vec![-1.0f32, 2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, 1.0])], 3 * 21 * 25),
        area in (0u16..30, 0u16..14),
    ) {
        let mut at = values.iter().copied().cycle();
        let mut light = Linear::new(size.0, size.1);
        for pixel in light.pixels_mut() {
            pixel.0 = [at.next().unwrap(), at.next().unwrap(), at.next().unwrap()];
        }
        let picture = cells::picture(&light, shape, depth);
        let (across, down) = shape.grid();
        prop_assert_eq!((u32::from(picture.columns), u32::from(picture.rows)), (size.0 / across, size.1 / down));
        prop_assert_eq!(picture.cells.len(), usize::from(picture.columns) * usize::from(picture.rows));
        for Cell { sign, front, back } in &picture.cells {
            prop_assert!(!dangerous(*sign), "{sign:?}");
            if depth == Depth::Indexed {
                prop_assert!(matches!(front, ratatui::style::Color::Indexed(16..=255)) && matches!(back, ratatui::style::Color::Indexed(16..=255)));
            }
        }
        let canvas = Rect::new(0, 0, 30, 14);
        let mut buffer = Buffer::empty(canvas);
        picture.draw(Rect::new(2, 1, area.0.min(28), area.1.min(13)), &mut buffer);
        // Nothing outside the area asked for is touched.
        for (i, cell) in buffer.content().iter().enumerate() {
            let (x, y) = ((i % 30) as u16, (i / 30) as u16);
            if !(2..2 + area.0.min(28)).contains(&x) || !(1..1 + area.1.min(13)).contains(&y) {
                prop_assert_eq!(cell.symbol(), " ");
            }
        }
    }

    // --- editions ---------------------------------------------------------

    /// Every track is in one list and only one, whatever the folder holds.
    #[test]
    fn editions_keep_every_track_exactly_once(songs in proptest::collection::vec(song(), 0..(if cfg!(miri) { 8 } else { 40 }))) {
        let lists = editions::split(&songs);
        let mut seen: Vec<usize> = lists.iter().flatten().copied().collect();
        seen.sort_unstable();
        prop_assert_eq!(seen, (0..songs.len()).collect::<Vec<_>>());
        prop_assert!(!lists.is_empty());
        if !songs.is_empty() {
            prop_assert!(lists.iter().all(|list| !list.is_empty()));
        }
        // A split edition is ordered by disc, then track number, then position; an unsplit record keeps input order.
        if lists.len() > 1 {
            let order = |i: usize| (songs[i].disc, songs[i].number, i);
            let ordered = lists.iter().all(|list| list.windows(2).all(|pair| order(pair[0]) < order(pair[1])));
            prop_assert!(ordered, "{lists:?}");
        } else {
            prop_assert!(lists.iter().all(|list| list.windows(2).all(|pair| pair[0] < pair[1])));
        }
        for list in lists.iter().filter(|list| !list.is_empty()) {
            let _ = editions::label(&songs, list);
        }
    }

    /// When a record is told apart, no edition holds a song twice.
    #[test]
    fn a_split_record_holds_no_song_twice_in_one_edition(songs in proptest::collection::vec(song(), 2..(if cfg!(miri) { 8 } else { 40 }))) {
        let lists = editions::split(&songs);
        if lists.len() > 1 {
            for list in &lists {
                for (at, &a) in list.iter().enumerate() {
                    for &b in &list[at + 1..] {
                        let (x, y) = (&songs[a], &songs[b]);
                        prop_assert!(!(x.number > 0 && x.number == y.number && x.disc == y.disc), "{x:?} and {y:?} are in one edition");
                    }
                }
            }
        }
    }

    #[test]
    fn the_folder_of_any_path_is_found_without_a_panic(path in hostile_text()) {
        let folder = editions::folder(&path);
        prop_assert!(folder.is_empty() || path.contains(&folder), "{folder:?} is not in {path:?}");
    }
}

fn key_event() -> impl Strategy<Value = KeyEvent> {
    let code = prop_oneof![
        6 => any::<char>().prop_map(KeyCode::Char),
        1 => any::<u8>().prop_map(KeyCode::F),
        8 => proptest::sample::select(vec![
            KeyCode::Esc, KeyCode::Tab, KeyCode::BackTab, KeyCode::Backspace, KeyCode::Enter, KeyCode::Delete, KeyCode::Left, KeyCode::Up,
            KeyCode::Right, KeyCode::Down, KeyCode::Home, KeyCode::End, KeyCode::PageUp, KeyCode::PageDown, KeyCode::Insert, KeyCode::Null,
            KeyCode::CapsLock, KeyCode::Media(MediaKeyCode::Play), KeyCode::Modifier(ModifierKeyCode::LeftShift),
        ]),
    ];
    (code, any::<u8>()).prop_map(|(code, bits)| KeyEvent::new(code, KeyModifiers::from_bits_truncate(bits)))
}

/// Songs from a small world, so that folders, formats and numbers meet.
fn song() -> impl Strategy<Value = Song> {
    (
        proptest::sample::select(vec!["Elephant", "Elephant (2)", "", "Box"]),
        proptest::sample::select(vec!["FLAC 16-44.1", "FLAC 24-96", "MP3", ""]),
        (any::<i32>(), any::<Option<u8>>(), any::<Option<u32>>()),
        proptest::sample::select(vec![0u64, 1000, 2500, 240_000]),
        0u16..3,
        prop_oneof![8 => 0u16..8, 1 => any::<u16>()],
        proptest::sample::select(vec!["Song 1", "song 1", "Song 2", "", "Bonus", "SONG 3"]),
    )
        .prop_map(|(folder, format, rank, ms, disc, number, title)| Song { folder: folder.into(), format: format.into(), rank, disc, number, title: title.into(), ms })
}

// Two faults these properties found, pinned with the exact input that showed each, so that no
// random run decides whether they are back.

#[test]
fn pinned_fit_drops_a_right_to_left_override() {
    let out = ui::fit("a\u{202e}b", 3);
    assert!(!out.contains('\u{202e}'), "{out:?}");
}

/// Fault the property found: a joiner between a heart and a flag belongs to neither, and a terminal may still join the two.
#[test]
fn pinned_fit_drops_a_joiner_that_joins_nothing() {
    let out = ui::fit("\u{2764}\u{fe0f}\u{200d}🇩🇪", 4);
    assert_eq!((out.as_str(), out.width()), ("\u{2764}\u{fe0f}🇩🇪", 4));
    assert_eq!(ui::fit("👨\u{200d}👩\u{200d}👧", 2), "👨\u{200d}👩\u{200d}👧", "a family stays one");
}

#[test]
fn pinned_fit_counts_an_emoji_presentation_sequence_as_two_columns() {
    let out = ui::fit("\u{2764}\u{fe0f}", 2);
    assert!(out.width() <= 2, "{out:?} is {} columns", out.width());
}
