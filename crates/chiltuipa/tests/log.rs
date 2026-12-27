//! The log is the user's own: a planted link or a fixed place in the
//! temporary folder must not decide where Chilpa's messages are written.
#![cfg(unix)]

use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A folder of its own for one test, removed when the test ends, also by a panic.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!("chiltuipa-log-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Scratch(root)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The program with nothing but what a test gives it; TMPDIR is the scratch
/// folder, so anything it wrote "to the temporary folder" is seen there.
fn started(root: &Scratch, args: &[&str], envs: &[(&str, &Path)]) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_chiltuipa"));
    command.args(args).env_clear().env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null").env("CHILPA_DEV", "1").env("TMPDIR", &root.0).current_dir(&root.0);
    for (name, value) in envs {
        command.env(name, value);
    }
    let out = command.output().unwrap();
    (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn refused(root: &Scratch, args: &[&str], envs: &[(&str, &Path)], said: &str) {
    let (code, stderr) = started(root, args, envs);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains(said), "{said:?} not in {stderr:?}");
}

#[test]
fn a_planted_link_is_not_followed_to_the_victims_file() {
    let root = Scratch::new();
    let victim = root.path("victim");
    std::fs::write(&victim, "precious").unwrap();
    let log = root.path("log");
    symlink(&victim, &log).unwrap();
    refused(&root, &["--outputs", "--log", log.to_str().unwrap()], &[], "cannot be written");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
}

#[test]
fn a_planted_link_in_the_default_place_is_not_followed_either() {
    let root = Scratch::new();
    let state = root.path("state");
    std::fs::create_dir_all(state.join("chiltuipa")).unwrap();
    let victim = root.path("victim");
    std::fs::write(&victim, "precious").unwrap();
    symlink(&victim, state.join("chiltuipa/chiltuipa.log")).unwrap();
    refused(&root, &["--outputs"], &[("XDG_STATE_HOME", &state)], "cannot be written");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
}

#[test]
fn a_planted_link_in_place_of_the_folder_is_refused() {
    let root = Scratch::new();
    let state = root.path("state");
    let elsewhere = root.path("elsewhere");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    symlink(&elsewhere, state.join("chiltuipa")).unwrap();
    refused(&root, &["--outputs"], &[("XDG_STATE_HOME", &state)], "cannot be written");
    assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none());
}

#[test]
fn a_planted_pipe_is_refused_and_does_not_hang() {
    let root = Scratch::new();
    let pipe = root.path("pipe");
    let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
    // SAFETY: a valid NUL-ended path.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    refused(&root, &["--outputs", "--log", pipe.to_str().unwrap()], &[], "cannot be written");
    // With a reader waiting, the pipe is still not taken for a log.
    let _reader = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(&pipe).unwrap();
    refused(&root, &["--outputs", "--log", pipe.to_str().unwrap()], &[], "not a regular file");
}

#[test]
fn without_a_place_of_its_own_nothing_is_logged_to_the_temporary_folder() {
    let root = Scratch::new();
    refused(&root, &["--outputs"], &[], "--log FILE");
    // TMPDIR is this folder: nothing was made in it. (Under coverage the program leaves its own
    // profile data in its working folder, which is this one: that is not a log.)
    let made: Vec<_> = std::fs::read_dir(&root.0).unwrap().map(|entry| entry.unwrap().file_name()).filter(|name| !name.to_string_lossy().ends_with(".profraw")).collect();
    assert!(made.is_empty(), "{made:?}");
}

