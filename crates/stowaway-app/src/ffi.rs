//! Raw bindings to the C APIs the app needs: CoreFoundation, CoreGraphics
//! window lists and events, Accessibility, and Carbon hotkeys.
//!
//! CoreFoundation objects are toll-free bridged to Foundation, so they are
//! handled as `AnyObject` / `NSString` wherever that is simpler.

#![allow(non_snake_case, non_upper_case_globals, dead_code)]

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, ClassType};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::ffi::c_void;

pub type CFTypeRef = *const c_void;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    pub fn CFGetTypeID(cf: CFTypeRef) -> usize;
    pub fn CFStringGetTypeID() -> usize;
    pub fn CFArrayGetTypeID() -> usize;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    pub fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
    pub fn CGEventCreateMouseEvent(
        source: CFTypeRef,
        ty: u32,
        pos: CGPoint,
        button: u32,
    ) -> CFTypeRef;
    pub fn CGEventCreate(source: CFTypeRef) -> CFTypeRef;
    pub fn CGEventGetLocation(e: CFTypeRef) -> CGPoint;
    pub fn CGEventSetFlags(e: CFTypeRef, flags: u64);
    pub fn CGEventPost(tap: u32, e: CFTypeRef);
    pub fn CGWarpMouseCursorPosition(p: CGPoint) -> i32;
    pub fn CGMainDisplayID() -> u32;
    pub fn CGDisplayPixelsHigh(d: u32) -> usize;
    pub fn CGPreflightScreenCaptureAccess() -> bool;
}

pub const kCGWindowListOptionAll: u32 = 0;
pub const kCGWindowListOptionOnScreenOnly: u32 = 1;
pub const kCGStatusWindowLevel: i64 = 25;
pub const kCGPopUpMenuWindowLevel: i64 = 101;

pub const kCGEventLeftMouseDown: u32 = 1;
pub const kCGEventLeftMouseUp: u32 = 2;
pub const kCGEventRightMouseDown: u32 = 3;
pub const kCGEventRightMouseUp: u32 = 4;
pub const kCGEventMouseMoved: u32 = 5;
pub const kCGEventLeftMouseDragged: u32 = 6;
pub const kCGHIDEventTap: u32 = 0;
pub const kCGEventFlagMaskCommand: u64 = 0x0010_0000;
pub const kCGEventFlagMaskAlternate: u64 = 0x0008_0000;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub fn AXIsProcessTrusted() -> bool;
    pub fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> bool;
    pub fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    pub fn AXUIElementCopyAttributeValue(
        el: CFTypeRef,
        attr: CFTypeRef,
        out: *mut CFTypeRef,
    ) -> i32;
    pub fn AXUIElementPerformAction(el: CFTypeRef, action: CFTypeRef) -> i32;
    pub fn AXUIElementSetMessagingTimeout(el: CFTypeRef, seconds: f32) -> i32;
    pub fn AXValueGetValue(value: CFTypeRef, ty: u32, out: *mut c_void) -> bool;
}

pub const kAXValueCGPointType: u32 = 1;
pub const kAXValueCGSizeType: u32 = 2;

// Carbon hotkeys. Still the only public API for system-wide shortcuts that
// needs no extra permission.
pub type EventHandlerRef = *mut c_void;
pub type EventRef = *mut c_void;
pub type EventTargetRef = *mut c_void;
pub type EventHotKeyRef = *mut c_void;

#[repr(C)]
pub struct EventTypeSpec {
    pub event_class: u32,
    pub event_kind: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct EventHotKeyID {
    pub signature: u32,
    pub id: u32,
}

pub type EventHandlerUPP = extern "C" fn(EventHandlerRef, EventRef, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    pub fn GetApplicationEventTarget() -> EventTargetRef;
    pub fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerUPP,
        num_types: u32,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> i32;
    pub fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> i32;
    pub fn UnregisterEventHotKey(r: EventHotKeyRef) -> i32;
    pub fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> i32;
}

pub const fn fourcc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
}

