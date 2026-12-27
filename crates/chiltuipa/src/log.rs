//! Where the log goes, and how it is opened: in a folder of the user's own,
//! never by following a link somebody else planted.

use std::ffi::OsString;
use std::path::PathBuf;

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
    default_path(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME"), std::env::var_os("XDG_RUNTIME_DIR"))
}

/// Only where there are links and owners to check; elsewhere nothing is logged (main.rs).
#[cfg(unix)]
pub use unix::{open, stderr_without_addresses};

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

    /// Sends stderr to `path`, with every URL cut down to its host so a query token never lands in the log.
    pub fn stderr_without_addresses(path: &Path, own_folder: bool) -> Result<()> {
        use std::io::{BufRead, BufReader, Write};
        use std::os::fd::FromRawFd;
        let mut file = open(path, own_folder)?;
        let mut fds = [0; 2];
        // SAFETY: pipe2 writes two descriptors on success; both close on exec so a child cannot keep the log pipe.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err(Error::last_os_error());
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
            let mut reader = BufReader::new(read);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let cleaned = crate::radio::hide_addresses(&line);
                        let _ = file.write_all(cleaned.as_bytes());
                        let _ = file.flush();
                    }
                    Err(_) => break,
                }
            }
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
            let file = File::open("/proc/self/exe").unwrap();
            let owner = file.metadata().unwrap().uid();
            assert!(check(&file, owner).is_ok());
            assert!(check(&file, owner.wrapping_add(1)).unwrap_err().to_string().contains("somebody else"));
            let null = File::open("/dev/null").unwrap();
            assert!(check(&null, 0).unwrap_err().to_string().contains("regular"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(text: &str) -> Option<OsString> {
        Some(text.into())
    }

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
