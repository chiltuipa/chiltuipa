//! What differs between Linux, macOS and Windows: where folders are, how a folder is linked, which
//! programs run, where the error output goes. The rest of the program asks here and has no system
//! code of its own for these. The folders are the ones `chilpa_dirs` uses on each system, because
//! Chilpa's library is looked at before Chilpa opens it.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{leave_on_close, open_log, stderr_to};

fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// The user's own folder.
pub fn home() -> Option<PathBuf> {
    if cfg!(windows) { from_env("HOME").or_else(|| from_env("USERPROFILE")) } else { from_env("HOME") }
}

/// Where programs keep their data when no XDG variable says so.
pub fn data_base() -> Option<PathBuf> {
    if cfg!(windows) {
        from_env("APPDATA").or_else(|| home().map(|home| home.join("AppData").join("Roaming")))
    } else if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Application Support"))
    } else {
        home().map(|home| home.join(".local/share"))
    }
}

/// Where programs keep their settings when no XDG variable says so.
pub fn config_base() -> Option<PathBuf> {
    if cfg!(any(windows, target_os = "macos")) { data_base() } else { home().map(|home| home.join(".config")) }
}

/// Where the log goes when no XDG variable says so; None leaves it to `log::default_path`.
pub fn log_file() -> Option<PathBuf> {
    let system = if cfg!(windows) {
        System::Windows
    } else if cfg!(target_os = "macos") {
        System::Mac
    } else {
        System::Other
    };
    log_file_in(system, |name| std::env::var_os(name))
}

#[derive(Clone, Copy)]
enum System {
    Windows,
    Mac,
    Other,
}

/// The log's place on `system`, from the values `env` gives. A value counts only when it is an
/// absolute path: a relative one would put the log under the folder the program was started from,
/// which may be one other people can write to. Without such a value there is no place (None), and
/// the program then refuses to log, as `log::default_path` does.
fn log_file_in(system: System, env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let absolute = |name: &str| env(name).map(PathBuf::from).filter(|path| path.is_absolute());
    match system {
        System::Windows => {
            let local = absolute("LOCALAPPDATA").or_else(|| absolute("HOME").or_else(|| absolute("USERPROFILE")).map(|home| home.join("AppData").join("Local")))?;
            Some(local.join("chiltuipa").join("chiltuipa.log"))
        }
        System::Mac => absolute("HOME").map(|home| home.join("Library/Logs/chiltuipa/chiltuipa.log")),
        System::Other => None,
    }
}

/// The path a folder really has, spelled as Chilpa's library spells it: Windows puts `\\?\` before a
/// resolved path, and the same folder added in Chilpa would be a second one.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    let real = path.canonicalize()?;
    Ok(if cfg!(windows) { real.to_str().map_or_else(|| real.clone(), plain) } else { real })
}

fn plain(real: &str) -> PathBuf {
    match real.strip_prefix(r"\\?\") {
        Some(share) if share.starts_with(r"UNC\") => format!(r"\\{}", &share[4..]).into(),
        Some(drive) if drive.as_bytes().get(1) == Some(&b':') => drive.into(),
        _ => real.into(),
    }
}

/// Folders only the user can read. On Windows they inherit that from the user's profile.
pub fn private_dirs(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(path)
}

/// Opens a file for writing that only the user can read, emptied.
pub fn private_file(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.write(true).create(true).truncate(true).open(path)
}

/// Makes `here` another way into the folder `target`. A junction on Windows: a symbolic link needs
/// administrator rights or the developer mode there.
pub fn link_folder(target: &Path, here: &Path) -> io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, here);
    #[cfg(windows)]
    return junction::create(target, here);
}

/// Takes such a link away, never what it leads to.
pub fn unlink_folder(here: &Path) -> io::Result<()> {
    // `remove_dir` takes a junction away and refuses a folder with something in it.
    if cfg!(windows) { std::fs::remove_dir(here) } else { std::fs::remove_file(here) }
}

/// The names of the running programs, without folder. None when the system does not say.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn programs() -> Option<Vec<String>> {
    let folders = std::fs::read_dir("/proc").ok()?.flatten().filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()));
    Some(folders.filter_map(|e| std::fs::read_to_string(e.path().join("comm")).ok()).map(|name| name.trim().to_string()).collect())
}

/// The names of the running programs, without folder. None when the system does not say.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn programs() -> Option<Vec<String>> {
    let mut list = if cfg!(windows) { std::process::Command::new(tasklist(std::env::var_os("SystemRoot"))?) } else { std::process::Command::new("/bin/ps") };
    list.args(if cfg!(windows) { ["/fo", "csv", "/nh"].as_slice() } else { ["-axco", "comm="].as_slice() });
    let said = list.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok().filter(|out| out.status.success())?;
    Some(names(&String::from_utf8_lossy(&said.stdout)))
}

/// The name of the process with that number, without folder. None when it is gone or the system does not say.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn program_name(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|name| name.trim().to_string()).filter(|name| !name.is_empty())
}

