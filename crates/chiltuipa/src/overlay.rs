//! A settings profile of its own, beside Chilpa's data.
//!
//! Chilpa and this program can run at the same time. They share Chilpa's data
//! folder as it is: the library with its write log (the log lies beside the
//! file it belongs to, so the file is never reached through a link), the
//! plugins, sign-ins, servers and covers. What one program changes the other
//! sees. The queue and the resume places are single files that whoever saves
//! last overwrites.
//!
//! Only the settings are the program's own. The interface keeps tabs and
//! keys in the settings file, and a scan Chilpa schedules or has left
//! interrupted must not start again from this program. So the program works
//! on a configuration folder of its own, in which every folder of Chilpa's is
//! a link and the settings file is Chilpa's except for the keys that are the
//! program's own. This module writes nothing into Chilpa's own folders.

use std::collections::BTreeMap;
use std::io;
use crate::platform::{self, link_folder, private_dirs, private_file, unlink_folder};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Chilpa's folder name under the data and the config base.
const NAME: &str = "chilpa";

/// Settings that are the program's own: how it looks and what it was asked.
/// The interrupted scan intent is here too, so that a scan Chilpa left
/// interrupted is not started again from this program. `library.scanPolicies`
/// is shared with Chilpa so both programs follow the same folder schedules.
const OWN_SETTINGS: &[&str] = &["ui.", "layout", "visualizer", "window.", "library.scanIntent"];

/// The scan schedule key shared with desktop Chilpa.
const SCAN_POLICIES: &str = "library.scanPolicies";

/// Settings this program saves itself (the output it plays to, its language, the
/// order of albums, the last folder, the volume and its mute, infinite play): they start as
/// Chilpa's value and are the program's own from then on, or the next start
/// would undo them (#208: the volume was written here and rebuilt from
/// Chilpa's file, which this program never writes, at every start).
const SEEDED_SETTINGS: &[&str] = &["output", "language", "album_sort", "last_folder", "playback.volume", "playback.muted", "queue.infinite", "ui.lyrics.follow"];

/// The one `ui.` setting that is Chilpa's choice and not the program's: the
/// sections of the home page. It follows Chilpa's settings file on every
/// start, unless the program's own file holds a line for it that was not
/// copied from Chilpa (a line put there by the user). The line last copied is
/// remembered in a comment, so a copy is told from a line of the user's.
const FOLLOWED_SETTING: &str = "ui.home.sections";

/// What Chilpa's Moods keeps in the settings begins with this. Moods listens to the whole library by itself
/// once its switch is on, and it turns that switch on where its plugin was used and nobody chose yet. Like an
/// interrupted scan that work is the desktop's: two programs would do it at once, in one library. So the switch
/// is off in this program at every start, whatever Chilpa's file or an older copy here says. What Moods found
/// out is in the library and is used from there.
pub(crate) const MOODS: &str = "moods.";
const MOODS_OFF: &str = "moods.on = false";

/// The comment that remembers the line last copied from Chilpa.
const COPIED: &str = "# chiltuipa copied from Chilpa: ";

static REAL_CONFIG: OnceLock<PathBuf> = OnceLock::new();

/// Where the program's own `chiltuipa/config` lives: the configuration base
/// the user's session has, not the profile made here.
pub fn real_config_base() -> Option<&'static Path> {
    REAL_CONFIG.get().map(PathBuf::as_path)
}

/// Moves the program onto its own configuration for this run. Call it before
/// anything reads `chilpa_api`'s folders and before any thread starts.
pub fn enter() -> Result<ProfileLock, String> {
    enter_when(false)
}

/// [`enter`] for a window that finds no player: the lock may still be held by a player that is ending (its socket
/// is gone first), so it is waited for a moment.
pub fn enter_waiting() -> Result<ProfileLock, String> {
    enter_when(true)
}

fn enter_when(wait: bool) -> Result<ProfileLock, String> {
    let (data, config) = (base("XDG_DATA_HOME", platform::data_base).map_err(|e| e.to_string())?, base("XDG_CONFIG_HOME", platform::config_base).map_err(|e| e.to_string())?);
    let root = data.join("chiltuipa").join("profile");
    // The lock first: a second program on this profile must not touch it.
    let lock = if wait { lock_when_free(&root)? } else { lock_at(&root)? };
    sync(&config.join(NAME), &root.join("config").join(NAME)).map_err(|e| chilpa_i18n::t_args("chiltuipa: its own settings could not be made: {}", &[&e.to_string()]))?;
    let _ = REAL_CONFIG.set(config);
    std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
    Ok(lock)
}

/// What went wrong in [`enter_window_once`], for the sentence the window ends with.
static WINDOW_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn window_error() -> Option<String> {
    WINDOW_ERROR.lock().map_or(None, |e| e.clone())
}

/// [`enter_window`] once: the setup the window of a player makes while it has no other thread. A second call
/// (a restart of the player from the window) does nothing.
pub fn enter_window_once() -> Result<(), String> {
    static ENTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ENTERED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Ok(());
    }
    enter_window().inspect_err(|why| {
        ENTERED.store(false, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut e) = WINDOW_ERROR.lock() {
            *e = Some(why.clone());
        }
    })
}