#[test]
fn the_folder_is_private_the_file_is_too_and_the_log_is_appended_to() {
    let root = Scratch::new();
    let log = root.path("state/chiltuipa/chiltuipa.log");
    chiltuipa::log::open(&log, true).unwrap().write_all(b"one\n").unwrap();
    chiltuipa::log::open(&log, true).unwrap().write_all(b"two\n").unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "one\ntwo\n");
    assert_eq!(std::fs::metadata(&log).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(log.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn a_folder_of_the_user_that_others_may_write_to_is_tightened_not_refused() {
    let root = Scratch::new();
    let dir = root.path("chiltuipa");
    std::fs::create_dir(&dir).unwrap();
    // What create_dir_all made under umask 002 in an earlier version.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
    chiltuipa::log::open(&dir.join("chiltuipa.log"), true).unwrap().write_all(b"x").unwrap();
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn a_file_of_somebody_else_is_refused() {
    // Only root can make one; where this is not root, the check itself is
    // shown by the unit test in log.rs (a file seen with another owner).
    // SAFETY: no arguments, cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("skipped: planting a file of another owner needs root; see log.rs's own test of the check");
        return;
    }
    let root = Scratch::new();
    let theirs = root.path("theirs.log");
    std::fs::write(&theirs, "").unwrap();
    std::os::unix::fs::chown(&theirs, Some(65534), None).unwrap();
    assert_ne!(std::fs::metadata(&theirs).unwrap().uid(), 0);
    assert!(chiltuipa::log::open(&theirs, false).unwrap_err().to_string().contains("somebody else"));
}

#[test]
fn control_characters_in_the_path_do_not_reach_the_terminal() {
    let root = Scratch::new();
    let bad = root.path("bad\u{1b}[31mname");
    std::fs::write(&bad, "").unwrap();
    let victim = root.path("victim");
    std::fs::write(&victim, "").unwrap();
    std::fs::remove_file(&bad).unwrap();
    symlink(&victim, &bad).unwrap();
    let (code, stderr) = started(&root, &["--outputs", "--log", bad.to_str().unwrap()], &[]);
    assert_eq!(code, Some(1));
    assert!(!stderr.contains('\u{1b}'), "{stderr:?}");
}

#[test]
fn a_log_of_the_users_choice_is_made_with_the_folders_on_its_way() {
    let root = Scratch::new();
    let log = root.path("a/b/some.log");
    chiltuipa::log::open(&log, false).unwrap().write_all(b"x").unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "x");
    // Whatever the umask, nobody but the user can read it.
    assert_eq!(std::fs::metadata(&log).unwrap().permissions().mode() & 0o077, 0);
}

#[test]
fn a_link_a_pipe_and_a_device_are_refused_in_either_mode() {
    let root = Scratch::new();
    let victim = root.path("victim");
    std::fs::write(&victim, "precious").unwrap();
    let link = root.path("link");
    symlink(&victim, &link).unwrap();
    let pipe = root.path("pipe");
    let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
    // SAFETY: a valid NUL-ended path.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let _reader = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(&pipe).unwrap();
    for own_folder in [false, true] {
        assert!(chiltuipa::log::open(&link, own_folder).is_err());
        let said = chiltuipa::log::open(&pipe, own_folder).unwrap_err().to_string();
        assert!(said.contains("not a regular file"), "{said}");
    }
    // A device is world-writable, so it gets past the open and is stopped by the file-kind check
    // itself. Only without a folder of its own: /dev is not the user's to tighten.
    let said = chiltuipa::log::open(Path::new("/dev/null"), false).unwrap_err().to_string();
    assert!(said.contains("not a regular file"), "{said}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
}

#[test]
fn what_cannot_be_a_folder_or_a_name_is_an_error_and_nothing_else() {
    let root = Scratch::new();
    let file = root.path("file");
    std::fs::write(&file, "").unwrap();
    // A file where the folder should be, with and without a folder of its own.
    for own_folder in [true, false] {
        let why = chiltuipa::log::open(&file.join("x.log"), own_folder).unwrap_err();
        assert_eq!(why.kind(), std::io::ErrorKind::AlreadyExists, "{why}");
    }
    // A name with a NUL byte, and a path that has no name.
    let nul = Path::new(std::ffi::OsStr::from_bytes(b"nul\0name"));
    let why = chiltuipa::log::open(&root.0.join(nul), true).unwrap_err();
    assert!(why.to_string().contains("NUL"), "{why}");
    let why = chiltuipa::log::open(Path::new("/"), true).unwrap_err();
    // "/" cannot be opened for writing: Linux says it is a directory, macOS that it exists.
    assert!(why.to_string().contains("directory") || cfg!(target_os = "macos"), "{why}");
}

#[test]
fn a_folder_that_is_a_link_is_refused_for_its_own_log() {
    let root = Scratch::new();
    let real = root.path("real");
    std::fs::create_dir(&real).unwrap();
    symlink(&real, root.path("linked")).unwrap();
    assert!(chiltuipa::log::open(&root.path("linked/x.log"), true).is_err());
    assert!(!real.join("x.log").exists());
}

#[test]
fn a_folder_of_somebody_else_is_not_used_for_its_own_log() {
    // The temporary folder belongs to root and is open to everybody: no place for a log of one's own.
    // SAFETY: no arguments, cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipped: as root the temporary folder is the user's own");
        return;
    }
    // macOS has a link at /tmp, which is refused before its owner is asked.
    let folder = if cfg!(target_os = "macos") { "/private/tmp" } else { "/tmp" };
    let why = chiltuipa::log::open(&Path::new(folder).join("chiltuipa-refused.log"), true).unwrap_err();
    assert!(why.to_string().contains("somebody else"), "{why}");
    assert!(!Path::new("/tmp/chiltuipa-refused.log").exists());
}

#[test]
fn a_log_and_a_folder_left_open_by_an_earlier_version_are_closed_again() {
    let root = Scratch::new();
    let dir = root.path("state/chiltuipa");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let log = dir.join("chiltuipa.log");
    std::fs::write(&log, "before\n").unwrap();
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
    chiltuipa::log::open(&log, true).unwrap().write_all(b"after\n").unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "before\nafter\n");
    assert_eq!(std::fs::metadata(&log).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn a_relative_place_is_refused_for_the_default_log_and_nothing_is_made() {
    // The default place is always an absolute one; a relative one would be under the folder the
    // program was started from. (`--log FILE` may be relative: it is the user's choice.)
    let name = format!("chiltuipa-relative-{}", std::process::id());
    let opened = chiltuipa::log::open(&Path::new(&name).join("chiltuipa.log"), true);
    let made = Path::new(&name).exists();
    let _ = std::fs::remove_dir_all(&name);
    let why = opened.unwrap_err();
    assert_eq!(why.kind(), std::io::ErrorKind::InvalidInput, "{why}");
    assert!(why.to_string().contains("absolute"), "{why}");
    assert!(!made, "a folder was made under the current folder");
}
