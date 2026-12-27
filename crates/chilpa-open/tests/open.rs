use chilpa_open::*;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chilpa-open-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_link_is_https_with_a_host_and_nothing_hidden() {
    assert_eq!(
        check_link(" https://example.org/a b ").unwrap(),
        "https://example.org/a%20b"
    );
    assert_eq!(check_link("http://example.org/a"), Err(OpenError::NotHttps));
    assert_eq!(check_link("ftp://example.org"), Err(OpenError::NotHttps));
    assert_eq!(
        check_link("https://user:pw@example.org/"),
        Err(OpenError::BadLink)
    );
    assert_eq!(
        check_link("https://user@example.org/"),
        Err(OpenError::BadLink)
    );
    assert_eq!(check_link("https://"), Err(OpenError::BadLink));
    assert_eq!(check_link("not a link"), Err(OpenError::BadLink));
    assert_eq!(check_link("  "), Err(OpenError::Empty));
    assert_eq!(
        check_link(&format!("https://example.org/{}", "a".repeat(MAX_LINK))),
        Err(OpenError::TooLong)
    );
}

#[test]
fn a_link_comes_back_as_plain_ascii_without_controls_or_bidi_marks() {
    let found = check_link("https://example.org/\u{202e}x\u{7}y\n\u{0}").unwrap();
    assert!(
        found.is_ascii() && !found.chars().any(char::is_control),
        "{found:?}"
    );
}

