//! The parts only Windows has.

use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use windows_sys::core::{BOOL, PWSTR};
use windows_sys::Win32::Foundation::{LocalFree, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetSecurityDescriptorDacl, GetTokenInformation, TokenOwner, TokenUser, ACL, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_INFORMATION_CLASS, TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, GetFileType, CREATE_NEW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK, FILE_WRITE_DATA, READ_CONTROL, SECURITY_IDENTIFICATION, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, SetStdHandle, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, STD_ERROR_HANDLE};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Sends the error output to the log, as `log::open` gave it. The standard library asks for the handle at
/// every write, so what this program and the facade say goes there from now on.
pub fn stderr_to(log: File) -> Result<()> {
    // SAFETY: the handle is open and stays so: nothing closes it before the process ends.
    if unsafe { SetStdHandle(STD_ERROR_HANDLE, log.into_raw_handle()) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

/// `log::open` on Windows. The file must be a regular file of this user: a link (any reparse point),
/// a pipe, a device or a file of somebody else is refused. Its access list is set to this user alone.
///
/// With `own_folder` (the default place) the last folder is checked the same way and made private,
/// and it is held open while the file is opened, so no link can be put in its place meanwhile. Without
/// it (`--log FILE`) only the file is checked; the folders on the way are the user's choice.
pub fn open_log(path: &Path, own_folder: bool) -> Result<File> {
    crate::log::absolute_if_own(path, own_folder)?;
    let me = Me::ask()?;
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    let _held = match (own_folder, folder) {
        (true, Some(folder)) => {
            if let Some(above) = folder.parent() {
                std::fs::create_dir_all(above)?;
            }
            me.make(folder, true)?;
            Some(me.private(folder, true)?)
        }
        _ => {
            if let Some(folder) = folder {
                std::fs::create_dir_all(folder)?;
            }
            None
        }
    };
    // What is there is looked at first, with no more access than that takes: a device or a pipe
    // may not give the rest, and must be refused for what it is.
    match at(path, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE) {
        Ok(there) => plain(&there, false)?,
        Err(why) if why.kind() == ErrorKind::NotFound => me.make(path, false)?,
        Err(why) => return Err(why),
    }
    me.private(path, false)
}

/// The file or folder at `path` itself, never what a link there points to. Without `FILE_APPEND_DATA`
/// in `access` nothing is written through it.
fn at(path: &Path, access: u32, share: u32) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).access_mode(access).share_mode(share).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
    // A pipe's other end must not act as this user.
    options.security_qos_flags(SECURITY_IDENTIFICATION);
    options.open(path)
}

/// A file (or, with `folder`, a folder) on a disk that is not a link.
fn plain(file: &File, folder: bool) -> Result<()> {
    let refused = |why: &str| Err(Error::new(ErrorKind::PermissionDenied, why.to_string()));
    // SAFETY: the handle is open.
    if unsafe { GetFileType(file.as_raw_handle() as HANDLE) } != FILE_TYPE_DISK {
        return refused("it is not a regular file");
    }
    let attributes = file.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return refused(if folder { "its folder is a link" } else { "it is a link" });
    }
    if (attributes & FILE_ATTRIBUTE_DIRECTORY != 0) != folder {
        return refused(if folder { "its folder is not a folder" } else { "it is not a regular file" });
    }
    Ok(())
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// Memory the system made with `LocalAlloc`, freed when it goes.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer is what the system gave, or null, and is freed once.
        unsafe { LocalFree(self.0) };
    }
}

/// Who this process is: the user, and the owner it gives to what it makes (for an elevated
/// administrator that is the group of administrators). Each in the buffer the system filled.
struct Me {
    user: Vec<u64>,
    owner: Vec<u64>,
}

impl Me {
    fn ask() -> Result<Me> {
        let mut token: HANDLE = null_mut();
        // SAFETY: `token` receives a handle, which is owned and closed below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: the call succeeded and nothing else owns the handle.
        let token = unsafe { OwnedHandle::from_raw_handle(token as _) };
        let asked = |what: TOKEN_INFORMATION_CLASS| {
            // A SID is at most 68 bytes, after a pointer and at most a word of attributes.
            let mut buffer = vec![0u64; 32];
            let mut used = 0u32;
            // SAFETY: the buffer is as long as said and aligned for the structures.
            if unsafe { GetTokenInformation(token.as_raw_handle() as HANDLE, what, buffer.as_mut_ptr().cast(), 256, &mut used) } == 0 {
                return Err(Error::last_os_error());
            }
            Ok(buffer)
        };
        Ok(Me { user: asked(TokenUser)?, owner: asked(TokenOwner)? })
    }