/// The name of the process with that number, without folder. None when it is gone or the system does not say.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn program_name(pid: u32) -> Option<String> {
    if cfg!(windows) {
        return None;
    }
    let said = std::process::Command::new("/bin/ps").args(["-c", "-o", "comm=", "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok().filter(|out| out.status.success())?;
    names(&String::from_utf8_lossy(&said.stdout)).into_iter().next()
}

/// `tasklist.exe` of the system, by its absolute path: Windows looks for a bare program name in the
/// folder the program was started from first, and a file planted there would run. `system_root` is
/// the value of `SystemRoot`; missing or relative (also empty) it is None: the system does not say.
#[cfg_attr(not(windows), allow(dead_code))]
fn tasklist(system_root: Option<OsString>) -> Option<PathBuf> {
    let root = system_root.map(PathBuf::from).filter(|path| path.is_absolute())?;
    Some(root.join("System32").join("tasklist.exe"))
}

/// One name a line, as `ps` says it or as the first column of `tasklist` in quotes.
#[cfg_attr(any(target_os = "linux", target_os = "android"), allow(dead_code))]
fn names(said: &str) -> Vec<String> {
    said.lines().map(|line| line.trim().strip_prefix('"').and_then(|rest| rest.split('"').next()).unwrap_or(line).trim())
        .map(|name| name.strip_suffix(".exe").unwrap_or(name).to_string()).filter(|name| !name.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An absolute path on every system the tests run on: Windows wants a drive in front.
    fn abs(path: &str) -> String {
        format!("{}{path}", if cfg!(windows) { "C:" } else { "" })
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, String)> = pairs.iter().map(|(key, value)| (key.to_string(), if value.starts_with('/') { abs(value) } else { value.to_string() })).collect();
        move |name: &str| pairs.iter().find(|(key, _)| key == name).map(|(_, value)| OsString::from(value))
    }

    fn log_in(home: &str, tail: &[&str]) -> Option<PathBuf> {
        let mut path = PathBuf::from(abs(home));
        path.extend(tail);
        Some(path)
    }

    #[test]
    fn a_relative_or_missing_place_of_the_log_is_no_place() {
        // Absolute values are used, as before.
        assert_eq!(log_file_in(System::Mac, env(&[("HOME", "/Users/me")])), log_in("/Users/me", &["Library/Logs/chiltuipa/chiltuipa.log"]));
        assert_eq!(log_file_in(System::Windows, env(&[("LOCALAPPDATA", "/local")])), log_in("/local", &["chiltuipa", "chiltuipa.log"]));
        assert_eq!(log_file_in(System::Windows, env(&[("USERPROFILE", "/profile")])), log_in("/profile", &["AppData", "Local", "chiltuipa", "chiltuipa.log"]));
        // A relative home puts the log under the current folder: refused.
        assert_eq!(log_file_in(System::Mac, env(&[("HOME", "relative")])), None);
        assert_eq!(log_file_in(System::Mac, env(&[("HOME", "")])), None);
        assert_eq!(log_file_in(System::Windows, env(&[("LOCALAPPDATA", "relative"), ("HOME", "also/relative"), ("USERPROFILE", "..")])), None);
        assert_eq!(log_file_in(System::Windows, env(&[])), None);
        // A relative value does not hide an absolute one behind it.
        assert_eq!(log_file_in(System::Windows, env(&[("LOCALAPPDATA", "relative"), ("USERPROFILE", "/profile")])), log_in("/profile", &["AppData", "Local", "chiltuipa", "chiltuipa.log"]));
        assert_eq!(log_file_in(System::Windows, env(&[("HOME", "relative"), ("USERPROFILE", "/profile")])), log_in("/profile", &["AppData", "Local", "chiltuipa", "chiltuipa.log"]));
        assert_eq!(log_file_in(System::Other, env(&[("HOME", "/h"), ("LOCALAPPDATA", "/l")])), None);
    }

    #[test]
    fn tasklist_is_started_by_an_absolute_path_or_not_at_all() {
        let root = |text: &str| tasklist(Some(text.into()));
        assert_eq!(root(&abs("/win")), Some(PathBuf::from(abs("/win")).join("System32").join("tasklist.exe")));
        assert_eq!(root("relative"), None);
        assert_eq!(root("."), None);
        assert_eq!(root(""), None);
        assert_eq!(tasklist(None), None);
    }

    #[test]
    fn the_names_of_both_lists_are_read() {
        assert_eq!(names("launchd\nchilpa-qt\n"), ["launchd", "chilpa-qt"]);
        assert_eq!(names("\"chilpa-qt.exe\",\"4242\",\"Console\",\"1\",\"80,000 K\"\r\n"), ["chilpa-qt"]);
    }

    #[test]
    fn a_resolved_windows_path_is_spelled_as_the_user_does() {
        assert_eq!(plain(r"\\?\C:\Music\A"), PathBuf::from(r"C:\Music\A"));
        assert_eq!(plain(r"\\?\UNC\nas\music"), PathBuf::from(r"\\nas\music"));
        assert_eq!(plain(r"\\?\Volume{1}\a"), PathBuf::from(r"\\?\Volume{1}\a"));
        assert_eq!(plain("/music"), PathBuf::from("/music"));
    }

    #[test]
    fn this_program_is_among_the_running_ones() {
        let me = std::env::current_exe().unwrap().file_stem().unwrap().to_string_lossy().into_owned();
        // Linux keeps 15 letters of a name, macOS 16.
        let start = &me[..me.len().min(15)];
        assert!(programs().unwrap().iter().any(|name| name.starts_with(start)), "{start}");
    }

    #[test]
    fn a_link_leads_to_the_folder_and_goes_without_it() {
        let root = std::env::temp_dir().join(format!("chiltuipa-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("real")).unwrap();
        std::fs::write(root.join("real/file"), "here").unwrap();
        link_folder(&root.join("real"), &root.join("link")).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("link/file")).unwrap(), "here");
        assert!(std::fs::symlink_metadata(root.join("link")).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_link(root.join("link")).unwrap(), root.join("real"));
        unlink_folder(&root.join("link")).unwrap();
        assert!(!root.join("link").exists() && root.join("real/file").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
