//! Every text of ours that goes through Chilpa's catalogue (`t`, `t_args`, `tn`, `tf`, `mark` with a literal) is in a
//! catalogue: in Chilpa's own, or in the entries this crate adds (`scripts/patches/0001`, made by Chilpa's extract tool).
//! A text that is in none shows in English in every language and is a text the extract tool has not seen.
//! The tool finds only a literal right inside the call, so a text kept in a constant or passed on is not found; this
//! test finds the same texts the same way.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The Rust string literal at the start of `s` (escapes left alone), and what follows it.
fn literal(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start().strip_prefix('"')?;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Some((&s[..i], &s[i + 1..])),
            _ => {}
        }
    }
    None
}

/// A backslash at the end of a line takes the line break and the next line's indent out, as Rust does (Chilpa's own
/// long texts are written so).
fn joined(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("\\\n") {
        out.push_str(&rest[..at]);
        rest = rest[at + 2..].trim_start();
    }
    out.push_str(rest);
    out
}

/// The msgids a source asks for.
fn asked(source: &str, into: &mut BTreeSet<String>) {
    for (call, two) in [("t", false), ("t_args", false), ("mark", false), ("tn", true), ("tf", true)] {
        for lead in [".", "::"] {
            let needle = format!("{lead}{call}(");
            for (at, _) in source.match_indices(&needle) {
                let Some((first, rest)) = literal(&source[at + needle.len()..]) else { continue };
                into.insert(joined(first));
                if two {
                    if let Some((second, _)) = rest.trim_start().strip_prefix(',').and_then(literal) {
                        into.insert(joined(second));
                    }
                }
            }
        }
    }
}

fn rust_files(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "target" && n != "fixtures") {
                rust_files(&path, into);
            }
        } else if path.extension().is_some_and(|e| e == "rs") && path.file_name().is_some_and(|n| n != "texts_in_catalogues.rs") {
            into.push(path);
        }
    }
}

/// The msgids of a `.po` text, or of the added lines of a patch (`prefix` is `+`).
fn catalogue(text: &str, prefix: &str, into: &mut BTreeSet<String>) {
    let mut open: Option<String> = None;
    for line in text.lines() {
        let Some(line) = line.strip_prefix(prefix).or(if prefix.is_empty() { Some(line) } else { None }) else {
            if let Some(done) = open.take() {
                into.insert(done);
            }
            continue;
        };
        let line = line.trim_end();
        if let Some(rest) = line.strip_prefix("msgid \"").or_else(|| line.strip_prefix("msgid_plural \"")) {
            if let Some(done) = open.take() {
                into.insert(done);
            }
            open = Some(rest.strip_suffix('"').unwrap_or(rest).to_string());
        } else if let (Some(text), true) = (open.as_mut(), line.starts_with('"')) {
            text.push_str(line.trim_start_matches('"').strip_suffix('"').unwrap_or(line));
        } else if let Some(done) = open.take() {
            into.insert(done);
        }
    }
    if let Some(done) = open {
        into.insert(done);
    }
}

fn chilpas_catalogue() -> Option<PathBuf> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let beside = here.join("../chilpa-i18n/translations/en/LC_MESSAGES/chilpa.po");
    if beside.is_file() {
        return Some(beside);
    }
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
    let checkouts = home.join("git/checkouts");
    for repo in std::fs::read_dir(checkouts).ok()?.flatten() {
        for rev in std::fs::read_dir(repo.path()).into_iter().flatten().flatten() {
            let po = rev.path().join("crates/chilpa-i18n/translations/en/LC_MESSAGES/chilpa.po");
            if po.is_file() {
                return Some(po);
            }
        }
    }
    None
}

#[test]
fn every_text_of_ours_is_in_a_catalogue() {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut known = BTreeSet::new();
    let base = chilpas_catalogue().expect("Chilpa's own catalogue (crates/chilpa-i18n/translations/en) is nowhere to be found");
    catalogue(&std::fs::read_to_string(base).unwrap(), "", &mut known);
    let patch = std::fs::read_dir(top.join("../scripts/patches")).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().starts_with("0001-"));
    // In Chilpa's own tree the entries are in the catalogue beside; here they are in the patch that adds them.
    if let Some(patch) = patch {
        catalogue(&std::fs::read_to_string(patch.path()).unwrap(), "+", &mut known);
    }
    assert!(known.len() > 1000, "only {} msgids were read", known.len());
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&top).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "chiltuipa" || (name.starts_with("chilpa-") && name != "chilpa-i18n") {
            rust_files(&entry.path(), &mut files);
        }
    }
    let mut missing = Vec::new();
    for file in files {
        let mut wanted = BTreeSet::new();
        asked(&std::fs::read_to_string(&file).unwrap(), &mut wanted);
        missing.extend(wanted.into_iter().filter(|text| !known.contains(text)).map(|text| format!("{}: {text}", file.strip_prefix(&top).unwrap().display())));
    }
    assert!(missing.is_empty(), "texts in no catalogue (run the extract tool of Chilpa, or make the text a literal inside t()):\n{}", missing.join("\n"));
}

#[test]
fn the_reader_finds_literals_and_leaves_the_rest() {
    let mut found = BTreeSet::new();
    asked("a.t(\"one\") b::t_args(\"two {}\\\"\", &[]) c.tf(\"s\", \"p\", 1, &[]) d.t(NAME) e.t(x) f.mark( \"six\" )", &mut found);
    assert_eq!(found.into_iter().collect::<Vec<_>>(), ["one", "p", "s", "six", "two {}\\\""]);
    let mut ids = BTreeSet::new();
    catalogue("+msgid \"\"\n+\"long \"\n+\"text\"\n+msgstr \"\"\n+msgid \"b\"\n context\n+msgid_plural \"bs\"", "+", &mut ids);
    assert_eq!(ids.into_iter().collect::<Vec<_>>(), ["b", "bs", "long text"]);
}
