use chilpa_chiltuipa_dj_models::{
    find_spec, load_spec, search_dirs_for_os, Error, Model, Os, Spec, PACKAGE_NAME,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("chiltuipa-dj-models-{}-{}-{n}", std::process::id(), label));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn sha_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn sample_spec(bytes: &[u8], sha: &'static str) -> Spec {
    Spec { id: "beats", file_name: "sample.bin", size_bytes: bytes.len() as u64, sha256: Some(sha), licence: "MIT" }
}

#[test]
fn search_order_per_os() {
    let listener = Path::new("/custom/models");

    let linux = search_dirs_for_os(Os::Linux, Some(listener), Some(Path::new("/app/bin/chiltuipa")), None);
    assert_eq!(
        linux,
        vec![
            PathBuf::from("/custom/models"),
            PathBuf::from("/app/share/chiltuipa/models"),
            PathBuf::from("/usr/share/chiltuipa/models"),
            PathBuf::from("/app/bin/share/chiltuipa/models"),
            PathBuf::from("/app/bin/models"),
        ]
    );

    let linux_usr = search_dirs_for_os(Os::Linux, None, Some(Path::new("/usr/bin/chiltuipa")), None);
    assert_eq!(
        linux_usr,
        vec![
            PathBuf::from("/usr/share/chiltuipa/models"),
            PathBuf::from("/usr/bin/share/chiltuipa/models"),
            PathBuf::from("/usr/bin/models"),
        ]
    );

    // Unpacked plain Linux archive: ./chiltuipa and ./share/chiltuipa/models side by side.
    let linux_archive = search_dirs_for_os(Os::Linux, None, Some(Path::new("/opt/chiltuipa-0.5.1/chiltuipa")), None);
    assert_eq!(
        linux_archive,
        vec![
            PathBuf::from("/opt/share/chiltuipa/models"),
            PathBuf::from("/usr/share/chiltuipa/models"),
            PathBuf::from("/opt/chiltuipa-0.5.1/share/chiltuipa/models"),
            PathBuf::from("/opt/chiltuipa-0.5.1/models"),
        ]
    );

    let mac = search_dirs_for_os(Os::Macos, Some(listener), Some(Path::new("/opt/homebrew/bin/chiltuipa")), None);
    assert_eq!(
        mac,
        vec![
            PathBuf::from("/custom/models"),
            PathBuf::from("/opt/homebrew/share/chiltuipa/models"),
            PathBuf::from("/opt/homebrew/bin/models"),
        ]
    );

    // Forward slashes keep Path::parent portable when running the Os::Windows branch on Linux.
    let win = search_dirs_for_os(
        Os::Windows,
        Some(listener),
        Some(Path::new("/Program Files/chiltuipa/chiltuipa.exe")),
        Some(Path::new("/ProgramData")),
    );
    assert_eq!(
        win,
        vec![
            PathBuf::from("/custom/models"),
            PathBuf::from("/ProgramData/chiltuipa/models"),
            PathBuf::from("/Program Files/chiltuipa/models"),
        ]
    );
}

