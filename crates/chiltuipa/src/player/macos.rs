//! macOS: what ends the player, the sign in the menu bar, and the media keys.
//!
//! Logout sends SIGTERM to the user's processes; the player already saves and ends on that.
//! Sleep is not an end: the sound system pauses, and the player stays, as a locked session
//! does on Linux. The last window leaving starts the quiet period, as on Linux.
//!
//! The menu bar and the media keys run on a thread of their own with an AppKit run loop, so
//! the command loop of the player is not moved. Pause and End are menu items with names a
//! screen reader can read. They talk to the player as a short client (`ask`).

use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;

static SHOWN: AtomicBool = AtomicBool::new(false);
static SIGN_THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// Shows the menu bar sign while music plays without a window. Safe to call more than once.
pub fn show_sign() {
    let mut slot = SIGN_THREAD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(prev) = slot.take() {
        if !prev.is_finished() && SHOWN.load(Ordering::Acquire) {
            *slot = Some(prev);
            return;
        }
        // Previous sign is stopping or finished; join it before starting a new one.
        let _ = prev.join();
    }
    SHOWN.store(true, Ordering::Release);
    match std::thread::Builder::new().name("player-sign".into()).spawn(|| {
        // SAFETY: calls Objective-C AppKit/MediaPlayer APIs. Note: AppKit expects main-thread
        // use; moving the sign onto the main thread or a helper process is tracked separately.
        if let Err(why) = unsafe { appkit_sign() } {
            eprintln!("chiltuipa player: the menu bar sign could not be shown: {why}");
        }
    }) {
        Ok(handle) => *slot = Some(handle),
        Err(_) => SHOWN.store(false, Ordering::Release),
    }
}

/// Hides the sign when a window is open or the player ends, waiting for its thread to exit.
pub fn hide_sign() {
    SHOWN.store(false, Ordering::Release);
    let prev = SIGN_THREAD.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(handle) = prev {
        let _ = handle.join();
    }
}

unsafe fn appkit_sign() -> Result<(), String> {
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}
    #[link(name = "MediaPlayer", kind = "framework")]
    extern "C" {}

    let app = send_id(class("NSApplication")?, "sharedApplication")?;
    // NSApplicationActivationPolicyAccessory = 1: no Dock icon, the menu bar is allowed.
    send_i64(app, "setActivationPolicy:", 1);

    let bar = send_id(class("NSStatusBar")?, "systemStatusBar")?;
    let item = send_f64_obj(bar, "statusItemWithLength:", -1.0)?;
    let button = send_id_obj(item, "button")?;
    let title = nsstring("Chiltuipa")?;
    send_obj(button, "setTitle:", title);
    send_obj(button, "setAccessibilityLabel:", title);

    let menu = send_id(class("NSMenu")?, "new")?;
    add_item(menu, &chilpa_i18n::t("Pause"), "pause:")?;
    add_item(menu, &chilpa_i18n::t("End"), "end:")?;
    send_obj(item, "setMenu:", menu);
    media_keys()?;

    while SHOWN.load(Ordering::Relaxed) {
        pump(app);
    }
    send_obj(bar, "removeStatusItem:", item);
    Ok(())
}

unsafe fn pump(app: *mut Object) {
    let pool = send_id(class("NSAutoreleasePool").unwrap_or(std::ptr::null()), "new").unwrap_or(std::ptr::null_mut());
    let until = send_f64(class("NSDate").unwrap_or(std::ptr::null()), "dateWithTimeIntervalSinceNow:", 0.25).unwrap_or(std::ptr::null_mut());
    let mode = nsstring("kCFRunLoopDefaultMode").unwrap_or(std::ptr::null_mut());
    let event = next_event(app, until, mode);
    if !event.is_null() {
        send_obj(app, "sendEvent:", event);
    }
    if !pool.is_null() {
        let _: *mut Object = send_id_obj(pool, "drain").unwrap_or(std::ptr::null_mut());
    }
}