#[test]
fn paths_must_exist_and_carry_no_controls() {
    let dir = scratch("paths");
    let file = dir.join("a.flac");
    std::fs::write(&file, b"x").unwrap();
    let (d, f) = (
        dir.to_string_lossy().into_owned(),
        file.to_string_lossy().into_owned(),
    );
    assert_eq!(check_paths(&[&d, &f]).unwrap().len(), 2);
    assert_eq!(check_paths(&[format!("{d}/nope")]), Err(OpenError::Missing));
    assert_eq!(check_paths(&[format!("{d}\n{f}")]), Err(OpenError::BadPath));
    assert_eq!(check_paths(&["a\u{1b}[2J"]), Err(OpenError::BadPath));
    assert_eq!(check_paths::<&str>(&[]), Err(OpenError::Empty));
    assert_eq!(check_paths(&[""]), Err(OpenError::Empty));
    assert_eq!(
        check_paths(&vec![d.as_str(); MAX_PATHS + 1]),
        Err(OpenError::TooMany)
    );
    assert_eq!(
        check_paths(&["a".repeat(MAX_PATH + 1)]),
        Err(OpenError::TooLong)
    );
    assert_eq!(
        launch_text(&check_paths(&[&d, &f]).unwrap()),
        format!("{d}\n{f}")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_text_is_a_link_or_a_path_and_quotes_and_home_are_undone() {
    let dir = scratch("parse");
    let d = dir.to_string_lossy().into_owned();
    assert_eq!(
        parse(&format!("\"{d}\""), None).unwrap(),
        Target::Paths(vec![dir.clone()])
    );
    assert_eq!(
        parse("'https://example.org/x'", None).unwrap(),
        Target::Link("https://example.org/x".into())
    );
    assert_eq!(
        parse("HTTPS://example.org/x", None).unwrap(),
        Target::Link("https://example.org/x".into())
    );
    assert_eq!(
        parse("http://example.org/x", None),
        Err(OpenError::NotHttps)
    );
    let home = dir.parent().unwrap();
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        parse(&format!("~/{name}"), Some(home)).unwrap(),
        Target::Paths(vec![dir.clone()])
    );
    assert_eq!(parse("~/nothing-here", None), Err(OpenError::Missing));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_quoted_link_is_still_a_link() {
    assert!(looks_like_link("\"https://u:pw@h/\""));
    assert!(looks_like_link(" 'http://h/' "));
    assert!(!looks_like_link("\"/music/https:\""));
}

#[test]
fn every_error_has_a_sentence() {
    for e in [
        OpenError::Empty,
        OpenError::NotHttps,
        OpenError::BadLink,
        OpenError::TooLong,
        OpenError::TooMany,
        OpenError::BadPath,
        OpenError::Missing,
        OpenError::Refused,
        OpenError::Busy,
    ] {
        assert!(!e.to_string().is_empty());
    }
}

#[test]
fn odd_text_never_panics() {
    for text in [
        "",
        "\u{0}",
        "https:",
        "https://",
        "http:",
        "~",
        "~/",
        "\"",
        "'\"",
        "é",
        "https://[::1",
        "https://a:99999999/",
        "💥".repeat(3000).as_str(),
    ] {
        let _ = parse(text, None);
        let _ = check_link(text);
    }
}

#[test]
fn plain_drops_what_hides_or_turns_text_and_cuts_it() {
    assert_eq!(plain("Dew\u{1b}[2J\n", 50), "Dew[2J");
    assert_eq!(
        plain("a\u{202e}b\u{2066}c\u{200b}d\u{feff}e\u{2028}f", 50),
        "abcdef"
    );
    assert_eq!(plain("x\u{fe0f}y\u{e0041}z\u{3164}\u{ad}", 50), "xyz");
    assert_eq!(plain("夜の庭園", 50), "夜の庭園");
    assert_eq!(plain("abcdef", 6), "abcdef");
    assert_eq!(plain("abcdefg", 6), "abcde…");
    assert_eq!(plain("abc", 0), "…");
    assert_eq!(plain("", 5), "");
}

#[test]
fn the_root_and_system_folders_are_refused() {
    assert_eq!(check_paths(&["/"]), Err(OpenError::Refused));
    assert_eq!(check_paths(&["/proc"]), Err(OpenError::Refused));
    assert_eq!(check_paths(&["/sys"]), Err(OpenError::Refused));
    assert_eq!(check_paths(&["/dev"]), Err(OpenError::Refused));
    assert_eq!(
        check_paths(&["/dev/null"]),
        Err(OpenError::Missing),
        "a device is no file"
    );
    assert_eq!(
        check_paths(&["/usr/../"]),
        Err(OpenError::Refused),
        "the root by another way"
    );
}

#[cfg(unix)]
#[test]
fn a_pipe_and_a_link_loop_are_not_music() {
    let dir = scratch("odd");
    let fifo = dir.join("pipe");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    assert_eq!(
        check_paths(&[fifo.to_string_lossy().into_owned()]),
        Err(OpenError::Missing)
    );
    let (a, b) = (dir.join("a"), dir.join("b"));
    std::os::unix::fs::symlink(&b, &a).unwrap();
    std::os::unix::fs::symlink(&a, &b).unwrap();
    assert_eq!(
        check_paths(&[a.to_string_lossy().into_owned()]),
        Err(OpenError::Missing)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn lexical_looks_at_the_text_and_not_at_the_disk() {
    assert_eq!(
        lexical("/not/there/at/all", None).unwrap(),
        Target::Paths(vec![PathBuf::from("/not/there/at/all")])
    );
    assert_eq!(
        lexical("\"/a b\"", None).unwrap(),
        Target::Paths(vec![PathBuf::from("/a b")])
    );
    assert_eq!(
        lexical("https://example.org/x", None).unwrap(),
        Target::Link("https://example.org/x".into())
    );
    assert_eq!(
        lexical("http://example.org/x", None),
        Err(OpenError::NotHttps)
    );
    assert_eq!(lexical("a\nb", None), Err(OpenError::BadPath));
    assert_eq!(lexical("  ", None), Err(OpenError::Empty));
}

#[test]
fn a_launch_text_has_one_path_a_line_and_no_other_break() {
    let text = launch_text(&[PathBuf::from("/a"), PathBuf::from("/b c")]);
    assert_eq!(text, "/a\n/b c");
    assert_eq!(text.lines().count(), 2);
}