#[test]
fn listener_dir_wins_over_later_dirs() {
    let root = temp_dir("order");
    let first = root.join("first");
    let second = root.join("second");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();

    let payload = b"0123456789abcdef";
    let sha: &'static str = Box::leak(sha_hex(payload).into_boxed_str());
    fs::write(first.join("sample.bin"), payload).unwrap();
    fs::write(second.join("sample.bin"), b"wrong-content!!!").unwrap();

    let loaded = load_spec(sample_spec(payload, sha), &[first.clone(), second]).unwrap();
    assert_eq!(loaded.path, first.join("sample.bin"));
    assert_eq!(loaded.bytes, payload);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn missing_file_returns_plain_sentence_with_package_name() {
    let root = temp_dir("missing");
    let err = load_spec(Model::Beats.spec(), std::slice::from_ref(&root)).unwrap_err();
    match &err {
        Error::Missing { message, .. } => {
            assert!(message.contains(PACKAGE_NAME), "message lacked package name: {message}");
            assert!(message.ends_with('.'), "message should be one sentence: {message}");
            assert_eq!(message.matches('.').count(), 1, "message should be one sentence: {message}");
        }
        other => panic!("expected Missing, got {other:?}"),
    }
    for model in Model::ALL {
        let msg = model.missing_message();
        assert!(msg.contains(PACKAGE_NAME), "{model:?} missing package name: {msg}");
        assert_eq!(msg.matches('.').count(), 1, "{model:?} not one sentence: {msg}");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn wrong_checksum_is_rejected() {
    let root = temp_dir("bad-sum");
    let payload = b"model-payload-ok";
    let bad = b"model-payload-no";
    let sha: &'static str = Box::leak(sha_hex(payload).into_boxed_str());
    fs::write(root.join("sample.bin"), bad).unwrap();

    let err = load_spec(sample_spec(payload, sha), std::slice::from_ref(&root)).unwrap_err();
    assert!(matches!(err, Error::ChecksumMismatch { .. }), "got {err:?}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn truncated_and_oversized_files_are_rejected() {
    let root = temp_dir("size");
    let payload = b"0123456789abcdef";
    let sha: &'static str = Box::leak(sha_hex(payload).into_boxed_str());

    fs::write(root.join("sample.bin"), &payload[..7]).unwrap();
    let err = load_spec(sample_spec(payload, sha), std::slice::from_ref(&root)).unwrap_err();
    assert_eq!(err, Error::Truncated { path: root.join("sample.bin"), got: 7, expected: 16 });

    let mut big = payload.to_vec();
    big.extend_from_slice(b"extra");
    fs::write(root.join("sample.bin"), &big).unwrap();
    let err = load_spec(sample_spec(payload, sha), std::slice::from_ref(&root)).unwrap_err();
    assert_eq!(err, Error::Oversized { path: root.join("sample.bin"), got: 17, expected: 16 });
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn unpinned_spec_is_refused() {
    let root = temp_dir("unpinned");
    let spec = Spec { id: "pending", file_name: "pending.bin", size_bytes: 5, sha256: None, licence: "MIT" };
    fs::write(root.join(spec.file_name), b"bytes").unwrap();
    let err = load_spec(spec, std::slice::from_ref(&root)).unwrap_err();
    assert!(matches!(err, Error::Unpinned { .. }), "got {err:?}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn plain_archive_layout_finds_and_verifies_model() {
    let root = temp_dir("archive");
    let archive_models = root.join("share").join("chiltuipa").join("models");
    fs::create_dir_all(&archive_models).unwrap();
    let payload = b"archive-model-bytes";
    let sha: &'static str = Box::leak(sha_hex(payload).into_boxed_str());
    fs::write(archive_models.join("sample.bin"), payload).unwrap();

    let exe = root.join("chiltuipa");
    let dirs = search_dirs_for_os(Os::Linux, None, Some(&exe), None);
    let loaded = load_spec(sample_spec(payload, sha), &dirs).unwrap();
    assert_eq!(loaded.path, archive_models.join("sample.bin"));
    assert_eq!(loaded.bytes, payload);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn unsafe_file_name_is_rejected() {
    let spec = Spec { id: "x", file_name: "../escape.bin", size_bytes: 1, sha256: None, licence: "MIT" };
    assert!(matches!(find_spec(spec, &[]), Err(Error::UnsafeName { .. })));
}

#[test]
fn manifest_matches_model_constants() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/models.toml");
    // In Chilpa's own tree only crates/ is copied, so packaging/models.toml is absent.
    let Ok(text) = fs::read_to_string(&manifest_path) else { return };
    let mut blocks: Vec<std::collections::BTreeMap<String, String>> = Vec::new();
    let mut cur: Option<std::collections::BTreeMap<String, String>> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line == "[[model]]" {
            if let Some(m) = cur.take() { blocks.push(m); }
            cur = Some(std::collections::BTreeMap::new());
            continue;
        }
        if line.starts_with('[') {
            if let Some(m) = cur.take() { blocks.push(m); }
            continue;
        }
        if let (Some(map), Some((k, v))) = (cur.as_mut(), line.split_once('=')) {
            let key = k.trim().to_string();
            let val = v.trim().trim_matches('"').to_string();
            map.insert(key, val);
        }
    }
    if let Some(m) = cur { blocks.push(m); }

    assert_eq!(blocks.len(), Model::ALL.len());
    for model in Model::ALL {
        let row = blocks.iter().find(|b| b.get("id").map(String::as_str) == Some(model.id())).unwrap();
        assert_eq!(row.get("file_name").map(String::as_str), Some(model.file_name()));
        assert_eq!(row.get("size_bytes").and_then(|s| s.parse::<u64>().ok()), Some(model.expected_size()));
        let want_sha = row.get("sha256").map(String::as_str).filter(|s| !s.is_empty());
        assert_eq!(want_sha, model.expected_sha256());
        assert_eq!(row.get("licence").map(String::as_str), Some(model.licence()));
    }
}

/// The scripts that fetch, check and bundle the files are tested by a script of their own, offline and in about a second.
#[cfg(target_os = "linux")]
#[test]
fn the_package_scripts_pass_their_own_tests() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/models/test.sh");
    // In Chilpa's own tree only crates/ is copied, so the script is absent.
    if !script.exists() { return; }
    let out = std::process::Command::new("bash").arg(&script).output().unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[cfg(unix)]
#[test]
fn folder_without_rights_returns_unreadable() {
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("noperm");
    let locked = root.join("locked");
    fs::create_dir_all(&locked).unwrap();
    fs::write(locked.join("sample.bin"), b"0123456789abcdef").unwrap();
    let mut perms = fs::metadata(&locked).unwrap().permissions();
    perms.set_mode(0o000);
    fs::set_permissions(&locked, perms).unwrap();

    // Root bypasses POSIX directory mode checks; skip the assertion only when running as uid 0.
    let probe = fs::metadata(locked.join("sample.bin"));
    if probe.is_err() {
        let sha: &'static str = Box::leak(sha_hex(b"0123456789abcdef").into_boxed_str());
        let err = load_spec(sample_spec(b"0123456789abcdef", sha), std::slice::from_ref(&locked)).unwrap_err();
        assert!(matches!(err, Error::Unreadable { .. }), "got {err:?}");
    }

    let mut restore = fs::metadata(&locked).unwrap().permissions();
    restore.set_mode(0o755);
    fs::set_permissions(&locked, restore).unwrap();
    let _ = fs::remove_dir_all(&root);
}
