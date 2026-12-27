//! Windows: the player without a console, the end of the session, and the sign in the
//! taskbar's corner.
//!
//! The player is started with no console (`DETACHED_PROCESS`). A hidden window receives
//! `WM_QUERYENDSESSION` / `WM_ENDSESSION` from the start, and the tray messages while music
//! plays without a window. Pause and End are menu items with names a screen reader can read.
//! Sleep is not an end. The last window leaving starts the quiet period, as on Linux.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

static WATCHING: AtomicBool = AtomicBool::new(false);
static TRAY: AtomicBool = AtomicBool::new(false);
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);

const WM_TRAY: u32 = 0x8001;
const WM_QUERYENDSESSION: u32 = 0x0011;
const WM_ENDSESSION: u32 = 0x0016;
const WM_COMMAND: u32 = 0x0111;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_LBUTTONUP: u32 = 0x0202;
const ID_PAUSE: usize = 1;
const ID_END: usize = 2;
const NIM_ADD: u32 = 0;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const MF_STRING: u32 = 0;

/// Calls `ended` when the session is over. Safe to call more than once.
pub fn watch_session(ended: impl Fn() + Send + 'static) {
    if WATCHING.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::Builder::new()
        .name("player-session".into())
        .spawn(move || {
            if !unsafe { install_ctrl() } {
                ended();
                return;
            }
            unsafe { session_window() };
        })
        .ok();
}

/// A message-only window that hears the end of the session even before the tray is shown.
/// A detached player has no console, so the control handler alone is not enough.
unsafe fn session_window() {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, TranslateMessage, CS_HREDRAW,
        CS_VREDRAW, CW_USEDEFAULT, HMENU, HWND_MESSAGE, MSG, WNDCLASSW, WS_OVERLAPPED,
    };

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match msg {
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION if w != 0 => {
                crate::player::process::request_stop();
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }

    let class = wide("ChiltuipaSession");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: std::ptr::null_mut(),
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class.as_ptr(),
    };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        wide("Chiltuipa").as_ptr(),
        WS_OVERLAPPED,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        0,
        0,
        HWND_MESSAGE,
        0 as HMENU,
        std::ptr::null_mut(),
        std::ptr::null(),
    );
    if hwnd.is_null() {
        return;
    }
    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

unsafe fn install_ctrl() -> bool {
    unsafe extern "system" fn handler(kind: u32) -> i32 {
        // CTRL_CLOSE 2, CTRL_LOGOFF 5, CTRL_SHUTDOWN 6. Sleep is not among them.
        if matches!(kind, 2 | 5 | 6) {
            crate::player::process::request_stop();
            1
        } else {
            0
        }
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    SetConsoleCtrlHandler(Some(handler), 1) != 0
}

/// The tray sign: shown while the player has no window. Pause and End are named.
pub fn show_tray() {
    if TRAY.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::Builder::new()
        .name("player-tray".into())
        .spawn(|| unsafe { tray_loop() })
        .ok();
}

pub fn hide_tray() {
    TRAY.store(false, Ordering::Relaxed);
    let hwnd = TRAY_HWND.swap(0, Ordering::Relaxed);
    if hwnd != 0 {
        // Wake the tray thread: GetMessage waits until a message arrives.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd as _, 0x0010, 0, 0);
        }
    }
}

unsafe fn tray_loop() {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NOTIFYICONDATAW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW, GetMessageW, InsertMenuW,
        LoadIconW, PostQuitMessage, RegisterClassW, TrackPopupMenu, TranslateMessage, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT,
        HMENU, HWND_MESSAGE, IDI_APPLICATION, MSG, WM_DESTROY, WNDCLASSW, WS_OVERLAPPED,
    };

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match msg {
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION if w != 0 => {
                crate::player::process::request_stop();
                0
            }
            WM_TRAY if l as u32 == WM_RBUTTONUP || l as u32 == WM_LBUTTONUP => {
                popup(hwnd);
                0
            }
            WM_COMMAND => {
                match w & 0xffff {
                    ID_PAUSE => crate::player::ask::toggle(),
                    ID_END => crate::player::ask::stop(),
                    _ => {}
                }
                0
            }
            0x0010 | WM_DESTROY => {
                // WM_CLOSE from hide_tray, or the window going away.
                if msg == 0x0010 {
                    windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                }
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }

    let class = wide("ChiltuipaTray");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: std::ptr::null_mut(),
        hIcon: LoadIconW(std::ptr::null_mut(), IDI_APPLICATION),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class.as_ptr(),
    };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(0, class.as_ptr(), wide("Chiltuipa").as_ptr(), WS_OVERLAPPED, CW_USEDEFAULT, CW_USEDEFAULT, 0, 0, HWND_MESSAGE, 0 as HMENU, std::ptr::null_mut(), std::ptr::null());
    if hwnd.is_null() {
        TRAY.store(false, Ordering::Relaxed);
        return;
    }
    TRAY_HWND.store(hwnd as isize, Ordering::Relaxed);
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
    let tip = wide("Chiltuipa");
    nid.szTip[..tip.len().min(128)].copy_from_slice(&tip[..tip.len().min(128)]);
    Shell_NotifyIconW(NIM_ADD, &nid);

    let mut msg: MSG = std::mem::zeroed();
    while TRAY.load(Ordering::Relaxed) && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    Shell_NotifyIconW(NIM_DELETE, &nid);

    unsafe fn popup(hwnd: HWND) {
        let menu = CreatePopupMenu();
        InsertMenuW(menu, 0, MF_STRING, ID_PAUSE, wide("Pause").as_ptr());
        InsertMenuW(menu, 1, MF_STRING, ID_END, wide("End").as_ptr());
        TrackPopupMenu(menu, TPM_RIGHTBUTTON, 0, 0, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
