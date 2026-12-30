//! The manual page and the completion come from the table in `cli.rs`. These
//! tests keep that table, `main.rs` and what the program prints in step.

use chiltuipa::cli::{self, OPTIONS, SHELLS};
use std::io::Write;
use std::process::{Command, Stdio};

fn program(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_chiltuipa")).args(args).stdin(Stdio::null()).output().expect("the program starts");
    (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn the_table_is_what_main_parses() {
    let source = include_str!("../src/main.rs");
    let mut parsed: Vec<String> = source
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("Some(\"--"))
        .map(|rest| rest.split(['"', ' ']).next().unwrap_or("").to_string())
        // `Some("--")` is the end of the options, not an option.
        .filter(|name| !name.is_empty())
        .collect();
    parsed.sort();
    parsed.dedup();
    let mut table: Vec<String> = OPTIONS.iter().map(|o| o.long.to_string()).collect();
    table.sort();
    assert_eq!(parsed, table, "an option is parsed but not in cli::OPTIONS, or the other way round");
}

#[test]
fn help_man_and_every_completion_name_every_option() {
    let help = cli::help();
    let man = cli::man("1.2.3");
    for o in OPTIONS {
        let long = format!("--{}", o.long);
        assert!(help.contains(&long), "help: {long}");
        assert!(man.contains(&o.long.replace('-', "\\-")), "man: {long}");
        for shell in SHELLS {
            let text = cli::completion(shell).unwrap();
            let wanted = if *shell == "fish" { format!("-l {}", o.long) } else { long.clone() };
            assert!(text.contains(&wanted), "{shell}: {long}");
        }
    }
    assert!(cli::completion("tcsh").is_none());
}

#[test]
fn the_man_page_has_the_usual_sections_and_no_tables() {
    let man = cli::man("0.2.0");
    for section in [".SH NAME", ".SH SYNOPSIS", ".SH DESCRIPTION", ".SH OPTIONS", ".SH EXIT STATUS", ".SH FILES", ".SH SEE ALSO"] {
        assert!(man.contains(section), "{section}");
    }
    assert!(!man.contains(".TS") && !man.contains(".PS"), "tables and pictures are read badly by a screen reader");
    assert!(man.contains("\\fBh\\fR, \\fBj\\fR, \\fBk\\fR and \\fBl\\fR are the arrow keys"), "{man}");
    assert!(man.starts_with(".TH CHILTUIPA 1"));
}

fn assert_os_texts(help: &str, man: &str, linux: bool) {
    if linux {
        assert!(help.contains("turns its screen reader mode on by itself"), "{help}");
        assert!(help.contains("the music goes on when the window closes"), "{help}");
        assert!(help.contains("--status"), "{help}");
        assert!(help.contains("quit_stops_music"), "{help}");
        assert!(man.contains("turns itself on when the desktop reports"), "{man}");
        assert!(man.contains("chiltuipa player \\-\\-status"), "{man}");
        assert!(man.contains("quit_stops_music = on"), "{man}");
    } else {
        assert!(help.contains("cannot tell whether a screen reader runs"), "{help}");
        assert!(help.contains("--screen-reader on"), "{help}");
        assert!(help.contains("not available on this system yet"), "{help}");
        assert!(help.contains(":q while playing say so"), "{help}");
        assert!(man.contains("Automatic screen reader detection is not available"), "{man}");
        assert!(man.contains("\\-\\-screen\\-reader on"), "{man}");
        assert!(man.contains("not available on this system yet"), "{man}");
        assert!(man.contains(":q\\fR while playing say so"), "{man}");
    }
}

#[test]
fn help_and_man_state_what_this_system_supports() {
    assert_os_texts(&cli::help(), &cli::man("0.4.2"), cfg!(target_os = "linux"));
    assert_os_texts(&cli::help_for(true), &cli::man_for("0.4.2", true), true);
    assert_os_texts(&cli::help_for(false), &cli::man_for("0.4.2", false), false);
}

#[test]
fn the_program_prints_them_without_a_terminal() {
    let (code, out, _) = program(&["--man"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with(".TH CHILTUIPA 1"), "{out}");
    for shell in SHELLS {
        let (code, out, _) = program(&["--completion", shell]);
        assert_eq!(code, Some(0), "{shell}");
        assert_eq!(out, cli::completion(shell).unwrap());
    }
    let (code, _, err) = program(&["--completion", "tcsh"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("--completion takes"), "{err}");
    let (code, _, err) = program(&["--completion"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("needs a value"), "{err}");
}

/// The shells themselves read what is printed, where they are installed.
#[test]
#[cfg_attr(windows, ignore = "needs bash")]
fn the_shells_accept_their_completion() {
    for (shell, args) in [("bash", vec!["-n"]), ("zsh", vec!["-n"]), ("fish", vec!["--no-execute"])] {
        let Ok(mut child) = Command::new(shell).args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn() else { continue };
        child.stdin.take().unwrap().write_all(cli::completion(shell).unwrap().as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{shell}: {}", String::from_utf8_lossy(&out.stderr));
    }
}
