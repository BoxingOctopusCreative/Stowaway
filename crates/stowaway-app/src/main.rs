//! Stowaway: a menu bar manager for macOS.

#![allow(unused_unsafe)]

mod app;
mod ffi;
mod hotkeys;
mod log;
mod mover;
mod scan;
mod server;
mod system;
mod ui;

mod slint_ui {
    slint::include_modules!();
}

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, sel, ClassType, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventType};
use objc2_foundation::{MainThreadMarker, NSTimer};
use std::ptr::NonNull;

fn main() {
    let mtm = MainThreadMarker::new().expect("must start on the main thread");
    if let Err(e) = select_backend() {
        logf!("couldn't start the window system: {e}");
        std::process::exit(1);
    }

    if !ffi::ax_trusted(true) {
        logf!("Accessibility access not granted yet; item names, clicking and arranging need it");
    }

    let requests = server::start();
    app::App::start(mtm, requests);
    install_main_menu(mtm);
    register_url_handler(mtm);

    // Global mouse events: hovering, clicking or scrolling on empty menu bar
    // space. Monitors only see events sent to other apps, which is what we
    // want here.
    let handler = RcBlock::new(|event: NonNull<NSEvent>| {
        let e = unsafe { event.as_ref() };
        let p = ffi::cursor_location();
        match unsafe { e.r#type() } {
            NSEventType::MouseMoved => app::enqueue(app::Action::MouseMoved(p.x, p.y)),
            NSEventType::LeftMouseDown => app::enqueue(app::Action::MouseDown(p.x, p.y)),
            NSEventType::ScrollWheel => {
                let dy = unsafe { e.scrollingDeltaY() };
                app::enqueue(app::Action::Scroll(p.x, p.y, dy))
            }
            _ => {}
        }
    });
    let monitor = unsafe {
        NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            NSEventMask::MouseMoved | NSEventMask::LeftMouseDown | NSEventMask::ScrollWheel,
            &handler,
        )
    };
    std::mem::forget(monitor);

    let tick = RcBlock::new(|_t: NonNull<NSTimer>| app::enqueue(app::Action::Tick));
    let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.25, true, &tick) };
    std::mem::forget(timer);

    logf!("Stowaway {} started", env!("CARGO_PKG_VERSION"));
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--snapshot-settings") {
        let dir = std::path::PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| ".".into()));
        app::snapshot_settings(dir, args.iter().any(|a| a == "--dark"));
    }
    if let Some(i) = args.iter().position(|a| a == "--snapshot-panels") {
        let dir = std::path::PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| ".".into()));
        if let Err(e) = ui::snapshot_panels(dir) {
            logf!("snapshot: {e}");
        }
    }
    if let Err(e) = slint::run_event_loop_until_quit() {
        logf!("event loop: {e}");
    }
}

/// Slint draws every window; its winit backend owns the NSApplication. It
/// is set up as an agent app (no Dock icon) without winit's default menu,
/// since we install our own.
fn select_backend() -> anyhow::Result<()> {
    use slint::winit_030::winit::event_loop::EventLoop;
    use slint::winit_030::winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
    let mut builder = EventLoop::with_user_event();
    builder
        .with_activation_policy(ActivationPolicy::Accessory)
        .with_default_menu(false)
        .with_activate_ignoring_other_apps(false);
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_event_loop_builder(builder)
        .with_winit_window_attributes_hook(ui::window_attributes)
        .select()?;
    Ok(())
}

/// Handles `stowaway://` URLs. Needs the app bundle's Info.plist to declare
/// the scheme; see scripts/bundle.sh.
fn register_url_handler(mtm: MainThreadMarker) {
    let target: Retained<app::Target> = unsafe { msg_send![app::Target::class(), new] };
    let _ = mtm;
    unsafe {
        let cls = objc2::runtime::AnyClass::get(c"NSAppleEventManager").unwrap();
        let mgr: *const AnyObject = msg_send![cls, sharedAppleEventManager];
        let gurl = ffi::fourcc(b"GURL");
        let _: () = msg_send![
            mgr,
            setEventHandler: &*target,
            andSelector: sel!(handleURL:withReply:),
            forEventClass: gurl,
            andEventID: gurl
        ];
    }
    std::mem::forget(target);
}

/// Agent apps have no visible menu bar of their own, but key equivalents
/// still go through the main menu: ⌘, opens the settings, ⌘W closes a
/// window. Slint text fields handle copy and paste themselves.
fn install_main_menu(mtm: MainThreadMarker) {
    use objc2_app_kit::{NSMenu, NSMenuItem};
    use objc2_foundation::NSString;
    let target: Retained<app::Target> = unsafe { msg_send![app::Target::class(), new] };
    let item = |title: &str, action: Option<objc2::runtime::Sel>, key: &str| unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    };
    let main = NSMenu::new(mtm);

    let app_menu = NSMenu::new(mtm);
    let settings = item("Settings…", Some(sel!(openSettings:)), ",");
    unsafe { settings.setTarget(Some(&target)) };
    app_menu.addItem(&settings);
    app_menu.addItem(&item("Close Window", Some(sel!(performClose:)), "w"));
    app_menu.addItem(&item("Quit Stowaway", Some(sel!(terminate:)), "q"));
    let app_item = item("Stowaway", None, "");
    app_item.setSubmenu(Some(&app_menu));
    main.addItem(&app_item);

    NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));
    std::mem::forget(target);
}
