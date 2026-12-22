//! macOS calls: Delta's window, the Accessibility permission, the global hotkey and signals.
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSRunningApplication, NSScreen, NSWorkspace};
use objc2_application_services::{AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSRect, NSString};
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

fn delta_pid(id: &str) -> Option<i32> {
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id)).firstObject().map(|a| a.processIdentifier())
}
/// Delta or this app is the active one.
pub fn in_front(id: &str) -> bool {
    NSWorkspace::sharedWorkspace().frontmostApplication().is_some_and(|f| {
        f.bundleIdentifier().is_some_and(|b| b.to_string() == id) || f.processIdentifier() == std::process::id() as i32
    })
}

/// Screen coordinates count from the top, AppKit from the bottom. The same step converts both ways.
fn flip(mut r: NSRect, mtm: MainThreadMarker) -> NSRect {
    let h = NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
    r.origin.y = h - r.origin.y - r.size.height;
    r
}

type Dict = NSDictionary<NSString, AnyObject>;
fn num(d: &Dict, k: &str) -> Option<f64> {
    d.objectForKey(&NSString::from_str(k))?.downcast::<NSNumber>().ok().map(|n| n.doubleValue())
}

/// Delta's front window in AppKit coordinates, and its window number. This needs no privacy permission.
pub fn delta_window(id: &str, mtm: MainThreadMarker) -> Option<(NSRect, isize)> {
    let pid = delta_pid(id)? as f64;
    let l = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements, 0)?;
    // SAFETY: CFArray and NSArray are the same object type, and macOS documents this one as a list of string-keyed dictionaries.
    let l: Retained<NSArray<Dict>> = unsafe { Retained::from_raw(CFRetained::into_raw(l).as_ptr().cast()) }?;
    l.iter().find_map(|w| {
        if num(&w, "kCGWindowOwnerPID") != Some(pid) || num(&w, "kCGWindowLayer") != Some(0.0) {
            return None;
        }
        let b = w.objectForKey(&NSString::from_str("kCGWindowBounds"))?.downcast::<NSDictionary>().ok()?;
        // SAFETY: the bounds dictionary has string keys.
        let b: &Dict = unsafe { b.cast_unchecked() };
        let r = CGRect::new(CGPoint::new(num(b, "X")?, num(b, "Y")?), CGSize::new(num(b, "Width")?, num(b, "Height")?));
        (r.size.width > 300.0 && r.size.height > 300.0).then(|| (flip(r, mtm), num(&w, "kCGWindowNumber").unwrap_or(0.0) as isize))
    })
}

fn attribute(e: &AXUIElement, name: &'static str) -> Option<CFRetained<CFType>> {
    let mut v: *const CFType = null();
    // SAFETY: on success, macOS gives us an object that we own.
    unsafe {
        let err = e.copy_attribute_value(&CFString::from_static_str(name), NonNull::from(&mut v));
        (err == AXError::Success).then(|| NonNull::new(v.cast_mut()).map(|p| CFRetained::from_raw(p))).flatten()
    }
}

/// Move and size Delta's window. Returns the frame it really took, or None without the Accessibility permission.
pub fn set_delta(id: &str, target: NSRect, mtm: MainThreadMarker) -> Option<NSRect> {
    // SAFETY: each AXValue call passes a pointer to a value of the type that it names.
    unsafe {
        if !AXIsProcessTrusted() {
            return None;
        }
        let ax = AXUIElement::new_application(delta_pid(id)?);
        ax.set_messaging_timeout(0.5);
        let win = attribute(&ax, "AXMainWindow")?.downcast::<AXUIElement>().ok()?;
        let mut f = flip(target, mtm);
        let size = AXValue::new(AXValueType::CGSize, NonNull::from(&mut f.size).cast())?;
        let pos = AXValue::new(AXValueType::CGPoint, NonNull::from(&mut f.origin).cast())?;
        win.set_attribute_value(&CFString::from_static_str("AXSize"), &size);
        win.set_attribute_value(&CFString::from_static_str("AXPosition"), &pos);
        let got = attribute(&win, "AXPosition")?.downcast::<AXValue>().ok()?;
        got.value(AXValueType::CGPoint, NonNull::from(&mut f.origin).cast());
        let got = attribute(&win, "AXSize")?.downcast::<AXValue>().ok()?;
        got.value(AXValueType::CGSize, NonNull::from(&mut f.size).cast());
        Some(flip(f, mtm))
    }
}

/// Show the macOS prompt for the Accessibility permission, if the app does not have it.
pub fn ask_permission() {
    let (k, v) = (NSString::from_str("AXTrustedCheckOptionPrompt"), NSNumber::new_bool(true));
    let d = NSDictionary::from_slices(&[&*k], &[&*v]);
    // SAFETY: NSDictionary and CFDictionary are the same object type.
    unsafe { AXIsProcessTrustedWithOptions(Some(&*Retained::as_ptr(&d).cast::<CFDictionary>())) };
}

// ---------- Hotkey (Carbon has no Rust crate, and it is the only hotkey API that needs no permission)

#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}
#[repr(C)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}
type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;
#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, h: Handler, n: usize, types: *const EventTypeSpec, data: *mut c_void, out: *mut *mut c_void) -> i32;
    fn RegisterEventHotKey(key: u32, modifiers: u32, id: EventHotKeyID, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
}
static ON_HOTKEY: OnceLock<fn()> = OnceLock::new();
extern "C" fn hotkey_pressed(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 {
    if let Some(f) = ON_HOTKEY.get() {
        f();
    }
    0
}
/// Call f on the main thread at each Ctrl+Option+D.
pub fn hotkey(f: fn()) {
    let _ = ON_HOTKEY.set(f);
    let spec = EventTypeSpec { class: u32::from_be_bytes(*b"keyb"), kind: 5 }; // kEventHotKeyPressed
    let mut out = null_mut();
    // SAFETY: the signatures match CarbonEvents.h; the pointers are valid during the calls.
    let err = unsafe {
        InstallEventHandler(GetApplicationEventTarget(), hotkey_pressed, 1, &spec, null_mut(), null_mut());
        // 2: the D key; 0x1000: Control; 0x800: Option
        RegisterEventHotKey(2, 0x1000 | 0x800, EventHotKeyID { signature: u32::from_be_bytes(*b"DEVD"), id: 1 }, GetApplicationEventTarget(), 0, &mut out)
    };
    if err != 0 {
        eprintln!("hotkey not registered: {err}");
    }
}

// ---------- Signals: the handlers only set a flag, and the app's timer reads it.

static TOGGLE: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
extern "C" fn on_signal(n: i32) {
    if n == libc::SIGUSR1 { &TOGGLE } else { &QUIT }.store(true, Ordering::Relaxed);
}
/// SIGUSR1 toggles the panel. SIGTERM quits cleanly, so Delta gets its width back.
pub fn catch_signals() {
    for n in [libc::SIGUSR1, libc::SIGTERM] {
        // SAFETY: the handler only stores to an atomic.
        unsafe { libc::signal(n, on_signal as extern "C" fn(i32) as libc::sighandler_t) };
    }
}
/// (toggle, quit) since the last call.
pub fn signals() -> (bool, bool) {
    (TOGGLE.swap(false, Ordering::Relaxed), QUIT.load(Ordering::Relaxed))
}