/// The window of a player: it works on a configuration folder of its own, `<data>/chiltuipa/profile/window/config`,
/// made from Chilpa's and the player's settings under a short lock (two windows may start at once), with
/// `playback.keepQueue = false` forced. With that its facade neither restores nor writes the session, so the
/// player's `listenlist.json`, `queue.json` and `sounding.json` stay as they are. This never calls
/// `set_keep_queue(false)`, which would delete those files. The profile lock is the player's alone: not taken here.
pub fn enter_window() -> Result<(), String> {
    let made = |e: io::Error| chilpa_i18n::t_args("chiltuipa: the window's settings could not be made: {}", &[&e.to_string()]);
    let (data, config) = (base("XDG_DATA_HOME", platform::data_base).map_err(made)?, base("XDG_CONFIG_HOME", platform::config_base).map_err(made)?);
    let player = data.join("chiltuipa").join("profile");
    let root = player.join("window");
    let own = root.join("config").join(NAME);
    private_dirs(&own).map_err(made)?;
    let guard = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join("syncing")).map_err(made)?;
    // The system's own lock on a file; it waits for another window that is syncing.
    guard.lock().map_err(made)?;
    sync(&config.join(NAME), &own).map_err(made)?;
    settings(&player.join("config").join(NAME).join("settings.conf"), &own.join("settings.conf")).map_err(made)?;
    force_line(&own.join("settings.conf"), KEEP_QUEUE, "false").map_err(made)?;
    drop(guard);
    let _ = REAL_CONFIG.set(config);
    std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
    Ok(())
}

/// The setting that makes the facade keep no session (`KEEP_QUEUE` of chilpa-api).
const KEEP_QUEUE: &str = "playback.keepQueue";

/// Leaves a window: the facade is not dropped (its Drop would save a session), the program ends.
pub fn leave_window(api: chilpa_api::Chilpa, code: i32) -> ! {
    std::mem::forget(api);
    // The window's own settings are written from a thread of Chilpa's: the end waits for it.
    crate::player::process::settle_settings();
    std::process::exit(code)
}

/// Writes one folder's scan policy into Chilpa's own settings file (when running
/// under the overlay profile), so desktop Chilpa sees the same schedule.
pub fn save_scan_policy(path: &str, policy_key: &str) -> io::Result<()> {
    let Some(real) = real_config_base() else { return Ok(()) };
    save_scan_policy_in(real, path, policy_key)
}

fn read_existing(file: &Path) -> io::Result<String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

fn unique_temp(file: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{}.tmp", std::process::id(), n));
    file.with_file_name(name)
}

fn write_atomic(file: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    let new = unique_temp(file);
    let result = private_file(&new).and_then(|mut out| {
        out.write_all(text.as_bytes())?;
        out.sync_all()
    });
    if let Err(e) = result {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&new, file) {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    Ok(())
}

fn save_scan_policy_in(real: &Path, path: &str, policy_key: &str) -> io::Result<()> {
    let dir = real.join(NAME);
    let file = dir.join("settings.conf");
    private_dirs(&dir)?;
    let old = read_existing(&file)?;
    let existing = old
        .lines()
        .find(|l| l.contains('=') && key_of(l) == SCAN_POLICIES)
        .and_then(|l| l.split_once('='))
        .map_or("{}", |(_, v)| v.trim());
    let mut map: BTreeMap<String, String> = serde_json::from_str(existing)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if policy_key == "manual" {
        map.remove(path);
    } else {
        map.insert(path.to_owned(), policy_key.to_owned());
    }
    let json = serde_json::to_string(&map).map_err(io::Error::other)?;
    force_line(&file, SCAN_POLICIES, &json)
}

/// Makes `key = value` the only line for that key in a settings file, written through a new file.
fn force_line(file: &Path, key: &str, value: &str) -> io::Result<()> {
    let old = read_existing(file)?;
    let mut text: String = old.lines().filter(|l| !(l.contains('=') && key_of(l) == key)).map(|l| format!("{l}\n")).collect();
    text.push_str(&format!("{key} = {value}\n"));
    if text != old {
        write_atomic(file, &text)?;
    }
    Ok(())
}

/// The lock on the profile, as a guard that may be cloned: the last clone to go frees the lock.
/// The player's listener keeps one while its socket exists and `main` keeps one until the facade has
/// been dropped (which writes the queue), so a new player cannot start in between.
#[derive(Clone, Debug)]
#[allow(dead_code)] // held for its Drop only
pub struct ProfileLock(std::sync::Arc<std::fs::File>);

#[cfg(any(unix, windows))]
impl chilpa_chiltuipa_remote::local::HoldsProfileLock for ProfileLock {}

/// What a second chiltuipa on one profile is told; it says nothing of Chilpa or a window.
pub fn already_running() -> String {
    chilpa_i18n::t("Chiltuipa is already running in another terminal. Close it there with :qa.")
}

/// What a second chiltuipa on one profile is told when the holder's process id is known.
pub fn already_running_for(pid: Option<u32>) -> String {
    let Some(pid) = pid else { return already_running() };
    let end = if cfg!(windows) { format!("taskkill /PID {pid}") } else { format!("kill {pid}") };
    chilpa_i18n::t_args(
        "Chiltuipa is already running in another terminal (process {}). Close it there with :qa. If it does not answer, end it with: {}",
        &[&pid.to_string(), &end],
    )
}

pub fn is_already_running(why: &str) -> bool {
    if why == already_running() {
        return true;
    }
    let template = chilpa_i18n::t(
        "Chiltuipa is already running in another terminal (process {}). Close it there with :qa. If it does not answer, end it with: {}",
    );
    let prefix = template.split("{}").next().unwrap_or("");
    !prefix.is_empty() && why.starts_with(prefix)
}

fn write_holder_pid(file: &mut std::fs::File, pid: u32) -> io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    writeln!(file, "{pid}")?;
    file.flush()
}

