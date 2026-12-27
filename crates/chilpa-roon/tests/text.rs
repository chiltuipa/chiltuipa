use chilpa_roon::{display_text, parse, Error};

#[test]
fn escape_sequences_are_removed_whole() {
    assert_eq!(display_text("a\x1b[31mred\x1b[0m b"), "ared b");
    assert_eq!(display_text("x\x1b]0;evil title\x07y"), "xy");
    assert_eq!(display_text("x\x1b]8;;http://e.example\x1b\\link\x1b]8;;\x1b\\y"), "xlinky");
    assert_eq!(display_text("x\u{9b}2Jy\u{9d}0;t\u{9c}z"), "xyz");
    assert_eq!(display_text("x\x1bPdcs data\x1b\\y"), "xy");
    assert_eq!(display_text("x\x1bcy"), "xy");
    // An unfinished sequence takes the rest with it, and a lone ESC at the end is dropped.
    assert_eq!(display_text("ok\x1b]0;never ends"), "ok");
    assert_eq!(display_text("ok\x1b"), "ok");
}

#[test]
fn bidi_zero_width_and_controls_are_dropped() {
    assert_eq!(display_text("a\u{202e}b\u{2066}c\u{2069}d\u{200b}e\u{feff}f\u{2028}g"), "abcdefg");
    assert_eq!(display_text("t\tu\nv\0w\x7fx\u{85}y"), "t u vwxy");
    assert_eq!(display_text("Miles Davis \u{2013} Kind of Blue \u{e9}\u{4e2d}\u{1f3b5}"), "Miles Davis \u{2013} Kind of Blue \u{e9}\u{4e2d}\u{1f3b5}");
}

#[test]
fn nothing_in_the_output_can_steer_a_terminal() {
    let mut x = 77u64;
    for _ in 0..20000 {
        let s: String = (0..40).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; char::from_u32((x % 0x300) as u32 % 0x2f0 + if x.is_multiple_of(5) { 0x200b } else { 0 }).unwrap_or('?') }).collect();
        let t = display_text(&s);
        assert!(t.chars().all(|c| !c.is_control() && !chilpa_roon::text::is_format(c)), "{s:?}");
    }
}

#[test]
fn format_characters_in_header_values_are_refused() {
    for c in ["\u{202e}", "\u{2066}", "\u{200b}", "\u{feff}", "\u{9b}"] {
        let f = format!("MOO/1 COMPLETE A\nRequest-Id: 1\nX: a{c}b\n\n");
        assert_eq!(parse(f.as_bytes()).unwrap_err(), Error::Header, "{c:?}");
    }
}
