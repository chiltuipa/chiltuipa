//! The program against the terminals it meets: sizes from a screenful to
//! none, no colors, a terminal that is not one, tmux, and what is at the far
//! end of ssh. It starts, draws, takes keys, ends, never panics, leaves the
//! terminal as it found it, and `--probe` names the right way to show
//! pictures for each.
#![cfg(unix)]

mod pty;

use pty::{colored, modes, Pane, Profile, Run, Session};
use std::process::Command;

/// Up to its first frame, which has `drawn` on the screen when a screen is
/// given, then the keys that open and close the help when there is room for
/// it, then the key that ends it. Ends with `code`; a panic is never allowed.
fn try_out(mut session: Session, drawn: Option<&str>, help: bool, code: i32) -> Session {
    if let Some(drawn) = drawn {
        session.wait_screen(drawn, 60);
    } else {
        session.wait_log("first frame after", 60);
    }
    if help {
        session.send(b"?");
        session.wait_screen("Keyboard Shortcuts", 20);
        session.send(b"\x1b");
        // Escape and the next key are one key to a terminal until it is read.
        session.wait_gone("Keyboard Shortcuts", 20);
    }
    let status = session.quit();
    let log = session.log();
    assert!(!log.contains("panicked"), "a panic:\n{log}");
    assert_eq!(status.code(), Some(code), "{status:?}\n{log}");
    session.assert_restored();
    session
}

#[test]
fn eighty_by_twentyfour() {
    try_out(Run::new().window().start(), Some("Nothing playing"), true, 0);
}

#[test]
fn a_large_terminal() {
    let session = try_out(Run::new().window().size(100, 300).start(), Some("Nothing playing"), true, 0);
    assert!(session.screen().lines().count() == 100, "{}", session.screen());
}

#[test]
fn twenty_by_five() {
    try_out(Run::new().window().size(5, 20).start(), Some("chiltuipa needs 20x8"), false, 0);
}

#[test]
fn one_by_one() {
    try_out(Run::new().window().size(1, 1).start(), None, false, 0);
}

#[test]
fn no_width() {
    try_out(Run::new().window().size(24, 0).start(), None, false, ZERO);
}

#[test]
fn no_height() {
    try_out(Run::new().window().size(0, 80).start(), None, false, ZERO);
}

#[test]
fn no_size_at_all() {
    try_out(Run::new().window().size(0, 0).start(), None, false, ZERO);
}

/// What a window with no size ends with.
const ZERO: i32 = 0;

#[test]
fn resized_through_every_size_while_it_runs() {
    let mut session = Run::new().window().start();
    session.wait_log("first frame after", 60);
    for (rows, cols) in [(5, 20), (1, 1), (24, 0), (0, 0), (50, 200), (24, 80)] {
        session.resize(rows, cols);
        session.drain();
        assert!(session.alive(), "gone at {cols}x{rows}:\n{}", session.log());
    }
    session.wait_screen("Nothing playing", 20);
    assert!(session.quit().success(), "{}", session.log());
    assert!(!session.log().contains("panicked"), "{}", session.log());
    session.assert_restored();
}

#[test]
fn no_color_draws_no_color() {
    let session = try_out(Run::new().window().env("NO_COLOR", "1").start(), Some("Nothing playing"), true, 0);
    assert!(!colored(&session.stream()), "colors with NO_COLOR:\n{}", session.text().escape_debug());
}

#[test]
fn a_dumb_terminal_gets_no_color() {
    let session = try_out(Run::new().window().term("dumb").start(), Some("Nothing playing"), true, 0);
    assert!(!colored(&session.stream()), "colors on TERM=dumb:\n{}", session.text().escape_debug());
}

#[test]
fn a_monochrome_terminal_gets_no_color() {
    let session = try_out(Run::new().window().term("xterm-mono").start(), Some("Nothing playing"), true, 0);
    assert!(!colored(&session.stream()), "colors on TERM=xterm-mono:\n{}", session.text().escape_debug());
}

#[test]
fn a_linux_console_starts() {
    try_out(Run::new().window().term("linux").start(), Some("Nothing playing"), true, 0);
}

/// Far away, pictures are asked to be packed. The same terminal near by is
/// not asked, so the test fails when the program stops looking for ssh.
#[test]
fn over_ssh_pictures_are_packed_and_not_near_by() {
    let asked = |run: Run| {
        let mut session = run.args(&["--probe"]).start();
        session.wait_exit(30);
        session.text().contains("\x1b_Gi=32,")
    };
    assert!(asked(Run::new().profile(Profile::KITTY).env("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22")), "no compressed query over ssh");
    assert!(!asked(Run::new().profile(Profile::KITTY)), "a compressed query without ssh");
}