/// Where the holder of the lock in `root` writes its process id. Windows lets no other process read a locked file, so
/// there it is a file beside the lock.
fn holder_file(root: &Path) -> PathBuf {
    root.join(if cfg!(windows) { "running.pid" } else { "running" })
}

fn read_holder_pid(path: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    let pid: u32 = text.trim().parse().ok()?;
    (pid > 0).then_some(pid)
}

/// How long a start waits for a lock held by a player that is ending: the player saves, then waits for the settings
/// to reach the disk, and only then lets the lock go.
const ENDING: std::time::Duration = std::time::Duration::from_millis(2500);

/// [`lock_at`], tried again for a moment when the lock is held: the holder may be a player on its way out.
fn lock_when_free(root: &Path) -> Result<ProfileLock, String> {
    let until = std::time::Instant::now() + ENDING;
    loop {
        match lock_at(root) {
            Err(why) if is_already_running(&why) && std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(50)),
            other => return other,
        }
    }
}

/// The lock on one profile folder: the system's own lock on a file (a flock on Unix), which needs no session bus and
/// goes with the process, however it ends.
pub fn lock_at(root: &Path) -> Result<ProfileLock, String> {
    private_dirs(root).map_err(|why| chilpa_i18n::t_args("chiltuipa: {} cannot be made: {}", &[&root.display().to_string(), &why.to_string()]))?;
    let mut file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join("running"))
        .map_err(|why| chilpa_i18n::t_args("chiltuipa: its lock cannot be opened: {}", &[&why.to_string()]))?;
    if file.try_lock().is_err() {
        return Err(already_running_for(read_holder_pid(&holder_file(root))));
    }
    let pid = std::process::id();
    let _ = if cfg!(windows) {
        std::fs::File::create(holder_file(root)).and_then(|mut beside| write_holder_pid(&mut beside, pid))
    } else {
        write_holder_pid(&mut file, pid)
    };
    Ok(ProfileLock(std::sync::Arc::new(file)))
}

fn base(variable: &str, usual: fn() -> Option<PathBuf>) -> io::Result<PathBuf> {
    match std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute()) {
        Some(path) => Ok(path),
        None => usual().ok_or_else(|| io::Error::other("neither the XDG folder nor HOME is set")),
    }
}

/// Makes `own` hold a link for each folder of `real` and the settings file.
pub fn sync(real: &Path, own: &Path) -> io::Result<()> {
    private_dirs(own)?;
    if real.is_dir() {
        for entry in std::fs::read_dir(real)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let (target, here) = (entry.path(), own.join(entry.file_name()));
            match std::fs::symlink_metadata(&here) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    if std::fs::read_link(&here)? != target {
                        unlink_folder(&here)?;
                        link_folder(&target, &here)?;
                    }
                }
                Ok(_) => eprintln!("chiltuipa: {} exists in both profiles and is not shared", here.display()),
                Err(_) => link_folder(&target, &here)?,
            }
        }
    }
    settings(&real.join("settings.conf"), &own.join("settings.conf"))
}

fn key_of(line: &str) -> &str {
    line.split_once('=').map_or(line, |(key, _)| key).trim()
}

fn seeded(key: &str) -> bool {
    SEEDED_SETTINGS.contains(&key)
}

/// Whether a window of a player keeps a change of this setting: it is the program's own (see `OWN_SETTINGS`), so its
/// file is not made anew from Chilpa's at the next start.
pub fn window_keeps(key: &str) -> bool {
    key == "appearance.language" || own_setting(key)
}

fn own_setting(key: &str) -> bool {
    key != FOLLOWED_SETTING && (seeded(key) || OWN_SETTINGS.iter().any(|own| key == *own || (own.ends_with('.') && key.starts_with(own))))
}

