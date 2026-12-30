//! The command line of the program itself, as a program: any arguments end
//! in a clear answer (help, a version, or a message and status 2), never in a
//! panic or a signal.
//!
//! `--probe` and `--outputs` are left out: they talk to the terminal and
//! start the facade, which these tests do not. Everything else stops before
//! either, because the standard streams here are not a terminal.

use proptest::prelude::*;
use std::process::{Command, Stdio};

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(path: std::path::PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl std::ops::Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A home of its own for each run, so that tests in parallel do not meet, removed when it is done.
fn home_of(kind: &str) -> TempDir {
    static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    TempDir::new(std::env::temp_dir().join(format!("chiltuipa-{kind}-{}-{}", std::process::id(), NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed))))
}

fn run(args: &[String]) -> (Option<i32>, String, String) {
    let home = home_of("cli");
    let out = Command::new(env!("CARGO_BIN_EXE_chiltuipa"))
        .args(args)
        .env("HOME", &*home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
        .stdin(Stdio::null())
        .output()
        .expect("the program starts");
    (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => proptest::sample::select(vec![
            "--add", "--output", "--art", "--log", "--help", "-h", "--version", "--man", "--completion", "bash", "zsh", "fish", "kitty", "iterm", "sixel", "cells", "off", "auto", "--", "-", "--art=kitty",
            "--ART", "-x", "--add=", "",
        ]).prop_map(String::from),
        4 => "[ -~]{0,16}",
        1 => any::<String>().prop_filter("no NUL in an argument", |s| !s.contains('\0')),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(24), ..ProptestConfig::default() })]

    #[test]
    fn any_arguments_end_in_an_answer(args in proptest::collection::vec(word(), 0..6)) {
        // Without --help or --version first, a terminal is what is missing.
        prop_assume!(!args.iter().any(|a| a == "--probe" || a == "--outputs" || a.starts_with("--outputs") || a.starts_with("--probe")));
        let (code, stdout, stderr) = run(&args);
        prop_assert!(matches!(code, Some(0 | 2)), "{args:?}: status {code:?}\n{stdout}\n{stderr}");
        prop_assert!(!stderr.contains("panicked"), "{args:?}\n{stderr}");
    }
}

#[test]
fn help_and_version_are_answers_and_leave_with_zero() {
    for flag in ["--help", "-h", "--version"] {
        let (code, stdout, _) = run(&[flag.to_string()]);
        assert_eq!(code, Some(0), "{flag}");
        assert!(stdout.contains("Chilpa") || stdout.contains("chiltuipa"), "{flag}: {stdout}");
    }
}

#[test]
fn an_option_that_does_not_exist_is_named_and_refused() {
    let (code, _, stderr) = run(&["--nonsense".to_string()]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("unknown option --nonsense"), "{stderr}");
    let (code, _, stderr) = run(&["--art".to_string(), "pixels".to_string()]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("--art takes"), "{stderr}");
    let (code, _, stderr) = run(&["--add".to_string()]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("--add needs a value"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_utf8_is_refused_and_not_a_panic() {
    use std::os::unix::ffi::OsStrExt;
    let home = home_of("cli-bytes");
    for bytes in [&b"\xff\xfe"[..], b"--art\xff", b"--log"] {
        let out = Command::new(env!("CARGO_BIN_EXE_chiltuipa"))
            .arg(std::ffi::OsStr::from_bytes(bytes))
            .arg(std::ffi::OsStr::from_bytes(b"\xc3("))
            .env("HOME", &*home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{bytes:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
}

/// A process a case: `default` normally, and a 100th of `PROPTEST_CASES` when that is more.
fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|n| n.parse::<u32>().ok()).map_or(default, |n| (n / 100).max(default))
}
