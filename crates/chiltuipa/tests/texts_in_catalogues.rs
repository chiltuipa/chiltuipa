//! Every text of ours that goes through Chilpa's catalogue (`t`, `t_args`, `tn`, `tf`, `mark` with a literal) is in a
//! catalogue: in Chilpa's own, or in the one of its crate (`scripts/patches/<crate>/<language>.po`, made by
//! `scripts/patches/join.py --texts`). A text that is in none shows in English in every language.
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

/// The msgids of a `.po` text.
fn catalogue(text: &str, into: &mut BTreeSet<String>) {
    let mut open: Option<String> = None;
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(rest) = line.strip_prefix("msgid \"").or_else(|| line.strip_prefix("msgid_plural \"")) {
            into.extend(open.take());
            open = Some(rest.strip_suffix('"').unwrap_or(rest).to_string());
        } else if let (Some(text), true) = (open.as_mut(), line.starts_with('"')) {
            text.push_str(line.trim_start_matches('"').strip_suffix('"').unwrap_or(line));
        } else {
            into.extend(open.take());
        }
    }
    into.extend(open);
}

/// The catalogues of our crates: crate, language and text of each. None in Chilpa's own tree, where their entries are
/// in the catalogues beside.
fn our_catalogues() -> Vec<(String, String, String)> {
    let patches = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/patches");
    let mut all = Vec::new();
    for folder in std::fs::read_dir(patches).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(folder.path()).into_iter().flatten().flatten().map(|file| file.path()) {
            if file.extension().is_some_and(|e| e == "po") {
                let language = file.file_stem().unwrap().to_string_lossy().into_owned();
                all.push((folder.file_name().to_string_lossy().into_owned(), language, std::fs::read_to_string(&file).unwrap()));
            }
        }
    }
    all
}

/// Chilpa's English catalogue: beside this crate, or in cargo's checkout of the revision that the workspace pins. Cargo
/// keeps the checkouts of earlier pins too, and their catalogues lack texts.
fn chilpas_catalogue() -> Option<PathBuf> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let beside = here.join("../chilpa-i18n/translations/en/LC_MESSAGES/chilpa.po");
    if beside.is_file() {
        return Some(beside);
    }
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
    let manifest = std::fs::read_to_string(here.join("../../Cargo.toml")).ok()?;
    let pin = manifest.lines().find(|line| line.starts_with("chilpa-api ="))?.split("rev = \"").nth(1)?.split('"').next()?;
    let checkouts = home.join("git/checkouts");
    for repo in std::fs::read_dir(checkouts).ok()?.flatten() {
        for rev in std::fs::read_dir(repo.path()).into_iter().flatten().flatten() {
            // The folder has the short form of the revision as its name.
            let name = rev.file_name().to_string_lossy().into_owned();
            if name.is_empty() || !(pin.starts_with(&name) || name.starts_with(pin)) {
                continue;
            }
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
    catalogue(&std::fs::read_to_string(base).unwrap(), &mut known);
    let mut ours: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, _, text) in our_catalogues().into_iter().filter(|(_, language, _)| language == "en") {
        catalogue(&text, ours.entry(name).or_default());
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
        let file = file.strip_prefix(&top).unwrap();
        let own = file.iter().next().and_then(|name| ours.get(&*name.to_string_lossy()));
        missing.extend(wanted.into_iter().filter(|text| !known.contains(text) && !own.is_some_and(|own| own.contains(text))).map(|text| format!("{}: {text}", file.display())));
    }
    assert!(missing.is_empty(), "texts in no catalogue of Chilpa's or of their crate (run scripts/patches/join.py --texts, or make the text a literal inside t()):\n{}", missing.join("\n"));
}

/// Chilpa has no Korean, so its catalogue holds Chilpa's own texts too, as far as our crates ask for them.
#[test]
fn every_text_our_crates_ask_for_is_in_the_korean_catalogue() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut korean = BTreeSet::new();
    catalogue(&std::fs::read_to_string(here.join("translations/ko/LC_MESSAGES/chilpa.po")).unwrap(), &mut korean);
    let mut files = Vec::new();
    for entry in std::fs::read_dir(here.join("..")).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "chiltuipa" || name.starts_with("chilpa-chiltuipa-") {
            rust_files(&entry.path(), &mut files);
        }
    }
    let mut wanted = BTreeSet::new();
    for file in &files {
        asked(&std::fs::read_to_string(file).unwrap(), &mut wanted);
    }
    assert!(wanted.len() > 1000, "only {} texts were read", wanted.len());
    let missing: Vec<&str> = wanted.difference(&korean).map(String::as_str).collect();
    assert!(missing.is_empty(), "{} texts without Korean (add them to crates/chiltuipa/translations/ko/LC_MESSAGES/chilpa.po):\n{}", missing.len(), missing.join("\n"));
}