/// The program's settings file: Chilpa's, except the settings that are the
/// program's own, which keep their last value here.
///
/// The home sections are the exception: Chilpa's choice, unless the user set
/// one here (see `FOLLOWED_SETTING`).
fn settings(real: &Path, own: &Path) -> io::Result<()> {
    let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
    let (theirs, ours) = (read(real), read(own));
    let mine: BTreeMap<&str, &str> = ours.lines().filter(|l| l.contains('=') && own_setting(key_of(l))).map(|l| (key_of(l), l)).collect();
    let mut text = String::new();
    let mut seen: Vec<&str> = Vec::new();
    // The home sections: Chilpa's line, unless the user put one here.
    let own_line = ours.lines().find(|l| l.contains('=') && key_of(l) == FOLLOWED_SETTING).map(str::trim);
    let copied = ours.lines().find_map(|l| l.strip_prefix(COPIED)).map(str::trim);
    let own_wins = own_line.is_some_and(|l| Some(l) != copied);
    let mut followed: Option<&str> = None;
    // Chilpa's file line by line, as it is (comments and lines this program does
    // not know stay), with its own keys taken from this program's copy.
    for line in theirs.lines() {
        if line.contains('=') && key_of(line).starts_with(MOODS) {
            continue;
        }
        if line.contains('=') && key_of(line) == FOLLOWED_SETTING {
            if !own_wins {
                followed = Some(line.trim());
                text.push_str(line);
                text.push('\n');
            }
            continue;
        }
        if line.contains('=') && own_setting(key_of(line)) {
            if let Some(own_line) = mine.get(key_of(line)) {
                text.push_str(own_line);
                text.push('\n');
                seen.push(key_of(line));
            } else if seeded(key_of(line)) {
                // Not set here yet: Chilpa's value is where it starts.
                text.push_str(line);
                text.push('\n');
            }
            continue;
        }
        text.push_str(line);
        text.push('\n');
    }
    match (own_wins, own_line, followed) {
        (true, Some(line), _) => {
            text.push_str(line);
            text.push('\n');
        }
        (_, _, Some(line)) => {
            text.push_str(COPIED);
            text.push_str(line);
            text.push('\n');
        }
        _ => {}
    }
    for (key, line) in &mine {
        if !seen.contains(key) {
            text.push_str(line);
            text.push('\n');
        }
    }
    text.push_str(MOODS_OFF);
    text.push('\n');
    if text != ours {
        // Written through a new file, as Chilpa writes its own, for the user alone.
        write_atomic(own, &text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) struct TempDir(PathBuf);

    impl TempDir {
        pub(super) fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("chiltuipa-overlay-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl std::ops::Deref for TempDir {
        type Target = Path;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn folders_are_linked_and_the_library_is_never_reached_through_a_link() {
        let root = TempDir::new("kinds");
        let (real, own) = (root.join("real/chilpa"), root.join("own/chilpa"));
        std::fs::create_dir_all(real.join("plugins/com.test")).unwrap();
        std::fs::write(real.join("plugins/com.test/credential.sealed"), "secret").unwrap();
        std::fs::write(real.join("library.db"), "db").unwrap();
        std::fs::write(real.join("settings.conf"), "language = en\n").unwrap();
        sync(&real, &own).unwrap();
        assert!(std::fs::symlink_metadata(own.join("plugins")).unwrap().file_type().is_symlink());
        assert!(!own.join("library.db").exists(), "no file of the data is made here");
        // A sign-in saved by writing a new file and renaming it, seen through the link.
        let dir = own.join("plugins/com.test");
        std::fs::write(dir.join("credential.sealed.new"), "renewed").unwrap();
        std::fs::rename(dir.join("credential.sealed.new"), dir.join("credential.sealed")).unwrap();
        assert_eq!(std::fs::read_to_string(real.join("plugins/com.test/credential.sealed")).unwrap(), "renewed");
        assert!(std::fs::symlink_metadata(own.join("plugins")).unwrap().file_type().is_symlink());
        // A second start leaves the links as they are.
        sync(&real, &own).unwrap();
        assert!(std::fs::read_to_string(own.join("settings.conf")).unwrap().contains("language = en"));
    }

    #[test]
    fn a_start_with_no_chilpa_folder_makes_a_config_of_its_own() {
        let root = TempDir::new("none");
        sync(&root.join("real/chilpa"), &root.join("own/chilpa")).unwrap();
        assert!(root.join("own/chilpa").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn comments_stay_the_file_is_private_and_the_profile_folders_are_closed_to_others() {
        use std::os::unix::fs::PermissionsExt;
        let root = TempDir::new("private");
        let (real, own) = (root.join("real/chilpa"), root.join("own/chilpa"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("settings.conf"), "# a note\nlanguage = en\nfuture.key = 1\nui.tabs = [desktop]\n").unwrap();
        sync(&real, &own).unwrap();
        let text = std::fs::read_to_string(own.join("settings.conf")).unwrap();
        assert!(text.contains("# a note") && text.contains("future.key = 1"), "{text}");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&own.join("settings.conf")), 0o600);
        assert_eq!(mode(&own), 0o700);
    }

    #[test]
    fn settings_are_chilpas_except_the_ones_that_are_its_own() {
        let root = TempDir::new("settings");
        let (real, own) = (root.join("real.conf"), root.join("own.conf"));
        std::fs::write(&real, "playback.crossfade = 1\nplayback.volume = 100\nui.tabs = [desktop]\nlibrary.scanPolicies = {\"/m\":\"startup\"}\nlibrary.scanIntent = [\"/m\"]\nplayback.gapless = true\n").unwrap();
        std::fs::write(&own, "ui.tabs = [mine]\nplayback.crossfade = old\nplayback.volume = 7\n").unwrap();
        settings(&real, &own).unwrap();
        let text = std::fs::read_to_string(&own).unwrap();
        assert!(text.contains("playback.crossfade = 1") && text.contains("playback.gapless = true"), "{text}");
        assert!(text.contains("playback.volume = 7") && !text.contains("playback.volume = 100"), "the volume is the program's own (#208): {text}");
        assert!(text.contains("ui.tabs = [mine]") && !text.contains("desktop"), "{text}");
        assert!(text.contains("library.scanPolicies = {\"/m\":\"startup\"}"), "folder schedules are shared with Chilpa: {text}");
        assert!(!text.contains("scanIntent"), "an interrupted scan is not restarted from here: {text}");
        // Chilpa's file is not touched by sync.
        assert!(std::fs::read_to_string(&real).unwrap().contains("ui.tabs = [desktop]"));
    }

    #[test]
    fn moods_is_off_here_whatever_chilpa_and_an_older_copy_say() {
        let root = TempDir::new("moods");
        let (real, own) = (root.join("real.conf"), root.join("own.conf"));
        for (theirs, ours) in [
            ("language = en\n", ""),
            ("moods.on = true\nmoods.speed = fast\nlanguage = en\n", ""),
            ("moods.on = true\n", "moods.on = true\nmoods.promised = true\n"),
            ("", "moods.on = true\n"),
        ] {
            std::fs::write(&real, theirs).unwrap();
            std::fs::write(&own, ours).unwrap();
            // The second start finds its own file and makes the same of it.
            for _ in 0..2 {
                settings(&real, &own).unwrap();
                let text = std::fs::read_to_string(&own).unwrap();
                assert_eq!(text.lines().filter(|l| l.starts_with(MOODS)).collect::<Vec<_>>(), [MOODS_OFF], "{theirs:?} and {ours:?}: {text}");
            }
            assert_eq!(std::fs::read_to_string(&real).unwrap(), theirs, "Chilpa's own file is left alone");
        }
    }

    #[test]
    fn save_scan_policy_updates_chilpas_file_without_losing_other_folders() {
        let root = TempDir::new("scan-policy");
        let dir = root.join(NAME);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.conf");
        std::fs::write(&file, "playback.gapless = true\nlibrary.scanPolicies = {\"/a\":\"weekly\"}\n").unwrap();
        save_scan_policy_in(&root.0, "/b", "24h").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("playback.gapless = true"), "{text}");
        assert!(text.contains("\"/a\":\"weekly\"") && text.contains("\"/b\":\"24h\""), "{text}");
        save_scan_policy_in(&root.0, "/a", "manual").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("\"/a\"") && text.contains("\"/b\":\"24h\""), "{text}");
    }

    #[test]
    fn save_scan_policy_refuses_malformed_json_without_wiping_file() {
        let root = TempDir::new("scan-policy-bad-json");
        let dir = root.join(NAME);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.conf");
        let original = "playback.gapless = true\nlibrary.scanPolicies = {not valid json}\n";
        std::fs::write(&file, original).unwrap();
        let err = save_scan_policy_in(&root.0, "/b", "24h").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    }

    #[test]
    fn save_scan_policy_and_force_line_refuse_non_notfound_io_errors() {
        let root = TempDir::new("scan-policy-io-err");
        let dir = root.join(NAME);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.conf");
        let invalid_utf8 = [0xff, 0xfe, b'\n'];
        std::fs::write(&file, invalid_utf8).unwrap();
        let err = save_scan_policy_in(&root.0, "/b", "24h").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read(&file).unwrap(), invalid_utf8);
        let err = force_line(&file, SCAN_POLICIES, "{}").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read(&file).unwrap(), invalid_utf8);
    }

    #[test]
    fn unique_temp_uses_distinct_names() {
        let file = Path::new("/tmp/settings.conf");
        let a = unique_temp(file);
        let b = unique_temp(file);
        assert_ne!(a, b);
        assert!(a.to_string_lossy().contains(&format!(".{}.", std::process::id())));
        assert!(!a.to_string_lossy().ends_with("conf.new"));
    }

    /// The settings file the program works on after one start, from the text of
    /// Chilpa's file and of its own (None: the file does not exist yet).
    fn start_in(root: &Path, chilpa: &str, own: Option<&str>) -> String {
        let (real, ours) = (root.join("real.conf"), root.join("own.conf"));
        std::fs::write(&real, chilpa).unwrap();
        if let Some(text) = own {
            std::fs::write(&ours, text).unwrap();
        }
        settings(&real, &ours).unwrap();
        assert_eq!(std::fs::read_to_string(&real).unwrap(), chilpa, "Chilpa's file is never written");
        std::fs::read_to_string(&ours).unwrap()
    }

    fn start_with(name: &str, chilpa: &str, own: Option<&str>) -> String {
        let root = TempDir::new(name);
        start_in(&root, chilpa, own)
    }

    fn sections_in(text: &str) -> Vec<&str> {
        text.lines().filter(|l| l.starts_with("ui.home.sections")).collect()
    }

    #[test]
    fn the_home_sections_are_chilpas_choice_unless_the_own_file_sets_them() {
        let desktop = "ui.home.sections = [{\"id\":\"mostPlayed\"}]\nui.tabs = [desktop]\n";
        let mine = "ui.home.sections = [{\"id\":\"recentlyAdded\"}]\nui.tabs = [mine]\n";
        // Chilpa's settings only: the choice comes over; the other ui. keys stay the program's own.
        let text = start_with("sections-chilpa", desktop, None);
        assert_eq!(sections_in(&text), ["ui.home.sections = [{\"id\":\"mostPlayed\"}]"], "{text}");
        assert!(!text.contains("ui.tabs"), "{text}");
        // The program's own file only: it stays.
        let text = start_with("sections-own", "playback.volume = 1\n", Some(mine));
        assert_eq!(sections_in(&text), ["ui.home.sections = [{\"id\":\"recentlyAdded\"}]"], "{text}");
        // Both: the own value wins, also on the next starts.
        let root = TempDir::new("sections-both");
        let text = start_in(&root, desktop, Some(mine));
        assert_eq!(sections_in(&text), ["ui.home.sections = [{\"id\":\"recentlyAdded\"}]"], "{text}");
        settings(&root.join("real.conf"), &root.join("own.conf")).unwrap();
        assert_eq!(sections_in(&std::fs::read_to_string(root.join("own.conf")).unwrap()), ["ui.home.sections = [{\"id\":\"recentlyAdded\"}]"]);
        // Neither: no line, the page uses its default.
        let text = start_with("sections-neither", "playback.volume = 1\n", None);
        assert!(sections_in(&text).is_empty(), "{text}");
    }

    #[test]
    fn a_copied_choice_follows_chilpa_when_the_desktop_changes_it_and_goes_when_the_desktop_drops_it() {
        let root = TempDir::new("sections-follow");
        let (real, own) = (root.join("real.conf"), root.join("own.conf"));
        for (chilpa, expected) in [
            ("ui.home.sections = [1]\n", vec!["ui.home.sections = [1]"]),
            ("ui.home.sections = [1]\n", vec!["ui.home.sections = [1]"]),
            ("ui.home.sections = [2]\n", vec!["ui.home.sections = [2]"]),
            ("playback.volume = 1\n", vec![]),
        ] {
            std::fs::write(&real, chilpa).unwrap();
            settings(&real, &own).unwrap();
            assert_eq!(sections_in(&std::fs::read_to_string(&own).unwrap()), expected);
        }
    }
}