    fn user(&self) -> PSID {
        // SAFETY: the system filled the buffer with a TOKEN_USER, whose SID points into it.
        unsafe { (*self.user.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn owner(&self) -> PSID {
        // SAFETY: the system filled the buffer with a TOKEN_OWNER, whose SID points into it.
        unsafe { (*self.owner.as_ptr().cast::<TOKEN_OWNER>()).Owner }
    }

    /// A security descriptor that gives the user everything and nobody else anything, cut off from
    /// what the folder above hands down. What is made in such a folder gets the same.
    fn only_me(&self, folder: bool) -> Result<Local> {
        let mut text: PWSTR = null_mut();
        // SAFETY: the SID is valid; `text` receives a string that is freed by `Local`.
        if unsafe { ConvertSidToStringSidW(self.user(), &mut text) } == 0 {
            return Err(Error::last_os_error());
        }
        let _text = Local(text.cast());
        // SAFETY: the string ends in NUL.
        let sid = unsafe {
            let length = (0..).take_while(|&n| *text.add(n) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
        };
        let inherit = if folder { "OICI" } else { "" };
        let sddl = wide(format!("O:{sid}D:P(A;{inherit};FA;;;{sid})").as_ref());
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the string ends in NUL; `descriptor` is freed by `Local`.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) } == 0 {
            return Err(Error::last_os_error());
        }
        Ok(Local(descriptor))
    }

    /// Makes the file or folder, private from its first moment. One that is there already is left
    /// for `private` to judge.
    fn make(&self, path: &Path, folder: bool) -> Result<()> {
        let descriptor = self.only_me(folder)?;
        let attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor.0, bInheritHandle: 0 };
        let name = wide(path.as_os_str());
        // SAFETY: the name ends in NUL; the attributes and their descriptor live over the call.
        let made = unsafe {
            if folder {
                CreateDirectoryW(name.as_ptr(), &attributes) != 0
            } else {
                let handle = CreateFileW(name.as_ptr(), FILE_GENERIC_WRITE, 0, &attributes, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, null_mut());
                if handle != INVALID_HANDLE_VALUE {
                    drop(OwnedHandle::from_raw_handle(handle as _));
                }
                handle != INVALID_HANDLE_VALUE
            }
        };
        if made {
            return Ok(());
        }
        let why = Error::last_os_error();
        match why.raw_os_error().map(|code| code as u32) {
            Some(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) => Ok(()),
            _ => Err(why),
        }
    }

    /// Opens what is at `path`, refuses what is not this user's own, and closes it to everybody else.
    /// The file is opened for appending; the folder so that it cannot be renamed or removed.
    fn private(&self, path: &Path, folder: bool) -> Result<File> {
        let (access, share) = if folder {
            (FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE)
        } else {
            ((FILE_GENERIC_WRITE & !FILE_WRITE_DATA) | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        };
        let access = access | READ_CONTROL | WRITE_DAC;
        let mut file = at(path, access, share)?;
        let mine = self.judge(&file, folder)?;
        if !mine {
            // Made by this user as an administrator: it becomes the user's own.
            file = at(path, access | WRITE_OWNER, share)?;
            self.judge(&file, folder)?;
        }
        let descriptor = self.only_me(folder)?;
        let (mut present, mut defaulted, mut acl): (BOOL, BOOL, *mut ACL) = (0, 0, null_mut());
        // SAFETY: the descriptor is valid; `acl` points into it.
        if unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) } == 0 {
            return Err(Error::last_os_error());
        }
        let mut what = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        if !mine {
            what |= OWNER_SECURITY_INFORMATION;
        }
        let owner = if mine { null_mut() } else { self.user() };
        // SAFETY: the handle is open with the rights asked for; the SID and the list live over the call.
        let code = unsafe { SetSecurityInfo(file.as_raw_handle() as HANDLE, SE_FILE_OBJECT, what, owner, null_mut(), acl, null()) };
        if code != 0 {
            return Err(Error::from_raw_os_error(code as i32));
        }
        Ok(file)
    }

    /// Refuses what is not a plain file (folder) of this user. Says whether the owner is the user
    /// already, and not the owner this process gives to what it makes.
    fn judge(&self, file: &File, folder: bool) -> Result<bool> {
        plain(file, folder)?;
        let mut owner: PSID = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the handle is open; `owner` points into the descriptor, which `Local` frees.
        let code = unsafe {
            GetSecurityInfo(file.as_raw_handle() as HANDLE, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut descriptor)
        };
        if code != 0 {
            return Err(Error::from_raw_os_error(code as i32));
        }
        let _descriptor = Local(descriptor);
        // SAFETY: both SIDs are valid while the descriptor and `self` live.
        let is = |other: PSID| !owner.is_null() && unsafe { EqualSid(owner, other) } != 0;
        if is(self.user()) {
            Ok(true)
        } else if is(self.owner()) {
            Ok(false)
        } else {
            let what = if folder { "its folder belongs to somebody else" } else { "it is a file of somebody else" };
            Err(Error::new(ErrorKind::PermissionDenied, what))
        }
    }
}

static LEAVE: OnceLock<&'static AtomicBool> = OnceLock::new();

/// Sets the flag when the window is closed or the user logs off. Windows ends the process as soon as
/// the handler returns, so the handler waits while the program leaves in order (Windows gives it five
/// seconds). Ctrl+C is a key here, as the terminal is read raw.
pub fn leave_on_close(flag: &'static AtomicBool) {
    unsafe extern "system" fn asked(event: u32) -> BOOL {
        let Some(flag) = LEAVE.get() else { return 0 };
        match event {
            CTRL_BREAK_EVENT => flag.store(true, Ordering::Relaxed),
            CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT => {
                flag.store(true, Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
            _ => return 0,
        }
        1
    }
    let _ = LEAVE.set(flag);
    // SAFETY: the handler lives as long as the program and touches only an atomic flag.
    unsafe { SetConsoleCtrlHandler(Some(asked), 1) };
}
