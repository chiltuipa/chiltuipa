//! The files under `tests/fixtures/v1` are protocol 1.0 as written today. Each must decode to
//! its message and encode back to the same JSON. They are the shape of 1.0 (nothing has shipped yet, so
//! they may still change in a pull request; after the first release only additions are allowed, see the crate docs). Regenerate with `CHILPA_REMOTE_WRITE_FIXTURES=1 cargo test -p chilpa-remote`.

mod common;

use chilpa_remote::*;
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v1")
}

#[test]
fn fixtures_match_the_examples() {
    if std::env::var_os("CHILPA_REMOTE_WRITE_FIXTURES").is_some() {
        for (name, msg) in common::examples() {
            let v: serde_json::Value =
                serde_json::from_slice(&encode_message(&msg).unwrap()).unwrap();
            std::fs::write(
                dir().join(format!("{name}.json")),
                serde_json::to_string_pretty(&v).unwrap() + "\n",
            )
            .unwrap();
        }
    }
    for (name, msg) in common::examples() {
        let text = std::fs::read_to_string(dir().join(format!("{name}.json")))
            .unwrap_or_else(|_| panic!("fixture {name}"));
        let decoded = decode_message(text.as_bytes()).unwrap();
        assert_eq!(decoded, msg, "{name}");
        let again: serde_json::Value =
            serde_json::from_slice(&encode_message(&decoded).unwrap()).unwrap();
        let file: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(again, file, "{name}");
    }
}

#[test]
fn no_fixture_without_an_example() {
    let known: Vec<String> = common::examples()
        .iter()
        .map(|(n, _)| format!("{n}.json"))
        .collect();
    for e in std::fs::read_dir(dir()).unwrap() {
        let n = e.unwrap().file_name().into_string().unwrap();
        assert!(known.contains(&n), "{n} has no example in tests/common");
    }
}
