//! The terminal is left as it was found, however the program ends: the
//! alternate screen, raw mode, the cursor, bracketed paste, mouse reporting
//! and the keyboard protocol, from the escape sequences it wrote and from the
//! termios of the pseudo-terminal.
#![cfg(unix)]

mod pty;

use pty::{modes, Pane, Profile, Run, Session};

/// In a terminal that has the keyboard protocol too, so that the whole of
/// what the window sets is there to be put back.
fn started() -> Session {
    let mut session = Run::new().window().profile(Profile::KITTY).start();
    session.wait_log("first frame after", 60);
    // The signal handlers are set before the first frame; the loop is waiting.
    session.wait_screen("Nothing playing", 60);
    assert!(modes(&session.stream()).pushes > 0, "the keyboard protocol was never pushed:\n{}", session.text().escape_debug());
    session
}

#[test]
fn quit_puts_the_terminal_back() {
    let mut session = started();
    let status = session.quit();
    assert!(status.success(), "{status:?}\n{}", session.log());
    session.assert_restored();
}

fn ended_by(signal: i32) {
    let mut session = started();
    session.signal(signal);
    session.wait_exit(20);
    session.assert_restored();
}

#[test]
fn sigterm_puts_the_terminal_back() {
    ended_by(libc::SIGTERM);
}

#[test]
fn sighup_puts_the_terminal_back() {
    ended_by(libc::SIGHUP);
}

#[test]
fn sigint_puts_the_terminal_back() {
    ended_by(libc::SIGINT);
}

/// Needs the build with the feature `terminal-tests`, which makes the window
/// panic on its first frame when CHILTUIPA_PANIC is set, and exists nowhere
/// else.
#[test]
fn a_panic_puts_the_terminal_back() {
    let mut session = Run::new().window().profile(Profile::KITTY).env("CHILTUIPA_PANIC", "1").start();
    let status = session.wait_exit(40);
    assert!(!status.success(), "{status:?}");
    assert!(session.log().contains("injected by CHILTUIPA_PANIC"), "the panic message is not in the log:\n{}", session.log());
    session.assert_restored();
}


/// A job of an interactive shell in tmux, as a user has it: stopped from
/// outside, as `kill -TSTP` does (raw mode takes Ctrl+Z from the keyboard),
/// and continued with `fg`.
struct Job {
    pane: Pane,
    root: std::path::PathBuf,
}

impl Job {
    fn start() -> Job {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("chiltuipa-job-{}-{count}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let config_dir = root.join("config/chiltuipa");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::write(config_dir.join("config"), "start = albums\n").unwrap();
        let pane = Pane { socket: root.join("tmux") };
        let started = pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", "env PS1='$ ' bash --norc --noprofile -i"]);
        assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
        pane.wait("$");
        let command = format!(
            "sh -c 'echo $$ > {0}/pid; exec env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache {1} --output file:capture --log {0}/log'",
            root.display(), env!("CARGO_BIN_EXE_chiltuipa")
        );
        pane.keys(&["-l", &command]);
        pane.keys(&["Enter"]);
        pane.wait("Nothing playing");
        Job { pane, root }
    }

    fn stop(&self) {
        let pid: i32 = std::fs::read_to_string(self.root.join("pid")).unwrap().trim().parse().unwrap();
        // SAFETY: a signal to the program started above.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGTSTP) }, 0);
        self.pane.wait("Stopped");
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.pane.tmux(&["kill-server"]);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Stopped and continued: the window still takes keys and ends in order.
#[test]
fn it_goes_on_after_a_stop_and_a_continue() {
    let job = Job::start();
    job.stop();
    job.pane.keys(&["-l", "fg"]);
    job.pane.keys(&["Enter"]);
    job.pane.keys(&["-l", "?"]);
    job.pane.wait("Keyboard Shortcuts");
    job.pane.keys(&["Escape"]);
    job.pane.wait_gone("Keyboard Shortcuts");
    job.pane.keys(&["C-q"]);
    job.pane.wait_gone("Nothing playing");
    // The program was a job of the shell, so its end is told by asking for the status.
    job.pane.keys(&["-l", "echo left with $?"]);
    job.pane.keys(&["Enter"]);
    job.pane.wait("left with 0");
    assert_eq!(job.pane.flags(), "0|1|0", "the pane was not put back");
}

/// While it is stopped, the shell that has the terminal back must find it as
/// it left it. The program has no handler for SIGTSTP, so it stops with the
/// alternate screen on, and the shell's prompt is drawn on it.
#[test]
fn a_stop_leaves_the_terminal_as_found() {
    let job = Job::start();
    job.stop();
    assert_eq!(job.pane.flags(), "0|1|0", "stopped, with the terminal not as found");
}