/// What `--probe` says in a terminal, and what it left on the screen.
fn probe(run: Run) -> String {
    let mut session = run.args(&["--probe"]).start();
    let status = session.wait_exit(30);
    assert!(status.success(), "{status:?}\n{}", session.text().escape_debug());
    let said = session.text();
    // Not a mode left on by the question and its answer.
    let state = modes(&session.stream());
    assert!(!state.alternate && !state.paste, "{state:?}");
    assert_eq!(session.termios(), session.before, "raw mode left on by --probe");
    said.find("terminal=").map(|at| said[at..].lines().next().unwrap().to_string()).unwrap_or_else(|| panic!("no probe line:\n{}", said.escape_debug()))
}

#[test]
fn probe_in_kitty() {
    let said = probe(Run::new().profile(Profile::KITTY));
    assert!(said.contains(r#"terminal="kitty(0.40.1)""#) && said.contains("Kitty pictures") && said.contains("every_key=true"), "{said}");
}

#[test]
fn probe_in_xterm_with_sixel() {
    let said = probe(Run::new().profile(Profile::XTERM_SIXEL));
    assert!(said.contains(r#"terminal="XTerm(390)""#) && said.contains("Sixel pictures"), "{said}");
}

#[test]
fn probe_in_foot() {
    let said = probe(Run::new().profile(Profile::FOOT));
    assert!(said.contains(r#"terminal="foot(1.20.2)""#) && said.contains("Sixel pictures") && said.contains("every_key=true"), "{said}");
}

#[test]
fn probe_in_vte() {
    let said = probe(Run::new().profile(Profile::VTE));
    assert!(said.contains(r#"terminal="VTE(8401)""#) && said.contains("characters: Octants in True color") && !said.contains("pictures"), "{said}");
}

#[test]
fn probe_over_ssh_with_nothing_to_show_pictures() {
    // A terminal that does show pictures, reached over ssh, with its answers: still pictures.
    let said = probe(Run::new().profile(Profile::KITTY).env("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22"));
    assert!(said.contains("Kitty pictures"), "{said}");
    // One that does not, over ssh: characters.
    let said = probe(Run::new().env("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22"));
    assert!(said.contains("characters: Quadrants in Indexed color") && !said.contains("pictures"), "{said}");
}

#[test]
fn probe_with_no_color_shows_no_art() {
    let said = probe(Run::new().profile(Profile::KITTY).env("NO_COLOR", "1").args(&["--art", "cells"]));
    assert!(said.contains("colors=None") && said.contains("no art"), "{said}");
}

#[test]
fn probe_on_a_dumb_terminal_shows_no_art() {
    let said = probe(Run::new().term("dumb"));
    assert!(said.contains("colors=None") && said.contains("no art"), "{said}");
}

#[test]
fn probe_follows_what_was_asked_for() {
    for (art, shown) in [("kitty", "Kitty pictures"), ("sixel", "Sixel pictures"), ("iterm", "Iterm2 pictures"), ("cells", "characters:"), ("off", "no art")] {
        let said = probe(Run::new().profile(Profile::XTERM_SIXEL).args(&["--art", art]));
        assert!(said.contains(shown), "--art {art}: {said}");
    }
}

#[test]
fn a_wrong_option_is_said_and_leaves() {
    let out = Command::new(env!("CARGO_BIN_EXE_chiltuipa")).args(["--art", "ascii"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--art takes"));
}

#[test]
fn without_a_terminal_it_says_so() {
    let root = std::env::temp_dir().join(format!("chiltuipa-none-{}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_chiltuipa")).env("HOME", &root).env("XDG_STATE_HOME", &root).env("CHILPA_DEV", "1").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("needs a terminal"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn inside_tmux() {
    let root = std::env::temp_dir().join(format!("chiltuipa-tmux-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let config_dir = root.join("config/chiltuipa");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("config"), "start = albums\n").unwrap();
    let socket = root.join("tmux");
    let pane = Pane { socket: socket.clone() };
    let bin = env!("CARGO_BIN_EXE_chiltuipa");
    let command = format!(
        "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache {1} --probe > {0}/probe; \
         env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache {1} --output file:capture --log {0}/log; echo left with $?; sleep 60",
        root.display(), bin
    );
    let started = pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
    assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
    pane.wait("Nothing playing");
    // tmux answers for itself and says what it is drawn on.
    let probed = std::fs::read_to_string(root.join("probe")).unwrap();
    assert!(probed.contains("tmux=true"), "{probed}");
    let inside = pane.flags();
    assert_eq!(inside, "1|0|0", "the alternate screen is on and the cursor hidden in the window");
    assert!(pane.tmux(&["send-keys", "-t", "chilpa", "C-q"]).status.success());
    pane.wait("left with 0");
    assert_eq!(pane.flags(), "0|1|0", "the pane was not put back");
    drop(pane);
    let _ = std::fs::remove_dir_all(&root);
}
