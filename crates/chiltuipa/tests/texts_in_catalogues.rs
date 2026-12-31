//! Every text of ours that goes through Chilpa's catalogue (`t`, `t_args`, `tn`, `tf`, `mark` with a literal) is in a
//! catalogue: in Chilpa's own, or in the entries this crate adds (`scripts/patches/0001`, made by Chilpa's extract tool).
//! A text that is in none shows in English in every language and is a text the extract tool has not seen.
//! The tool finds only a literal right inside the call, so a text kept in a constant or passed on is not found; this
//! test finds the same texts the same way. Every entry of ours also has its words in every language: an empty one shows
//! English without a word about it.

use std::collections::{BTreeMap, BTreeSet};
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

/// The entries a patch adds to the catalogues, by language: the msgid and whether one of its translations is empty.
fn added(patch: &str) -> BTreeMap<String, BTreeMap<String, bool>> {
    let mut all: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();
    let mut language = None;
    // The msgid of the entry that is open, when the patch adds it.
    let mut open: Option<String> = None;
    for line in patch.lines() {
        if let Some(file) = line.strip_prefix("+++ ") {
            language = file.split_once("/translations/").and_then(|(_, rest)| rest.split_once('/')).map(|(name, _)| name.to_string());
            open = None;
            continue;
        }
        let Some(language) = &language else { continue };
        let (new, text) = match line.split_at_checked(1) {
            Some(("+", text)) => (true, text),
            // git may take the same line of the entry after for that of the one that is added.
            Some((" ", text)) => (false, text),
            Some(("-", _)) => continue,
            _ => { open = None; continue }
        };
        if let Some(rest) = text.strip_prefix("msgid \"") {
            open = new.then(|| rest.strip_suffix('"').unwrap_or(rest).to_string());
            if let Some(id) = &open {
                all.entry(language.clone()).or_default().insert(id.clone(), false);
            }
        } else if text.starts_with("msgstr") && text.ends_with(" \"\"") {
            if let (Some(id), Some(texts)) = (&open, all.get_mut(language)) {
                texts.insert(id.clone(), true);
            }
        }
    }
    all
}

#[test]
fn every_text_of_ours_has_words_in_every_language() {
    let patches = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/patches");
    // In Chilpa's own tree there is no patch to read: the entries are among Chilpa's, which has empty ones of its own.
    let Some(patch) = std::fs::read_dir(patches).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().starts_with("0001-")) else { return };
    let mut all = added(&std::fs::read_to_string(patch.path()).unwrap());
    // A text of Chilpa's own that only moved is in the patch too, with "-" and "+": it is not ours to translate.
    let mut chilpas = BTreeSet::new();
    let base = chilpas_catalogue().expect("Chilpa's own catalogue (crates/chilpa-i18n/translations/en) is nowhere to be found");
    catalogue(&std::fs::read_to_string(base).unwrap(), "", &mut chilpas);
    for texts in all.values_mut() {
        texts.retain(|text, _| !chilpas.contains(text));
    }
    // English is the msgid itself.
    let ours: BTreeSet<&String> = all.get("en").expect("the English catalogue").keys().collect();
    assert!(ours.len() > 900 && all.len() == 9, "{} texts in {} languages were read", ours.len(), all.len());
    let mut wrong = Vec::new();
    for (language, texts) in all.iter().filter(|(language, _)| *language != "en") {
        wrong.extend(ours.iter().filter(|text| !texts.contains_key(**text)).map(|text| format!("{language}: not there: {text}")));
        wrong.extend(texts.iter().filter(|(_, empty)| **empty).map(|(text, _)| format!("{language}: empty: {text}")));
    }
    assert!(wrong.is_empty(), "{} texts without a translation (fill them in scripts/patches/0001):\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn an_empty_translation_is_seen() {
    let patch = "+++ b/crates/chilpa-i18n/translations/de/LC_MESSAGES/chilpa.po\n@@ -1,2 +1,9 @@\n msgid \"old\"\n msgstr \"\"\n+msgid \"one\"\n+msgstr \"eins\"\n+\n+msgid \"{} two\"\n+msgid_plural \"{} twos\"\n+msgstr[0] \"zwei\"\n+msgstr[1] \"\"\n+msgid \"three\"\n msgstr \"\"\n--- a/x\n+++ b/x\n+msgid \"no catalogue\"\n+msgstr \"\"";
    let all = added(patch);
    let wanted: BTreeMap<String, bool> = [("one", false), ("{} two", true), ("three", true)].map(|(id, empty)| (id.to_string(), empty)).into();
    assert_eq!(all.into_iter().collect::<Vec<_>>(), [("de".to_string(), wanted)]);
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
