//! Where the log goes, and how it is opened: in a folder of the user's own,
//! never by following a link somebody else planted.

use std::ffi::OsString;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The log's place for one user: the state folder, else the runtime folder.
/// None when neither is known; the program then does not log, and does not
/// fall back to a folder everybody can write to.
pub fn default_path(state: Option<OsString>, home: Option<OsString>, runtime: Option<OsString>) -> Option<PathBuf> {
    let absolute = |value: Option<OsString>| value.map(PathBuf::from).filter(|path| path.is_absolute());
    let base = absolute(state).or_else(|| absolute(home).map(|home| home.join(".local/state"))).or_else(|| absolute(runtime))?;
    Some(base.join("chiltuipa/chiltuipa.log"))
}

/// The log's place from the environment.
pub fn default_from_env() -> Option<PathBuf> {
    if std::env::var_os("XDG_STATE_HOME").is_none() {
        if let Some(file) = crate::platform::log_file() {
            return Some(file);
        }
    }
    default_path(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME"), std::env::var_os("XDG_RUNTIME_DIR"))
}

/// The log with a folder of its own is in the default place, which is absolute. A relative one would
/// be under the folder the program was started from, which other people may be able to write to.
pub(crate) fn absolute_if_own(path: &Path, own_folder: bool) -> Result<()> {
    if own_folder && !path.is_absolute() {
        return Err(Error::new(ErrorKind::InvalidInput, "the path of the default log is not absolute"));
    }
    Ok(())
}

/// Opens the log for appending: a regular file of this user, private to this user, and with
/// `own_folder` (the default place) in a folder that is too. Links, pipes and devices are refused.
/// Windows says these things in its own way (platform/windows.rs).
#[cfg(unix)]
pub use unix::{open, redirect_without_addresses, stderr_without_addresses};
#[cfg(windows)]
pub use crate::platform::open_log as open;

#[cfg(unix)]
mod unix {
    use std::ffi::CString;
    use std::fs::{DirBuilder, File, OpenOptions};
    use std::io::{Error, ErrorKind, Result};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    /// Opens the log for appending. The file must be a regular file of this
    /// user: a link, a pipe, a device or a file of somebody else is refused,
    /// and nothing waits for a pipe's other end.
    ///
    /// With `own_folder` (the default place) the folders are made 0700 when
    /// this creates them. The last folder is opened without following a link,
    /// must be this user's own (made 0700 when it was open to others), and the
    /// file is opened inside that very folder, so a link swapped in for the
    /// folder afterwards changes nothing. Without it (`--log FILE`) only the
    /// last component of the path is protected; the folders on the way are the
    /// user's choice.
    pub fn open(path: &Path, own_folder: bool) -> Result<File> {
        super::absolute_if_own(path, own_folder)?;
        // SAFETY: no arguments, cannot fail.
        let me = unsafe { libc::geteuid() };
        let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
        let file = match (own_folder, folder, path.file_name()) {
            (true, Some(folder), Some(name)) => {
                DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
                let folder = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(folder)?;
                let meta = folder.metadata()?;
                if meta.uid() != me {
                    return Err(Error::new(ErrorKind::PermissionDenied, "its folder belongs to somebody else"));
                }
                if meta.mode() & 0o077 != 0 {
                    folder.set_permissions(std::fs::Permissions::from_mode(0o700))?;
                }
                inside(&folder, name.as_bytes())?
            }
            _ => {
                if let Some(folder) = folder {
                    std::fs::create_dir_all(folder)?;
                }
                OpenOptions::new().create(true).append(true).mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY).open(path)?
            }
        };
        check(&file, me)?;
        // A log made by an earlier version, or by hand, may be open to others: it is not any more.
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        Ok(file)
    }

    /// The file `name` of an open folder, created with 0600 when it is new.
    fn inside(folder: &File, name: &[u8]) -> Result<File> {
        let name = CString::new(name).map_err(|_| Error::new(ErrorKind::InvalidInput, "the name has a NUL"))?;
        let flags = libc::O_WRONLY | libc::O_APPEND | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC;
        for create in [libc::O_CREAT | libc::O_EXCL, 0] {
            // SAFETY: the folder is open and the name ends in NUL.
            let fd = unsafe { libc::openat(folder.as_raw_fd(), name.as_ptr(), flags | create, libc::c_uint::from(0o600u16)) };
            if fd >= 0 {
                // SAFETY: openat returned this descriptor and nothing else owns it.
                let file = unsafe { File::from_raw_fd(fd) };
                return Ok(file);
            }
            let why = Error::last_os_error();
            if why.kind() != ErrorKind::AlreadyExists {
                return Err(why);
            }
        }
        Err(Error::new(ErrorKind::AlreadyExists, "the file came and went while it was opened"))
    }

    /// The longest line kept whole. A line is redacted as one piece: an address cut in two would lose its
    /// `://` in the second half and reach the log with its token.
    const MAX_LOG_LINE: usize = 64 * 1024;

    /// Reads one line, up to and with its newline, without failing on non-UTF-8 bytes. Of a line over `max`
    /// bytes the rest is thrown away, and so is the last word before the cut, which may be half an address.
    fn read_bounded_line<R: std::io::BufRead>(reader: &mut R, buf: &mut Vec<u8>, max: usize) -> Result<usize> {
        buf.clear();
        let mut read = 0;
        let mut over = false;
        loop {
            let available = match reader.fill_buf() {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if available.is_empty() {
                break;
            }
            let newline = available.iter().position(|&b| b == b'\n');
            let take = newline.map_or(available.len(), |at| at + 1);
            let room = max - buf.len();
            over |= take > room;
            buf.extend_from_slice(&available[..take.min(room)]);
            reader.consume(take);
            read += take;
            if newline.is_some() {
                break;
            }
        }
        if over {
            let whole = buf.iter().rposition(u8::is_ascii_whitespace).map_or(0, |at| at + 1);
            buf.truncate(whole);
            buf.extend_from_slice("…\n".as_bytes());
        }
        Ok(read)
    }

    pub(super) fn forward_redacted<R: std::io::BufRead, W: std::io::Write>(mut reader: R, mut out: W) {
        let mut buf = Vec::with_capacity(4096);
        loop {
            match read_bounded_line(&mut reader, &mut buf, MAX_LOG_LINE) {
                Ok(0) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    let cleaned = crate::radio::hide_addresses(&line);
                    if out.write_all(cleaned.as_bytes()).is_err() {
                        break;
                    }
                    let _ = out.flush();
                }
                Err(_) => break,
            }
        }
    }

    /// Sends stderr to `path`, with every URL cut down to its host so a query token never lands in the log.
    pub fn stderr_without_addresses(path: &Path, own_folder: bool) -> Result<()> {
        redirect_without_addresses(open(path, own_folder)?)
    }

    /// The second half of [`stderr_without_addresses`], for a log that is already open. It starts a
    /// thread, so it comes after the last change of the environment.
    pub fn redirect_without_addresses(file: File) -> Result<()> {
        use std::io::BufReader;
        use std::os::fd::FromRawFd;
        let mut fds = [0; 2];
        // SAFETY: pipe writes two descriptors on success.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(Error::last_os_error());
        }
        for fd in fds {
            // SAFETY: fd is an open descriptor; FD_CLOEXEC prevents children from inheriting it.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
            if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
                let why = Error::last_os_error();
                unsafe {
                    libc::close(fds[0]);
                    libc::close(fds[1]);
                }
                return Err(why);
            }
        }
        // SAFETY: both descriptors are open; stderr is replaced, not closed.
        if unsafe { libc::dup2(fds[1], 2) } < 0 {
            let why = Error::last_os_error();
            unsafe {
                libc::close(fds[0]);
                libc::close(fds[1]);
            }
            return Err(why);
        }
        unsafe { libc::close(fds[1]) };
        // SAFETY: fds[0] is the read end of the pipe and nothing else owns it.
        let read = unsafe { File::from_raw_fd(fds[0]) };
        std::thread::Builder::new().name("chiltuipa-log".into()).spawn(move || {
            forward_redacted(BufReader::new(read), file);
        })?;
        Ok(())
    }

    /// A regular file of this user, and nothing else.
    pub(super) fn check(file: &File, me: u32) -> Result<()> {
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(Error::new(ErrorKind::PermissionDenied, "it is not a regular file"));
        }
        if meta.uid() != me {
            return Err(Error::new(ErrorKind::PermissionDenied, "it is a file of somebody else"));
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_file_of_another_owner_is_refused_and_a_pipe_too() {
            let file = File::open(std::env::current_exe().unwrap()).unwrap();
            let owner = file.metadata().unwrap().uid();
            assert!(check(&file, owner).is_ok());
            assert!(check(&file, owner.wrapping_add(1)).unwrap_err().to_string().contains("somebody else"));
            let null = File::open("/dev/null").unwrap();
            assert!(check(&null, 0).unwrap_err().to_string().contains("regular"));
        }

        #[test]
        fn an_address_split_over_a_cut_is_redacted_whole() {
            use std::io::{BufReader, Cursor};
            // The token starts after byte 16384, the address before it; a second line is over the cap.
            for (cut, secret) in [(16 * 1024, "topsecret"), (MAX_LOG_LINE, "hunter2")] {
                let lead = "x".repeat(cut - 30);
                let line = format!("{lead} https://alice:hunter2@radio.example/live?token=topsecret end\nnext line\n");
                let mut out = Vec::new();
                forward_redacted(BufReader::new(Cursor::new(line.into_bytes())), &mut out);
                let text = String::from_utf8(out).unwrap();
                assert!(!text.contains(secret) && !text.contains("alice") && !text.contains("topsec"), "{cut}: {}", &text[text.len() - 80..]);
                assert!(text.ends_with("next line\n"), "{cut}");
            }
        }

        #[test]
        fn stderr_redacts_urls_and_survives_non_utf8_bytes() {
            use std::io::Cursor;
            let mut input = Vec::new();
            input.extend_from_slice(b"bad \xff\xfe bytes\n");
            input.extend_from_slice(b"stream https://alice:secret99@radio.example:8000/live?token=topsecret failed\n");
            let mut out = Vec::new();
            forward_redacted(Cursor::new(input), &mut out);
            let text = String::from_utf8(out).unwrap();
            assert!(text.contains("bad \u{fffd}\u{fffd} bytes"), "{text}");
            assert!(text.contains("https://radio.example"), "{text}");
            assert!(!text.contains("secret99") && !text.contains("topsecret"), "{text}");

            // Also verify stderr_without_addresses end-to-end while preserving fd 2.
            let dir = std::env::temp_dir().join(format!("chiltuipa-log-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("test.log");
            let saved_stderr = unsafe { libc::dup(2) };
            assert!(saved_stderr >= 0);
            stderr_without_addresses(&path, false).unwrap();
            let msg = b"first \xff line\nurl https://user:pw@example.org/x?k=123\n";
            unsafe {
                libc::write(2, msg.as_ptr().cast(), msg.len());
                libc::dup2(saved_stderr, 2);
                libc::close(saved_stderr);
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            let mut logged = String::new();
            while std::time::Instant::now() < deadline {
                logged = std::fs::read_to_string(&path).unwrap_or_default();
                if logged.contains("https://example.org") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let _ = std::fs::remove_dir_all(&dir);
            assert!(logged.contains("https://example.org"), "{logged}");
            assert!(!logged.contains("pw") && !logged.contains("123"), "{logged}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(text: &str) -> Option<OsString> {
        Some(text.into())
    }

    #[cfg(unix)]
    #[test]
    fn it_prefers_the_state_folder_then_home_then_the_runtime_folder() {
        assert_eq!(default_path(os("/s"), os("/h"), os("/r")), Some("/s/chiltuipa/chiltuipa.log".into()));
        assert_eq!(default_path(None, os("/h"), os("/r")), Some("/h/.local/state/chiltuipa/chiltuipa.log".into()));
        assert_eq!(default_path(os("relative"), None, os("/r")), Some("/r/chiltuipa/chiltuipa.log".into()));
    }

    #[test]
    fn it_has_no_place_to_log_to_when_nothing_of_the_user_is_known() {
        assert_eq!(default_path(None, None, None), None);
        assert_eq!(default_path(os("a"), os("b"), os("c")), None);
    }
}
