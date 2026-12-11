//! System-wide hotkeys through Carbon's RegisterEventHotKey.

use crate::ffi::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use stowaway_core::hotkey::Hotkey;

thread_local! {
    static FIRED: RefCell<VecDeque<u32>> = const { RefCell::new(VecDeque::new()) };
    static REGISTERED: RefCell<Vec<EventHotKeyRef>> = const { RefCell::new(Vec::new()) };
    static INSTALLED: RefCell<bool> = const { RefCell::new(false) };
}

const SIGNATURE: u32 = fourcc(b"Stow");

extern "C" fn handler(_: EventHandlerRef, event: EventRef, _: *mut std::ffi::c_void) -> i32 {
    let mut id = EventHotKeyID::default();
    let err = unsafe {
        GetEventParameter(
            event,
            kEventParamDirectObject,
            typeEventHotKeyID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            &mut id as *mut _ as *mut std::ffi::c_void,
        )
    };
    if err == 0 && id.signature == SIGNATURE {
        FIRED.with(|f| f.borrow_mut().push_back(id.id));
        crate::app::pump();
    }
    0
}

/// Replaces all registered hotkeys. Index `i` in `keys` fires as id `i`.
/// Returns the strings that could not be registered and why.
pub fn register(keys: &[(String, Hotkey)]) -> Vec<String> {
    INSTALLED.with(|inst| {
        if !*inst.borrow() {
            let spec = EventTypeSpec {
                event_class: kEventClassKeyboard,
                event_kind: kEventHotKeyPressed,
            };
            let mut r: EventHandlerRef = std::ptr::null_mut();
            unsafe {
                InstallEventHandler(
                    GetApplicationEventTarget(),
                    handler,
                    1,
                    &spec,
                    std::ptr::null_mut(),
                    &mut r,
                )
            };
            *inst.borrow_mut() = true;
        }
    });
    REGISTERED.with(|reg| {
        for r in reg.borrow_mut().drain(..) {
            unsafe { UnregisterEventHotKey(r) };
        }
    });
    let mut failures = vec![];
    for (i, (label, hk)) in keys.iter().enumerate() {
        let mut r: EventHotKeyRef = std::ptr::null_mut();
        let id = EventHotKeyID {
            signature: SIGNATURE,
            id: i as u32,
        };
        let err = unsafe {
            RegisterEventHotKey(
                hk.key_code,
                hk.modifiers,
                id,
                GetApplicationEventTarget(),
                0,
                &mut r,
            )
        };
        if err == 0 {
            REGISTERED.with(|reg| reg.borrow_mut().push(r));
        } else {
            failures.push(format!("{label} (already in use, error {err})"));
        }
    }
    failures
}

pub fn take_fired() -> Vec<u32> {
    FIRED.with(|f| f.borrow_mut().drain(..).collect())
}