unsafe fn add_item(menu: *mut Object, title: &str, action: &str) -> Result<(), String> {
    let alloc = send_id(class("NSMenuItem")?, "alloc")?;
    let item = init_item(alloc, nsstring(title)?, nsstring("")?);
    let target = action_target()?;
    send_obj(item, "setTarget:", target);
    send_sel(item, "setAction:", sel(action)?);
    send_obj(menu, "addItem:", item);
    Ok(())
}

unsafe fn action_target() -> Result<*mut Object, String> {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Ordering::Relaxed) {
        register_target()?;
    }
    send_id(class("ChiltuipaSign")?, "new")
}

unsafe fn register_target() -> Result<(), String> {
    extern "C" {
        fn objc_allocateClassPair(super_cls: *const Class, name: *const i8, extra: usize) -> *mut Class;
        fn objc_registerClassPair(cls: *mut Class);
        fn class_addMethod(cls: *mut Class, sel: *const Sel, imp: *const std::ffi::c_void, types: *const i8) -> bool;
    }
    let name = cstr("ChiltuipaSign")?;
    let cls = objc_allocateClassPair(class("NSObject")?, name.as_ptr(), 0);
    if cls.is_null() {
        return Ok(());
    }
    let types = cstr("v@:@")?;
    class_addMethod(cls, sel("pause:")?, pause_imp as *const _, types.as_ptr());
    class_addMethod(cls, sel("end:")?, end_imp as *const _, types.as_ptr());
    class_addMethod(cls, sel("media:")?, media_imp as *const _, types.as_ptr());
    objc_registerClassPair(cls);
    Ok(())
}

extern "C" fn pause_imp(_: *mut Object, _: *const Sel, _: *mut Object) {
    super::ask::toggle();
}
extern "C" fn end_imp(_: *mut Object, _: *const Sel, _: *mut Object) {
    super::ask::stop();
}
extern "C" fn media_imp(_: *mut Object, _: *const Sel, _: *mut Object) {
    super::ask::toggle();
}

unsafe fn media_keys() -> Result<(), String> {
    let Ok(cls) = class("MPRemoteCommandCenter") else { return Ok(()) };
    let center = send_id(cls, "sharedCommandCenter")?;
    let target = action_target()?;
    for name in ["togglePlayPauseCommand", "playCommand", "pauseCommand", "nextTrackCommand", "previousTrackCommand"] {
        let cmd = send_id_obj(center, name)?;
        send_bool(cmd, "setEnabled:", true);
        add_target(cmd, target, sel("media:")?);
    }
    Ok(())
}

#[repr(C)]
struct Class {
    _p: [u8; 0],
}
#[repr(C)]
struct Sel {
    _p: [u8; 0],
}
#[repr(C)]
struct Object {
    _p: [u8; 0],
}

fn cstr(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|e| e.to_string())
}

unsafe fn class(name: &str) -> Result<*const Class, String> {
    extern "C" {
        fn objc_getClass(name: *const i8) -> *const Class;
    }
    let n = cstr(name)?;
    let c = objc_getClass(n.as_ptr());
    if c.is_null() { Err(format!("{name} is missing")) } else { Ok(c) }
}

unsafe fn sel(name: &str) -> Result<*const Sel, String> {
    extern "C" {
        fn sel_registerName(name: *const i8) -> *const Sel;
    }
    Ok(sel_registerName(cstr(name)?.as_ptr()))
}

unsafe fn nsstring(s: &str) -> Result<*mut Object, String> {
    let f: extern "C" fn(*const Class, *const Sel, *const i8) -> *mut Object = std::mem::transmute(objc_msgSend as *const ());
    Ok(f(class("NSString")?, sel("stringWithUTF8String:")?, cstr(s)?.as_ptr()))
}