/// The schema of Chilpa that this program is built for (the pin).
pub const SCHEMA_WE_NEED: u32 = 76;

/// The schema number stored in a library file, read without opening it with
/// SQLite (so nothing is migrated): the header of the file, then the write
/// log beside it, whose last committed copy of the first page is the newer one.
pub fn stored_schema(library: &Path) -> Option<u32> {
    use std::io::Read;
    let library = &std::fs::canonicalize(library).ok()?;
    let mut head = [0u8; 100];
    std::fs::File::open(library).ok()?.read_exact(&mut head).ok()?;
    if &head[..15] != b"SQLite format 3" {
        return None;
    }
    let version_of = |page: &[u8]| u32::from_be_bytes([page[60], page[61], page[62], page[63]]);
    let mut found = version_of(&head);
    // SQLite allows 512 to 65536, a power of two; 1 means 65536. Anything else is no library.
    let page_size = match u16::from_be_bytes([head[16], head[17]]) {
        1 => 65_536usize,
        n if (512..=32_768).contains(&n) && n.is_power_of_two() => usize::from(n),
        _ => return None,
    };
    let mut wal = String::from(library.to_string_lossy());
    wal.push_str("-wal");
    let log = match std::fs::read(&wal) {
        Ok(log) => Some(log),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    if let Some(log) = log {
        let be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        if log.len() >= 32 && matches!(be(&log[..4]), 0x377f_0682 | 0x377f_0683) {
            let salts = (be(&log[16..20]), be(&log[20..24]));
            let (mut at, mut pending) = (32usize, None);
            while at + 24 + page_size <= log.len() {
                let frame = &log[at..at + 24];
                if (be(&frame[8..12]), be(&frame[12..16])) != salts {
                    break;
                }
                if be(&frame[..4]) == 1 {
                    pending = Some(version_of(&log[at + 24..at + 24 + page_size]));
                }
                if be(&frame[4..8]) != 0 {
                    // A commit: what came before it holds.
                    if let Some(v) = pending.take() {
                        found = v;
                    }
                }
                at += 24 + page_size;
            }
        }
    }
    Some(found)
}

/// Chilpa's library file, when one exists in the data folder already.
pub fn existing_library() -> Option<PathBuf> {
    let file = base("XDG_DATA_HOME", platform::data_base).ok()?.join(NAME).join("library.db");
    file.is_file().then_some(file)
}

/// What to do with the library of Chilpa that exists, before anything opens it.
#[derive(Debug, PartialEq, Eq)]
pub enum Gate {
    Go,
    /// Older than the program needs: it is not upgraded unless asked.
    TooOld(u32),
    /// Newer than the program knows: never written.
    TooNew(u32),
    /// The file is there but its schema cannot be read: nothing is opened.
    Unreadable,
}

pub fn gate(file: &Path) -> Gate {
    match stored_schema(file) {
        None => Gate::Unreadable,
        Some(v) if v > SCHEMA_WE_NEED => Gate::TooNew(v),
        Some(0) => Gate::Go,
        Some(v) if v < SCHEMA_WE_NEED => Gate::TooOld(v),
        Some(_) => Gate::Go,
    }
}

/// Looks at Chilpa's library before anything opens it. `Err` is the text to print before leaving with
/// code 1; `Ok(true)` means the library was older and the user typed yes to upgrade it (only when
/// `upgrade` is set: without it an older library is an `Err`, and nothing is asked).
pub fn check_library(upgrade: bool) -> Result<bool, String> {
    let Some(file) = existing_library() else { return Ok(false) };
    match gate(&file) {
        Gate::Go => Ok(false),
        Gate::Unreadable => Err(format!("chiltuipa: Chilpa's library {} cannot be read (empty, cut short or not a library). Nothing was changed. Start Chilpa once, or restore the library from a backup.", file.display())),
        Gate::TooNew(have) => Err(format!("chiltuipa: Chilpa's library is from a newer Chilpa (library version {have}; this chiltuipa understands up to {SCHEMA_WE_NEED}). Nothing was changed.\nUpdate chiltuipa to the newest version (your package manager, or the Flatpak), then start it again.")),
        Gate::TooOld(have) if !upgrade => Err(format!("chiltuipa: Chilpa's library is from an older Chilpa (library version {have}; this chiltuipa needs {SCHEMA_WE_NEED}). Nothing was changed.\nTo go on, do one of these:\n  1. Start the desktop Chilpa 0.1.7 or newer once: it updates the library itself.\n  2. Run: chiltuipa --upgrade-library\n     It asks first, keeps a copy of the library beside it (library.db.before-upgrade) and ends with \"Start chiltuipa again.\"\nAfterwards an older desktop Chilpa (before 0.1.7) refuses the library and says to update it: it does not write to it.")),
        Gate::TooOld(_) if chilpa_running() => Err("chiltuipa: Chilpa is running. Close it before the library is upgraded; nothing was changed.".into()),
        Gate::TooOld(have) => {
            println!("Chilpa's library is version {have}. chiltuipa will upgrade it to {SCHEMA_WE_NEED}.\nA copy of the library from before is kept at {}.\nA desktop Chilpa older than 0.1.7 will refuse the upgraded library and ask you to update it; to go back to it, put the copy back in place of library.db (with Chilpa closed).\nType yes to go on:", before_upgrade(&file).display());
            let mut answer = String::new();
            let _ = std::io::stdin().read_line(&mut answer);
            if answer.trim() == "yes" { Ok(true) } else { Err("Nothing was changed.".into()) }
        }
    }
}

/// Where Chilpa's own upgrade keeps the copy of a library (`library.db.before-upgrade`, beside it).
pub fn before_upgrade(library: &std::path::Path) -> std::path::PathBuf {
    let mut name = library.file_name().unwrap_or_default().to_os_string();
    name.push(".before-upgrade");
    library.with_file_name(name)
}

/// Whether a desktop Chilpa of this user is running here (by the name of its
/// process). One in another sandbox is not seen.
pub fn chilpa_running() -> bool {
    // Unknown counts as running: this is asked before the library is upgraded.
    platform::programs().is_none_or(|names| names.iter().any(|name| crate::library_user::is_chilpa(name)))
}

#[cfg(test)]
mod schema_tests {
    use super::*;

    fn library_with(version: u32) -> Vec<u8> {
        let mut page = vec![0u8; 4096];
        page[..16].copy_from_slice(b"SQLite format 3\0");
        page[16..18].copy_from_slice(&4096u16.to_be_bytes());
        page[60..64].copy_from_slice(&version.to_be_bytes());
        page
    }

    fn log_with(version: u32, commit: bool) -> Vec<u8> {
        let mut log = vec![0u8; 32];
        log[..4].copy_from_slice(&0x377f_0682u32.to_be_bytes());
        log[16..24].copy_from_slice(&[0, 0, 0, 7, 0, 0, 0, 9]);
        let mut frame = vec![0u8; 24];
        frame[..4].copy_from_slice(&1u32.to_be_bytes());
        frame[4..8].copy_from_slice(&u32::from(commit).to_be_bytes());
        frame[8..16].copy_from_slice(&[0, 0, 0, 7, 0, 0, 0, 9]);
        log.extend(frame);
        log.extend(library_with(version));
        log
    }


    #[test]
    fn the_gate_stops_older_newer_and_unreadable_libraries_and_lets_the_right_one_through() {
        let dir = super::tests::TempDir::new("gate");
        let file = dir.join("library.db");
        for (version, expected) in [(57, Gate::TooOld(57)), (60, Gate::TooOld(60)), (SCHEMA_WE_NEED - 1, Gate::TooOld(SCHEMA_WE_NEED - 1)), (SCHEMA_WE_NEED + 1, Gate::TooNew(SCHEMA_WE_NEED + 1)), (SCHEMA_WE_NEED, Gate::Go)] {
            std::fs::write(&file, library_with(version)).unwrap();
            assert_eq!(gate(&file), expected);
        }
        std::fs::write(&file, b"").unwrap();
        assert_eq!(gate(&file), Gate::Unreadable, "an empty file fails closed");
        std::fs::write(&file, &library_with(SCHEMA_WE_NEED)[..50]).unwrap();
        assert_eq!(gate(&file), Gate::Unreadable, "a cut file fails closed");
    }

    #[test]
    fn a_library_of_version_zero_is_new_not_old_and_a_refusal_changes_no_byte() {
        let dir = super::tests::TempDir::new("gate0");
        let file = dir.join("library.db");
        std::fs::write(&file, library_with(0)).unwrap();
        assert_eq!(gate(&file), Gate::Go);
        std::fs::write(&file, library_with(SCHEMA_WE_NEED + 1)).unwrap();
        std::fs::write(dir.join("library.db-wal"), log_with(SCHEMA_WE_NEED + 1, true)).unwrap();
        std::fs::write(dir.join("library.db-shm"), vec![7u8; 32768]).unwrap();
        let before: Vec<Vec<u8>> = ["library.db", "library.db-wal", "library.db-shm"].iter().map(|n| std::fs::read(dir.join(n)).unwrap()).collect();
        assert_eq!(gate(&file), Gate::TooNew(SCHEMA_WE_NEED + 1));
        let after: Vec<Vec<u8>> = ["library.db", "library.db-wal", "library.db-shm"].iter().map(|n| std::fs::read(dir.join(n)).unwrap()).collect();
        assert_eq!(before, after);
    }

    #[test]
    fn settings_the_program_saves_itself_survive_the_next_start() {
        let root = super::tests::TempDir::new("seeded");
        let (real, own) = (root.join("real.conf"), root.join("own.conf"));
        std::fs::write(&real, "output = default\nlanguage = en\nalbum_sort = title\nqueue.infinite = false\nui.lyrics.follow = false\n").unwrap();
        settings(&real, &own).unwrap();
        let first = std::fs::read_to_string(&own).unwrap();
        assert!(first.contains("output = default"), "starts as Chilpa's value");
        assert!(first.contains("ui.lyrics.follow = false"), "lyrics follow seeds from Chilpa: {first}");
        std::fs::write(&own, "output = alsa:hw1\nlanguage = de\nalbum_sort = title\nqueue.infinite = true\nui.lyrics.follow = true\n").unwrap();
        settings(&real, &own).unwrap();
        let text = std::fs::read_to_string(&own).unwrap();
        assert!(text.contains("output = alsa:hw1") && text.contains("language = de") && text.contains("queue.infinite = true") && text.contains("ui.lyrics.follow = true"), "{text}");
    }

    #[test]
    fn the_number_is_read_from_the_file_and_from_a_committed_log_but_not_from_a_cut_one() {
        let dir = super::tests::TempDir::new("schema");
        let file = dir.join("library.db");
        std::fs::write(&file, library_with(57)).unwrap();
        assert_eq!(stored_schema(&file), Some(57));
        std::fs::write(dir.join("library.db-wal"), log_with(60, true)).unwrap();
        assert_eq!(stored_schema(&file), Some(60));
        std::fs::write(dir.join("library.db-wal"), log_with(60, false)).unwrap();
        assert_eq!(stored_schema(&file), Some(57), "a migration that was cut short does not count");
        std::fs::write(&file, b"not a library").unwrap();
        assert_eq!(stored_schema(&file), None);
    }

    #[test]
    fn a_page_size_that_sqlite_does_not_allow_is_unreadable_and_never_a_panic() {
        let dir = super::tests::TempDir::new("schema-pagesize");
        let file = dir.join("library.db");
        for size in [0u16, 2, 63, 100, 511, 1000, 4097] {
            let mut head = library_with(57);
            head[16..18].copy_from_slice(&size.to_be_bytes());
            std::fs::write(&file, &head).unwrap();
            std::fs::write(dir.join("library.db-wal"), log_with(60, true)).unwrap();
            assert_eq!(stored_schema(&file), None, "page size {size}");
            let _ = std::fs::remove_file(dir.join("library.db-wal"));
            assert_eq!(stored_schema(&file), None, "page size {size} without a log");
        }
        // 512 and 65536 (written as 1) are the edges that SQLite allows.
        let mut head = library_with(57);
        head[16..18].copy_from_slice(&512u16.to_be_bytes());
        std::fs::write(&file, &head).unwrap();
        assert_eq!(stored_schema(&file), Some(57));
        head[16..18].copy_from_slice(&1u16.to_be_bytes());
        std::fs::write(&file, &head).unwrap();
        assert_eq!(stored_schema(&file), Some(57));
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    #[test]
    fn a_second_holder_is_refused_and_a_killed_holder_lets_go_without_any_session_bus() {
        // The child holds the lock and waits; it is this same test program.
        if let Some(root) = std::env::var_os("CHILTUIPA_HOLD_LOCK") {
            let _lock = lock_at(Path::new(&root)).unwrap();
            println!("held");
            std::thread::sleep(std::time::Duration::from_secs(60));
            return;
        }
        let root = std::env::temp_dir().join(format!("chiltuipa-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "overlay::lock_tests::a_second_holder_is_refused_and_a_killed_holder_lets_go_without_any_session_bus", "--nocapture"])
            .env("CHILTUIPA_HOLD_LOCK", &root)
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        loop {
            line.clear();
            std::io::BufRead::read_line(&mut out, &mut line).unwrap();
            assert!(!line.is_empty(), "the holder ended before it held the lock");
            if line.trim() == "held" {
                break;
            }
        }
        let refused = lock_at(&root).unwrap_err();
        let pid = child.id();
        let end = if cfg!(windows) { format!("taskkill /PID {pid}") } else { format!("kill {pid}") };
        assert!(refused.contains("already running"), "{refused}");
        assert!(refused.contains(&format!("process {pid}")), "must name the holder process: {refused}");
        assert!(refused.contains(&end), "must offer a way out: {refused}");
        assert!(!refused.contains("Chilpa") && !refused.to_lowercase().contains("window"), "{refused}");
        assert!(lock_at(&root).is_err(), "a second holder got the lock");
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(lock_at(&root).is_ok(), "a killed holder kept the lock");
        assert_eq!(read_holder_pid(&holder_file(&root)), Some(std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn already_running_without_pid_keeps_base_sentence_and_with_pid_offers_way_out() {
        assert_eq!(already_running_for(None), "Chiltuipa is already running in another terminal. Close it there with :qa.");
        let msg = already_running_for(Some(4242));
        assert!(msg.contains("already running") && msg.contains("process 4242"), "{msg}");
        assert!(msg.contains(if cfg!(windows) { "taskkill /PID 4242" } else { "kill 4242" }), "{msg}");
        assert!(is_already_running(&already_running()));
        assert!(is_already_running(&msg));
    }
}