/// The settings page is made from Chilpa's own schema, so its texts are in no source of ours: a new pin can bring some.
#[test]
fn every_text_of_the_settings_page_is_in_the_korean_catalogue() {
    let mut korean = BTreeSet::new();
    catalogue(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("translations/ko/LC_MESSAGES/chilpa.po")).unwrap(), &mut korean);
    let mut wanted = BTreeSet::new();
    // Chilpa's Moods has no section on the page (`chilpa_chiltuipa_settings::read`).
    for section in chilpa_api::settings_schema::SECTIONS.iter().filter(|s| s.id != "moods") {
        wanted.insert(section.label);
        for group in section.groups {
            wanted.insert(group.title);
            wanted.extend(group.settings.iter().flat_map(|s| [s.title, s.description, s.action]));
        }
    }
    wanted.remove("");
    // Names of services, which Chilpa does not translate either.
    for name in ["Discogs", "Discord", "KuGou", "LRCLIB", "MusicBrainz", "NetEase", "QQ Music"] {
        wanted.remove(name);
    }
    assert!(wanted.len() > 300, "only {} texts were read", wanted.len());
    let missing: Vec<&str> = wanted.into_iter().filter(|text| !korean.contains(&text.replace('"', "\\\""))).collect();
    assert!(missing.is_empty(), "{} texts without Korean (add them to crates/chiltuipa/translations/ko/LC_MESSAGES/chilpa.po):\n{}", missing.len(), missing.join("\n"));
}

/// The entries of a catalogue: the msgid and whether one of its translations is empty.
fn entries(text: &str) -> BTreeMap<String, bool> {
    let mut all = BTreeMap::new();
    let mut open = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("msgid \"") {
            open = rest.strip_suffix('"').unwrap_or(rest).to_string();
            all.insert(open.clone(), false);
        } else if line.starts_with("msgstr") && line.ends_with(" \"\"") {
            all.insert(open.clone(), true);
        }
    }
    // The entry without a msgid is the header.
    all.remove("");
    all
}

#[test]
fn every_text_of_ours_has_words_in_every_language() {
    let mut all: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();
    for (name, language, text) in our_catalogues() {
        all.entry(language).or_default().extend(entries(&text).into_iter().map(|(text, empty)| (format!("{name}: {text}"), empty)));
    }
    // In Chilpa's own tree there is nothing to read: the entries are among Chilpa's, which has empty ones of its own.
    if all.is_empty() {
        return;
    }
    // A text of Chilpa's own that a crate of ours counts with is in both: it is not ours to translate.
    let mut chilpas = BTreeSet::new();
    let base = chilpas_catalogue().expect("Chilpa's own catalogue (crates/chilpa-i18n/translations/en) is nowhere to be found");
    catalogue(&std::fs::read_to_string(base).unwrap(), &mut chilpas);
    for texts in all.values_mut() {
        texts.retain(|text, _| !chilpas.contains(text.split_once(": ").unwrap().1));
    }
    // English is the msgid itself.
    let ours: BTreeSet<&String> = all.get("en").expect("the English catalogue").keys().collect();
    assert!(ours.len() > 900 && all.len() == 9, "{} texts in {} languages were read", ours.len(), all.len());
    let mut wrong = Vec::new();
    for (language, texts) in all.iter().filter(|(language, _)| *language != "en") {
        wrong.extend(ours.iter().filter(|text| !texts.contains_key(**text)).map(|text| format!("{language}: not there: {text}")));
        wrong.extend(texts.iter().filter(|(_, empty)| **empty).map(|(text, _)| format!("{language}: empty: {text}")));
    }
    assert!(wrong.is_empty(), "{} texts without a translation (fill them in scripts/patches/<crate>/<language>.po):\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn an_empty_translation_is_seen() {
    let po = "msgid \"\"\nmsgstr \"\"\n\"Language: de\\n\"\n\nmsgid \"one\"\nmsgstr \"eins\"\n\nmsgid \"{} two\"\nmsgid_plural \"{} twos\"\nmsgstr[0] \"zwei\"\nmsgstr[1] \"\"\n\nmsgid \"three\"\nmsgstr \"\"\n";
    let wanted: BTreeMap<String, bool> = [("one", false), ("{} two", true), ("three", true)].map(|(id, empty)| (id.to_string(), empty)).into();
    assert_eq!(entries(po), wanted);
}

#[test]
fn the_reader_finds_literals_and_leaves_the_rest() {
    let mut found = BTreeSet::new();
    asked("a.t(\"one\") b::t_args(\"two {}\\\"\", &[]) c.tf(\"s\", \"p\", 1, &[]) d.t(NAME) e.t(x) f.mark( \"six\" )", &mut found);
    assert_eq!(found.into_iter().collect::<Vec<_>>(), ["one", "p", "s", "six", "two {}\\\""]);
    let mut ids = BTreeSet::new();
    catalogue("msgid \"\"\n\"long \"\n\"text\"\nmsgstr \"\"\n\nmsgid \"b\"\nmsgid_plural \"bs\"", &mut ids);
    assert_eq!(ids.into_iter().collect::<Vec<_>>(), ["b", "bs", "long text"]);
}