unsafe fn send_id(obj: *const Class, name: &str) -> Result<*mut Object, String> {
    send_id_obj(obj as *mut Object, name)
}
unsafe fn send_id_obj(obj: *mut Object, name: &str) -> Result<*mut Object, String> {
    let f: extern "C" fn(*mut Object, *const Sel) -> *mut Object = std::mem::transmute(objc_msgSend as *const ());
    let r = f(obj, sel(name)?);
    if r.is_null() { Err(format!("{name} gave nothing")) } else { Ok(r) }
}
unsafe fn send_obj(obj: *mut Object, name: &str, arg: *mut Object) {
    let Ok(s) = sel(name) else { return };
    // SAFETY: caller ensures `obj` responds to `s` with a single object argument and void return.
    let f: extern "C" fn(*mut Object, *const Sel, *mut Object) = std::mem::transmute(objc_msgSend as *const ());
    f(obj, s, arg);
}
unsafe fn send_i64(obj: *mut Object, name: &str, arg: i64) {
    let Ok(s) = sel(name) else { return };
    // SAFETY: caller ensures `obj` responds to `s` with an `i64` argument and void return.
    let f: extern "C" fn(*mut Object, *const Sel, i64) = std::mem::transmute(objc_msgSend as *const ());
    f(obj, s, arg);
}
unsafe fn send_f64(obj: *const Class, name: &str, arg: f64) -> Result<*mut Object, String> {
    send_f64_obj(obj as *mut Object, name, arg)
}
unsafe fn send_f64_obj(obj: *mut Object, name: &str, arg: f64) -> Result<*mut Object, String> {
    // SAFETY: caller ensures `obj` responds to `name` with an `f64` argument and object return.
    let f: extern "C" fn(*mut Object, *const Sel, f64) -> *mut Object = std::mem::transmute(objc_msgSend as *const ());
    let r = f(obj, sel(name)?, arg);
    if r.is_null() { Err(format!("{name} gave nothing")) } else { Ok(r) }
}
unsafe fn send_bool(obj: *mut Object, name: &str, arg: bool) {
    let Ok(s) = sel(name) else { return };
    // SAFETY: Objective-C BOOL is a signed char on Apple silicon; caller ensures matching selector.
    let f: extern "C" fn(*mut Object, *const Sel, i8) = std::mem::transmute(objc_msgSend as *const ());
    f(obj, s, i8::from(arg));
}
unsafe fn send_sel(obj: *mut Object, name: &str, arg: *const Sel) {
    let Ok(s) = sel(name) else { return };
    // SAFETY: caller ensures `obj` responds to `s` with a `SEL` argument and void return.
    let f: extern "C" fn(*mut Object, *const Sel, *const Sel) = std::mem::transmute(objc_msgSend as *const ());
    f(obj, s, arg);
}
unsafe fn init_item(obj: *mut Object, title: *mut Object, key: *mut Object) -> *mut Object {
    let Ok(s) = sel("initWithTitle:action:keyEquivalent:") else { return std::ptr::null_mut() };
    // SAFETY: caller passes an allocated `NSMenuItem` and valid `NSString` pointers.
    let f: extern "C" fn(*mut Object, *const Sel, *mut Object, *const Sel, *mut Object) -> *mut Object = std::mem::transmute(objc_msgSend as *const ());
    f(obj, s, title, std::ptr::null(), key)
}
unsafe fn next_event(app: *mut Object, until: *mut Object, mode: *mut Object) -> *mut Object {
    let Ok(s) = sel("nextEventMatchingMask:untilDate:inMode:dequeue:") else { return std::ptr::null_mut() };
    // SAFETY: caller passes a valid `NSApplication`, `NSDate`, and run-loop mode string.
    let f: extern "C" fn(*mut Object, *const Sel, u64, *mut Object, *mut Object, i8) -> *mut Object = std::mem::transmute(objc_msgSend as *const ());
    f(app, s, u64::MAX, until, mode, 1)
}
unsafe fn add_target(cmd: *mut Object, target: *mut Object, action: *const Sel) {
    let Ok(s) = sel("addTarget:action:") else { return };
    // SAFETY: caller passes a valid `MPRemoteCommand`, target object, and selector.
    let f: extern "C" fn(*mut Object, *const Sel, *mut Object, *const Sel) -> *mut Object = std::mem::transmute(objc_msgSend as *const ());
    let _ = f(cmd, s, target, action);
}

extern "C" {
    fn objc_msgSend();
}