pub const kEventClassKeyboard: u32 = fourcc(b"keyb");
pub const kEventHotKeyPressed: u32 = 5;
pub const kEventParamDirectObject: u32 = fourcc(b"----");
pub const typeEventHotKeyID: u32 = fourcc(b"hkid");

// ---------------------------------------------------------------------------
// Small safe helpers
// ---------------------------------------------------------------------------

/// Owns a CoreFoundation reference and releases it on drop.
pub struct Cf(pub CFTypeRef);

impl Drop for Cf {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

pub fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

pub fn ns_ptr(s: &NSString) -> CFTypeRef {
    s as *const NSString as CFTypeRef
}

/// Borrows a CF object as an Objective-C object.
///
/// # Safety
/// `cf` must be a valid, non-null CoreFoundation object that outlives the
/// returned reference.
pub unsafe fn as_obj<'a>(cf: CFTypeRef) -> &'a AnyObject {
    &*(cf as *const AnyObject)
}

/// Reads a string-ish value from a CF/NS object.
pub fn obj_string(o: &AnyObject) -> Option<String> {
    unsafe {
        let is_str: bool = msg_send![o, isKindOfClass: NSString::class()];
        if is_str {
            let s: &NSString = &*(o as *const AnyObject as *const NSString);
            return Some(s.to_string());
        }
        let responds: bool = msg_send![o, respondsToSelector: objc2::sel!(stringValue)];
        if responds {
            let s: Option<Retained<NSString>> = msg_send![o, stringValue];
            return s.map(|s| s.to_string());
        }
    }
    None
}

pub fn obj_f64(o: &AnyObject) -> f64 {
    unsafe { msg_send![o, doubleValue] }
}

pub fn dict_get<'a>(d: &'a AnyObject, key: &str) -> Option<&'a AnyObject> {
    let k = ns(key);
    unsafe {
        let v: *const AnyObject = msg_send![d, objectForKey: &*k];
        v.as_ref()
    }
}

pub fn array_items(a: &AnyObject) -> Vec<&AnyObject> {
    unsafe {
        let n: usize = msg_send![a, count];
        (0..n)
            .filter_map(|i| {
                let v: *const AnyObject = msg_send![a, objectAtIndex: i];
                v.as_ref()
            })
            .collect()
    }
}

/// Asks for Accessibility permission, showing the system prompt if needed.
pub fn ax_trusted(prompt: bool) -> bool {
    unsafe {
        if !prompt {
            return AXIsProcessTrusted();
        }
        let key = ns("AXTrustedCheckOptionPrompt");
        let val = NSNumber::new_bool(true);
        let dict: Retained<NSDictionary<NSString, NSNumber>> =
            NSDictionary::from_slices(&[&*key], &[&*val]);
        AXIsProcessTrustedWithOptions(&*dict as *const _ as CFTypeRef)
    }
}

/// An accessibility element reference with RAII release.
pub struct Ax(Cf);

impl Ax {
    pub fn app(pid: i32) -> Ax {
        let el = unsafe { AXUIElementCreateApplication(pid) };
        unsafe { AXUIElementSetMessagingTimeout(el, 0.25) };
        Ax(Cf(el))
    }

