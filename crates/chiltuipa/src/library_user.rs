//! Who is using Chilpa's library while this program waits for it (#469).
//!
//! Chilpa's facade cannot open a library that another program is writing to: opening takes SQLite's write lock,
//! waits five seconds for it and gives up. A scan of a large folder by desktop Chilpa holds that lock for as long
//! as it reads a batch of files. Here the lock is only looked at: nothing is locked, written or waited for.
//!
//! It is looked at only while a start waits, or after the library refused, never on a start that goes well.

use crate::platform;
use std::path::Path;

/// Who seems to be using the library. Said as a possibility: that a program runs does not prove that it is the one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum User {
    Chilpa,
    Chiltuipa,
    /// Nobody was recognised. It can also be a Chilpa on another computer, which cannot be seen from here.
    Other,
}

impl User {
    /// From the name of the process that holds the lock, when the system gave one, and else from what runs here.
    pub fn of(holder: Option<&str>, programs: Option<&[String]>) -> User {
        match holder {
            Some(name) if is_chilpa(name) => User::Chilpa,
            Some(name) if name.eq_ignore_ascii_case("chiltuipa") => User::Chiltuipa,
            Some(_) => User::Other,
            None if programs.is_some_and(|names| names.iter().any(|name| is_chilpa(name))) => User::Chilpa,
            None => User::Other,
        }
    }

    /// One sentence for the waiting screen and the log.
    pub fn words(self) -> String {
        match self {
            User::Chilpa => crate::lang::t("Chilpa is running and may be busy with the library."),
            User::Chiltuipa => crate::lang::t("Another chiltuipa is running and may be busy with the library."),
            User::Other => crate::lang::t("The library is in use by another program."),
        }
    }
}

/// Whether a process of that name is the desktop Chilpa.
pub fn is_chilpa(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "chilpa-qt" | "chilpa")
}

/// Another process holds the write lock of a library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// Its number, when the system says it (not from inside another sandbox).
    pub pid: Option<u32>,
}

impl Held {
    pub fn user(self) -> User {
        match self.pid.and_then(platform::program_name) {
            Some(name) => User::of(Some(&name), None),
            None => User::of(None, platform::programs().as_deref()),
        }
    }
}

/// Whether another process holds the write lock of `library` at this moment. None also when it cannot be told: no
/// library, no write log in use, or a system where it cannot be asked (Windows).
#[cfg(unix)]
pub fn held(library: &Path) -> Option<Held> {
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    use std::sync::Mutex;

    /// The byte of the `-shm` file that SQLite locks to write (`WAL_WRITE_LOCK` in its file format).
    const WRITE_LOCK: libc::off_t = 120;
    /// Every file opened here, for good. POSIX drops all locks a process has on a file when it closes any descriptor
    /// of it, so closing one would take away the locks of this process's own SQLite. Only a library whose last user
    /// left gets a new `-shm` file, so there are one or two of them.
    static OPEN: Mutex<Vec<(u64, u64, File)>> = Mutex::new(Vec::new());

    let mut name = library.as_os_str().to_os_string();
    name.push("-shm");
    let there = std::fs::metadata(&name).ok().filter(|m| m.is_file())?;
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let known = open.iter().position(|(dev, ino, _)| (*dev, *ino) == (there.dev(), there.ino()));
    let at = known.or_else(|| {
        open.push((there.dev(), there.ino(), File::open(&name).ok()?));
        Some(open.len() - 1)
    })?;
    // SAFETY: flock is plain data, and all zeros is a value of it.
    let mut ask: libc::flock = unsafe { std::mem::zeroed() };
    ask.l_type = libc::F_RDLCK as _;
    ask.l_whence = libc::SEEK_SET as _;
    ask.l_start = WRITE_LOCK;
    ask.l_len = 1;
    // SAFETY: the descriptor is open for as long as the program runs, and F_GETLK only writes into `ask`.
    if unsafe { libc::fcntl(open[at].2.as_raw_fd(), libc::F_GETLK, &mut ask) } != 0 || ask.l_type == libc::F_UNLCK as libc::c_short {
        return None;
    }
    Some(Held { pid: u32::try_from(ask.l_pid).ok().filter(|pid| *pid > 0) })
}

#[cfg(not(unix))]
pub fn held(_: &Path) -> Option<Held> {
    None
}

/// Whether what Chilpa said about a library that did not open is that another program is writing to it.
pub fn refused_for_now(why: &str) -> bool {
    why.contains("database is locked")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_holder_of_the_lock_counts_before_what_else_runs() {
        let running = ["bash".to_string(), "chilpa-qt".to_string()];
        assert_eq!(User::of(Some("chilpa-qt"), None), User::Chilpa);
        assert_eq!(User::of(Some("Chilpa"), None), User::Chilpa);
        assert_eq!(User::of(Some("chiltuipa"), None), User::Chiltuipa);
        assert_eq!(User::of(Some("sqlite3"), Some(&running)), User::Other, "Chilpa runs, and another program holds the lock");
        assert_eq!(User::of(None, Some(&running)), User::Chilpa);
        assert_eq!(User::of(None, Some(&running[..1])), User::Other);
        assert_eq!(User::of(None, None), User::Other, "what is not known is not blamed on Chilpa");
    }

    #[test]
    fn no_sentence_is_a_certainty_about_who_it_is() {
        for user in [User::Chilpa, User::Chiltuipa] {
            assert!(user.words().contains("may be"), "{}", user.words());
        }
        assert!(!User::Other.words().contains("Chilpa"));
    }

    #[test]
    fn a_library_that_is_not_there_is_not_held() {
        assert_eq!(held(Path::new("/nonexistent/chiltuipa/library.db")), None);
    }

    #[test]
    fn only_a_lock_is_worth_another_try() {
        assert!(refused_for_now("the library could not be opened: database is locked"));
        assert!(!refused_for_now("the library could not be opened: database disk image is malformed"));
        assert!(!refused_for_now(""));
    }
}
