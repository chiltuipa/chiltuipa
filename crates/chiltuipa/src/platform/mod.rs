//! What differs between Linux, macOS and Windows: where folders are, how a folder is linked, which
//! programs run, where the error output goes. The rest of the program asks here and has no system
//! code of its own for these. The folders are the ones `chilpa_dirs` uses on each system, because
//! Chilpa's library is looked at before Chilpa opens it.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{leave_on_close, stderr_to};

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
    if cfg!(windows) {
        let local = from_env("LOCALAPPDATA").or_else(|| home().map(|home| home.join("AppData").join("Local")))?;
        Some(local.join("chiltuipa").join("chiltuipa.log"))
    } else if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Logs/chiltuipa/chiltuipa.log"))
    } else {
        None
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
    let mut list = if cfg!(windows) { std::process::Command::new("tasklist") } else { std::process::Command::new("/bin/ps") };
    list.args(if cfg!(windows) { ["/fo", "csv", "/nh"].as_slice() } else { ["-axco", "comm="].as_slice() });
    let said = list.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok().filter(|out| out.status.success())?;
    Some(names(&String::from_utf8_lossy(&said.stdout)))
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