    fn copy(&self, attr: &str) -> Option<Cf> {
        let a = ns(attr);
        let mut out: CFTypeRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyAttributeValue(self.0 .0, ns_ptr(&a), &mut out) };
        (err == 0 && !out.is_null()).then_some(Cf(out))
    }

    pub fn string(&self, attr: &str) -> Option<String> {
        let v = self.copy(attr)?;
        unsafe {
            if CFGetTypeID(v.0) != CFStringGetTypeID() {
                return None;
            }
            obj_string(as_obj(v.0)).filter(|s| !s.is_empty())
        }
    }

    pub fn children(&self, attr: &str) -> Vec<Ax> {
        let Some(v) = self.copy(attr) else {
            return vec![];
        };
        unsafe {
            if CFGetTypeID(v.0) != CFArrayGetTypeID() {
                // A single element, such as AXExtrasMenuBar.
                return vec![Ax(Cf(CFRetain(v.0)))];
            }
            array_items(as_obj(v.0))
                .into_iter()
                .map(|o| Ax(Cf(CFRetain(o as *const AnyObject as CFTypeRef))))
                .collect()
        }
    }

    pub fn frame(&self) -> Option<(CGPoint, CGSize)> {
        let p = self.copy("AXPosition")?;
        let s = self.copy("AXSize")?;
        let mut pt = CGPoint::default();
        let mut sz = CGSize::default();
        unsafe {
            if !AXValueGetValue(p.0, kAXValueCGPointType, &mut pt as *mut _ as *mut c_void)
                || !AXValueGetValue(s.0, kAXValueCGSizeType, &mut sz as *mut _ as *mut c_void)
            {
                return None;
            }
        }
        Some((pt, sz))
    }

    pub fn press(&self) -> bool {
        let a = ns("AXPress");
        unsafe { AXUIElementPerformAction(self.0 .0, ns_ptr(&a)) == 0 }
    }
}

/// Every window in the system as a list of dictionaries.
pub fn window_list(on_screen_only: bool) -> Vec<WindowInfo> {
    let opt = if on_screen_only {
        kCGWindowListOptionOnScreenOnly
    } else {
        kCGWindowListOptionAll
    };
    let arr = Cf(unsafe { CGWindowListCopyWindowInfo(opt, 0) });
    if arr.0.is_null() {
        return vec![];
    }
    let arr_obj = unsafe { as_obj(arr.0) };
    array_items(arr_obj)
        .into_iter()
        .filter_map(|d| {
            let num = |k: &str| dict_get(d, k).map(obj_f64);
            let b = dict_get(d, "kCGWindowBounds")?;
            let bf = |k: &str| dict_get(b, k).map(obj_f64).unwrap_or(0.0);
            Some(WindowInfo {
                number: num("kCGWindowNumber")? as u32,
                layer: num("kCGWindowLayer")? as i64,
                pid: num("kCGWindowOwnerPID")? as i32,
                owner: dict_get(d, "kCGWindowOwnerName")
                    .and_then(obj_string)
                    .unwrap_or_default(),
                title: dict_get(d, "kCGWindowName")
                    .and_then(obj_string)
                    .unwrap_or_default(),
                on_screen: num("kCGWindowIsOnscreen").unwrap_or(0.0) != 0.0,
                x: bf("X"),
                y: bf("Y"),
                w: bf("Width"),
                h: bf("Height"),
            })
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub number: u32,
    pub layer: i64,
    pub pid: i32,
    pub owner: String,
    pub title: String,
    pub on_screen: bool,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub fn cursor_location() -> CGPoint {
    unsafe {
        let e = Cf(CGEventCreate(std::ptr::null()));
        CGEventGetLocation(e.0)
    }
}

/// When Stowaway last posted a mouse event, in milliseconds since the epoch.
static LAST_POSTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Whether Stowaway posted a mouse event in the last moment, so that its own
/// clicks and drags aren't taken for the user's.
pub fn posted_recently() -> bool {
    now_ms().saturating_sub(LAST_POSTED.load(std::sync::atomic::Ordering::Relaxed)) < 500
}

pub fn post_mouse(ty: u32, at: CGPoint, flags: u64) {
    LAST_POSTED.store(now_ms(), std::sync::atomic::Ordering::Relaxed);
    let button = if ty == kCGEventRightMouseDown || ty == kCGEventRightMouseUp {
        1
    } else {
        0
    };
    unsafe {
        let e = Cf(CGEventCreateMouseEvent(std::ptr::null(), ty, at, button));
        if e.0.is_null() {
            return;
        }
        CGEventSetFlags(e.0, flags);
        CGEventPost(kCGHIDEventTap, e.0);
    }
}

#[allow(unused)]
fn _assert_types(_: &NSArray<NSString>) {}
