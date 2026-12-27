use super::*;

/// A found answer with two timed lines and a pretend translation of the second.
pub const SYNCED: &str = r#"{"status":"found","source":"Local file","revision":"3","can_change_source":true,"notice":"",
"translation":0,"document":{"schema":1,"timing":"line","lines":[{"start_ms":1000,"text":"First line"},{"start_ms":65000,"text":"Second line"}],
"layers":[{"kind":"translation","language":"fr","lines":[{"line":1,"text":"Line two"}]}]}}"#;

#[test]
fn synced_lines_carry_their_times_and_the_sung_one_is_marked() {
    let page = parse(SYNCED).unwrap();
    assert!(page.synced && page.can_change_source);
    let out = rows(&page, 1);
    let keys: Vec<&str> = out.rows.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(&keys[2..], ["00:01", "> 01:05", "->"]);
    assert_eq!(out.focus, 3);
    assert_eq!(out.rows[4].1, "Line two");
}

#[test]
fn no_line_is_marked_before_the_first_one() {
    let out = rows(&parse(SYNCED).unwrap(), -1);
    assert!(out.rows.iter().all(|(k, _)| !k.starts_with('>')));
}

#[test]
fn plain_lyrics_are_numbered_and_say_they_do_not_follow() {
    let page =
        parse(r#"{"status":"found","document":{"lines":[{"text":"a"},{"text":"b"}]}}"#).unwrap();
    assert!(!page.synced);
    let out = rows(&page, 0);
    assert_eq!(
        out.rows.last().unwrap(),
        &("2".to_string(), "b".to_string())
    );
    assert!(out.rows.iter().all(|(k, _)| !k.is_empty()));
}

#[test]
fn states_without_lyrics_are_one_row() {
    for (said, status) in [
        ("", Status::Idle),
        (r#"{"status":"searching"}"#, Status::Searching),
        (r#"{"status":"none"}"#, Status::None),
        (r#"{"status":"failed","notice":"x"}"#, Status::Failed),
    ] {
        let page = parse(said).unwrap();
        assert_eq!(page.status, status);
        assert!(!rows(&page, 0).rows.is_empty());
    }
}

#[test]
fn odd_answers_never_panic() {
    assert_eq!(parse("[1]"), Err(Error::NotAnObject));
    assert_eq!(parse("{"), Err(Error::NotAnObject));
    let page = parse(
        r#"{"status":"found","translation":9,"document":{"lines":[{"start_ms":-4,"text":5},7]}}"#,
    )
    .unwrap();
    assert_eq!(page.lines.len(), 2);
    assert!(rows(&page, 99).focus < rows(&page, 99).rows.len());
}

#[test]
fn a_document_without_lines_says_so_in_one_row() {
    let page = parse(r#"{"status":"found","document":{"lines":[]}}"#).unwrap();
    let out = rows(&page, 0);
    assert_eq!(out.rows.last().unwrap().1, "These lyrics have no words");
    assert!(out.rows.iter().all(|(k, _)| !k.is_empty()));
}

#[test]
fn lines_and_translations_are_capped_and_each_line_finds_its_own() {
    let lines: Vec<String> = (0..MAX_LINES + 500)
        .map(|i| format!(r#"{{"text":"l{i}"}}"#))
        .collect();
    let layer: Vec<String> = (0..MAX_LINES + 500)
        .map(|i| format!(r#"{{"line":{i},"text":"t{i}"}}"#))
        .collect();
    let said = format!(
        r#"{{"status":"found","translation":0,"document":{{"lines":[{}],"layers":[{{"lines":[{}]}}]}}}}"#,
        lines.join(","),
        layer.join(",")
    );
    let page = parse(&said).unwrap();
    assert_eq!(page.lines.len(), MAX_LINES);
    assert_eq!(page.lines[1999].translation.as_deref(), Some("t1999"));
    assert_eq!(page.lines[7].translation.as_deref(), Some("t7"));
    assert!(rows(&page, 5).rows.len() <= MAX_ROWS);
}

#[test]
fn a_very_long_line_is_cut_and_a_huge_answer_is_refused() {
    let page = parse(&format!(
        r#"{{"status":"found","document":{{"lines":[{{"text":"{}"}}]}}}}"#,
        "x".repeat(10_000)
    ))
    .unwrap();
    assert_eq!(page.lines[0].text.chars().count(), MAX_TEXT);
    assert_eq!(parse(&"1".repeat(MAX_INPUT + 1)), Err(Error::TooLarge));
}

#[test]
fn wide_text_is_kept_whole_up_to_the_cap() {
    let page = parse(r#"{"status":"found","document":{"lines":[{"text":"夜の庭園"}]}}"#).unwrap();
    assert_eq!(rows(&page, 0).rows.last().unwrap().1, "夜の庭園");
}
