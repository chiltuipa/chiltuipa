use super::*;

const TRACK: &str = r#"{"heading":{"title":"Song","album":"Record","artist":"Band"},
 "facts":[{"label":"Genre","value":"Rock","group":"details"},{"label":"ISRC","value":"","group":"details"}],
 "technical":[{"label":"Format","value":"FLAC 24/96","group":"details"}],
 "credits":[{"name":"A Person","roles":["Producer","Mixer"]},{"name":"","roles":[]},{"name":"Solo","roles":"Guitar"}],
 "origin":"MusicBrainz","link":"https://musicbrainz.org/recording/1","file":{"title":"File","value":"/m/a.flac","note":"Not found on disk"},"loading":false}"#;

#[test]
fn a_track_answer_is_read() {
    let p = parse(TRACK).unwrap();
    assert_eq!(
        (p.title.as_str(), p.artist.as_str(), p.album.as_str()),
        ("Song", "Band", "Record")
    );
    assert_eq!(p.facts, vec![("Genre".to_string(), "Rock".to_string())]);
    assert_eq!(
        p.credits,
        vec![
            ("A Person".into(), "Producer, Mixer".into()),
            ("Solo".into(), "Guitar".into())
        ]
    );
    assert_eq!(
        p.file,
        Some(("File".into(), "Not found on disk: /m/a.flac".into()))
    );
}

#[test]
fn rows_have_headings_without_keys_and_every_other_row_a_key() {
    let t = parse(TRACK).unwrap();
    let a = parse(r#"{"description":"one two three four five six seven eight nine ten","facts":[{"label":"Label","value":"L"}]}"#).unwrap();
    let path = Path {
        source: "FLAC".into(),
        output: "DAC".into(),
        status: "Bit-perfect".into(),
        ..Default::default()
    };
    let rows = wrap_rows(&rows(&t, &a, &path), 20);
    for (key, said) in &rows {
        if key.is_empty() {
            assert!(
                !said.contains(':') && !said.contains("  "),
                "heading {said:?}"
            );
        }
    }
    assert!(rows.iter().any(|(k, v)| k.is_empty() && v == "Signal path"));
    assert!(rows.iter().any(|(k, v)| k == "Output" && v == "DAC"));
    assert!(rows
        .iter()
        .filter(|(k, _)| k == " ")
        .all(|(_, v)| v.chars().count() <= 20));
}

#[test]
fn nothing_chosen_says_so_and_loading_says_so() {
    let empty = parse("{}").unwrap();
    assert_eq!(
        rows(&empty, &empty, &Path::default())[0].1,
        "Nothing is known about it"
    );
    let loading = parse(r#"{"loading":true}"#).unwrap();
    assert!(rows(&loading, &empty, &Path::default())
        .iter()
        .any(|(_, v)| v.starts_with("Fetching")));
}

#[test]
fn odd_answers_are_errors_or_empty_never_a_panic() {
    assert_eq!(parse("not json"), Err(Error::NotAnObject));
    assert_eq!(parse("[1]"), Err(Error::NotAnObject));
    let p = parse(r#"{"facts":5,"credits":[1,null,{"name":3}],"file":7,"heading":[]}"#).unwrap();
    assert_eq!(p, Part::default());
}

#[test]
fn wrap_keeps_every_word_and_stays_in_width() {
    let lines = wrap("aaa bbb ccc ddd eee fff ggg hhh", 11);
    assert_eq!(lines.join(" "), "aaa bbb ccc ddd eee fff ggg hhh");
    assert!(lines.iter().all(|l| l.chars().count() <= 11));
    assert_eq!(wrap("", 10), Vec::<String>::new());
    assert_eq!(wrap("averyveryverylongwordindeed", 8).len(), 1);
}

#[test]
fn rows_hold_the_exact_sections_in_order_for_a_full_answer() {
    let t = parse(TRACK).unwrap();
    let path = Path {
        source: "FLAC".into(),
        output: "DAC".into(),
        status: "Bit-perfect".into(),
        ..Default::default()
    };
    let rows = rows(&t, &Part::default(), &path);
    let headings: Vec<&str> = rows
        .iter()
        .filter(|(k, _)| k.is_empty())
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(
        headings,
        [
            "Track",
            "Credits",
            "Quality",
            "Signal path",
            "Where it comes from"
        ]
    );
    assert_eq!(rows[1], ("Title".to_string(), "Song".to_string()));
    assert_eq!(rows[2], ("Artist".to_string(), "Band".to_string()));
    assert_eq!(rows[3], ("Album".to_string(), "Record".to_string()));
    assert!(rows.contains(&("Verdict".to_string(), "Bit-perfect".to_string())));
}

#[test]
fn loading_and_failed_have_their_own_row_and_loading_wins() {
    let empty = Part::default();
    let loading = parse(r#"{"loading":true}"#).unwrap();
    let failed = parse(r#"{"failed":true}"#).unwrap();
    assert_eq!(
        rows(&loading, &empty, &Path::default()),
        [(
            " ".to_string(),
            "Fetching more about it from the internet…".to_string()
        )]
    );
    assert_eq!(
        rows(&failed, &empty, &Path::default()),
        [(
            " ".to_string(),
            "More about it could not be fetched; this is what is on disk".to_string()
        )]
    );
    let both = parse(r#"{"loading":true,"failed":true}"#).unwrap();
    assert_eq!(
        rows(&both, &empty, &Path::default())[0].1,
        "Fetching more about it from the internet…"
    );
}

#[test]
fn a_huge_description_is_cut_and_wrapped_once() {
    let long = "word ".repeat(40_000);
    let a = parse(&format!(r#"{{"description":"{long}"}}"#)).unwrap();
    assert!(a.description.len() <= 64 * 1024);
    let many = "line\\n".repeat(1000);
    let b = parse(&format!(r#"{{"description":"{many}"}}"#)).unwrap();
    let raw = rows(&Part::default(), &b, &Path::default());
    assert_eq!(raw.len(), 1 + 200);
    let wrapped = wrap_rows(&raw, 20);
    assert_eq!(wrapped.len(), raw.len());
    let cut = "é".repeat(40_000);
    assert!(
        parse(&format!(r#"{{"description":"{cut}"}}"#))
            .unwrap()
            .description
            .len()
            <= 64 * 1024
    );
}
