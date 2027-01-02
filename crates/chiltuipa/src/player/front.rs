//! The process the shell waits for, in front of the window
//! ([#38](https://github.com/chiltuipa/chiltuipa/issues/38)).
//!
//! `:detach` leaves the music playing and gives the shell its prompt back. The sound must not stop
//! for that, so the process that plays stays the same one: it keeps its queue, place, volume, output
//! and every open stream, and only its window goes. A shell waits for the process it started, though,
//! so a window that plays by itself runs as the child of a small process that does nothing but wait:
//!
//! - it ends with the child's exit code, or by the same signal;
//! - it stops when the child stops, so job control works, and hands on a signal sent to it alone;
//! - when the child says so ([`Front::release`]) it prints one line and ends, and the child, by then
//!   in a session of its own, plays on.
//!
//! It is made before any thread exists. A window of a running player needs none: its music is in
//! another process already.

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicI32, Ordering};

/// The longest line the child may leave behind.
const LINE_MAX: u64 = 1024;

/// The window's end of the line to the process in front of it.
pub struct Front {
    tell: std::fs::File,
    parent: i32,
}

static CHILD: AtomicI32 = AtomicI32::new(0);

/// Hands a signal on to the child.
extern "C" fn pass(signal: libc::c_int) {
    let child = CHILD.load(Ordering::Relaxed);
    if child > 0 {
        // SAFETY: kill is async-signal-safe; the child is not reaped while this handler can run for it.
        unsafe { libc::kill(child, signal) };
    }
}

extern "C" fn wake(_: libc::c_int) {}

/// What the process in front hands on to its child.
const PASSED: [libc::c_int; 8] = [libc::SIGTERM, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP, libc::SIGCONT, libc::SIGUSR1, libc::SIGUSR2];

fn on(signal: libc::c_int, handler: extern "C" fn(libc::c_int)) {
    // SAFETY: a zeroed sigaction is valid; no SA_RESTART, so that a wait ends when a signal comes.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handler as *const () as libc::sighandler_t;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(signal, &action, std::ptr::null_mut());
    }
}

/// Goes on in a child and leaves a waiting process in front of it. `None`: no child could be made,
/// the program runs as one process and only `:detach` is missing. Call it before any thread is started.
pub fn split() -> Option<Front> {
    let mut ends = [0; 2];
    // SAFETY: an array of two; both are closed on exec, so nothing the window starts holds the line.
    if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    // SAFETY: two fresh descriptors that nobody else owns.
    let (read, write) = unsafe { (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
    // SAFETY: valid signal sets on the stack. Between fork and wait the child's end must not be missed, and a
    // signal that is handed on must not end this process before its handler is there: it waits until then.
    let mut before: libc::sigset_t = unsafe { std::mem::zeroed() };
    unsafe {
        let mut block: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut block);
        libc::sigaddset(&mut block, libc::SIGCHLD);
        for signal in PASSED {
            libc::sigaddset(&mut block, signal);
        }
        libc::sigprocmask(libc::SIG_BLOCK, &block, &mut before);
    }
    let parent = std::process::id() as i32;
    // SAFETY: there is one thread only, so the child may go on as a whole program.
    let child = unsafe { libc::fork() };
    if child <= 0 {
        // SAFETY: the set that was saved above.
        unsafe { libc::sigprocmask(libc::SIG_SETMASK, &before, std::ptr::null_mut()) };
        return (child == 0).then(|| Front { tell: write.into(), parent });
    }
    drop(write);
    wait(child, read.into(), &before)
}

/// The process in front: waits for the child's end, its stop, or its word that it plays on alone.
fn wait(child: i32, mut line: std::fs::File, unblocked: &libc::sigset_t) -> ! {
    CHILD.store(child, Ordering::Relaxed);
    on(libc::SIGCHLD, wake);
    for signal in PASSED {
        on(signal, pass);
    }
    // SAFETY: a copy of a valid set. What came since the fork is handed on now; only SIGCHLD stays blocked.
    unsafe {
        let mut waiting = *unblocked;
        libc::sigaddset(&mut waiting, libc::SIGCHLD);
        libc::sigprocmask(libc::SIG_SETMASK, &waiting, std::ptr::null_mut());
    }
    let mut listening = true;
    loop {
        let mut status = 0;
        // SAFETY: the pid of our own child and a place for its status.
        let seen = unsafe { libc::waitpid(child, &mut status, libc::WNOHANG | libc::WUNTRACED) };
        if seen == child {
            if libc::WIFSTOPPED(status) {
                // The shell sees a stop only of the process it started. Continued, the group goes on.
                // SAFETY: a signal to this process.
                unsafe { libc::raise(libc::SIGSTOP) };
                continue;
            }
            CHILD.store(0, Ordering::Relaxed);
            leave_as(status);
        }
        let mut waited = libc::pollfd { fd: if listening { line.as_raw_fd() } else { -1 }, events: libc::POLLIN, revents: 0 };
        // SAFETY: one pollfd and a valid set. SIGCHLD is let in only here, so none is lost.
        let ready = unsafe { libc::ppoll(&mut waited, 1, std::ptr::null(), unblocked) };
        if ready > 0 {
            let mut said = Vec::new();
            let _ = (&mut line).take(LINE_MAX).read_to_end(&mut said);
            if !said.is_empty() {
                let _ = std::io::stdout().write_all(&said);
                let _ = std::io::stdout().flush();
                std::process::exit(0);
            }
            // The line is closed without a word: the child is ending.
            listening = false;
        }
    }
}

/// Ends as the child ended, so that the shell hears the same.
fn leave_as(status: i32) -> ! {
    if libc::WIFSIGNALED(status) {
        let signal = libc::WTERMSIG(status);
        // SAFETY: no core of this process, the default action, and the signal to ourselves.
        unsafe {
            let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            libc::setrlimit(libc::RLIMIT_CORE, &none);
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
        std::process::exit(128 + signal);
    }
    std::process::exit(libc::WEXITSTATUS(status))
}

impl Front {
    /// Whether the process in front is gone (killed): then nobody holds the terminal for this window.
    pub fn gone(&self) -> bool {
        // SAFETY: no arguments.
        unsafe { libc::getppid() != self.parent }
    }

    /// The process in front prints `line` and ends; this one goes on alone. The terminal must be
    /// given back before, and a hangup must not matter any more.
    pub fn release(mut self, line: &str) {
        let _ = self.tell.write_all(format!("{line}\n").as_bytes());
    }
}
