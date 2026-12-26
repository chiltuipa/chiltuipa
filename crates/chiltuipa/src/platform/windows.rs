//! The parts only Windows has.

use std::os::windows::io::IntoRawHandle;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use windows_sys::core::BOOL;
use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, SetStdHandle, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, STD_ERROR_HANDLE};

/// Sends the error output to the log, which is appended to. The standard library asks for the handle at
/// every write, so what this program and the facade say goes there from now on.
pub fn stderr_to(path: &Path) -> std::io::Result<()> {
    if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder)?;
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    // SAFETY: the handle is open and stays so: nothing closes it before the process ends.
    if unsafe { SetStdHandle(STD_ERROR_HANDLE, file.into_raw_handle()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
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
                std::thread::sleep(std::time::Duration::from_secs(10));
            }
            _ => return 0,
        }
        1
    }
    let _ = LEAVE.set(flag);
    // SAFETY: the handler lives as long as the program and touches only an atomic flag.
    unsafe { SetConsoleCtrlHandler(Some(asked), 1) };
}
