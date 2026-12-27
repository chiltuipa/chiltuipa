//! The log on Windows is the user's own: a link planted in its place, a file or folder that others
//! can use, or a relative place must not decide where Chilpa's messages are written or who can read
//! them. The same calls as `tests/log.rs` makes on Linux; run by the platforms workflow.
#![cfg(windows)]

use chiltuipa::log::open;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{GetSecurityDescriptorControl, ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED};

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

/// How many entries the access list of a file or folder has, and whether it is cut off from what
/// its folder would hand down.
fn access_list(path: &Path) -> (u16, bool) {
    // READ_CONTROL, and FILE_FLAG_BACKUP_SEMANTICS to open a folder.
    let file = OpenOptions::new().read(true).access_mode(0x0002_0000).custom_flags(0x0200_0000).open(path).unwrap();
    let (mut acl, mut descriptor): (*mut ACL, PSECURITY_DESCRIPTOR) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the handle is open; the answers point into the descriptor, which lives until the end.
    let (entries, control) = unsafe {
        let code = GetSecurityInfo(file.as_raw_handle() as HANDLE, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), &mut acl, std::ptr::null_mut(), &mut descriptor);
        assert_eq!(code, 0, "GetSecurityInfo");
        let (mut control, mut revision) = (0u16, 0u32);
        assert_ne!(GetSecurityDescriptorControl(descriptor, &mut control, &mut revision), 0);
        ((*acl).AceCount, control)
    };
    (entries, control & SE_DACL_PROTECTED != 0)
}

#[test]
fn the_log_is_made_in_a_folder_and_a_file_only_the_user_can_use() {
    let root = Scratch::new();
    let log = root.path("state").join("chiltuipa").join("chiltuipa.log");
    let mut file = open(&log, true).unwrap();
    std::io::Write::write_all(&mut file, b"one\n").unwrap();
    drop(file);
    // The second start appends.
    std::io::Write::write_all(&mut open(&log, true).unwrap(), b"two\n").unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "one\ntwo\n");
    assert_eq!(access_list(&log), (1, true), "the file");
    assert_eq!(access_list(log.parent().unwrap()), (1, true), "its folder");
}

#[test]
fn a_file_or_folder_that_others_can_use_is_tightened() {
    let root = Scratch::new();
    let folder = root.path("made-by-hand");
    std::fs::create_dir_all(&folder).unwrap();
    let log = folder.join("chiltuipa.log");
    std::fs::write(&log, "old\n").unwrap();
    // What a folder of the profile hands down is not "only the user".
    assert_ne!(access_list(&log), (1, true));
    drop(open(&log, true).unwrap());
    assert_eq!(access_list(&log), (1, true), "the file");
    assert_eq!(access_list(&folder), (1, true), "its folder");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "old\n");
    // `--log FILE`: the file is tightened, the folder is the user's choice.
    let other = root.path("chosen");
    std::fs::create_dir_all(&other).unwrap();
    let chosen = other.join("a.log");
    std::fs::write(&chosen, "").unwrap();
    drop(open(&chosen, false).unwrap());
    assert_eq!(access_list(&chosen), (1, true));
    assert_ne!(access_list(&other), (1, true));
}

#[test]
fn a_relative_place_is_refused_for_the_default_log() {
    let name = format!("chiltuipa-relative-{}", std::process::id());
    let opened = open(&Path::new(&name).join("chiltuipa.log"), true);
    let made = Path::new(&name).exists();
    let _ = std::fs::remove_dir_all(&name);
    let why = opened.unwrap_err();
    assert_eq!(why.kind(), std::io::ErrorKind::InvalidInput, "{why}");
    assert!(!made, "a folder was made under the current folder");
}

#[test]
fn a_junction_in_place_of_the_folder_is_refused() {
    let root = Scratch::new();
    std::fs::create_dir_all(root.path("elsewhere")).unwrap();
    junction::create(root.path("elsewhere"), root.path("chiltuipa")).unwrap();
    let why = open(&root.path("chiltuipa").join("chiltuipa.log"), true).unwrap_err();
    assert!(why.to_string().contains("link"), "{why}");
    assert!(!root.path("elsewhere").join("chiltuipa.log").exists(), "the message went through the link");
}

#[test]
fn a_junction_or_a_symbolic_link_in_place_of_the_file_is_refused() {
    let root = Scratch::new();
    std::fs::create_dir_all(root.path("elsewhere")).unwrap();
    junction::create(root.path("elsewhere"), root.path("a.log")).unwrap();
    assert!(open(&root.path("a.log"), false).is_err());
    assert!(open(&root.path("a.log"), true).is_err());
    // A file link needs a right the runner may not have; when it can be made it must be refused.
    std::fs::write(root.path("target.log"), "kept\n").unwrap();
    if std::os::windows::fs::symlink_file(root.path("target.log"), root.path("b.log")).is_ok() {
        for own_folder in [false, true] {
            assert!(open(&root.path("b.log"), own_folder).is_err());
        }
        assert_eq!(std::fs::read_to_string(root.path("target.log")).unwrap(), "kept\n");
    }
}

#[test]
fn a_device_is_refused() {
    let why = open(Path::new(r"\\.\NUL"), false).unwrap_err();
    assert!(why.to_string().contains("regular"), "{why}");
}
