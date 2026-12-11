//! Windows drawn with Slint: the floating tray, Quick Search and the menu bar
//! tint, plus the glue every Slint window needs on macOS.
//!
//! Slint draws the contents. Things it has no notion of, such as window
//! levels, Spaces and click-through, are set on the underlying NSWindow once
//! winit has created it. Windows are created lazily, so that happens from the
//! app's tick until it succeeds.

use crate::app::{enqueue, Action};
use crate::slint_ui::{Hit, OverlayWindow, SearchWindow, TrayItem, TrayWindow};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSRunningApplication,
    NSScreen, NSWindow, NSWindowCollectionBehavior, NSWorkspace,
};
use objc2_foundation::{MainThreadMarker, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use slint::winit_030::{winit, WinitWindowAccessor};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, ModelRc, VecModel};
use std::rc::Rc;
use stowaway_core::config::{Appearance, BarShape, Fill, Rgba};
use stowaway_core::model::{ItemId, MenuItem};

/// Window titles double as the kind of window, so the creation hook can tell
/// them apart. Borderless windows never show their title.
pub const TRAY_TITLE: &str = "Stowaway Tray";
pub const OVERLAY_TITLE: &str = "Stowaway Menu Bar Tint";

/// Adjusts winit's attributes for our borderless windows as they're created.
pub fn window_attributes(
    attrs: winit::window::WindowAttributes,
) -> winit::window::WindowAttributes {
    use winit::platform::macos::WindowAttributesExtMacOS;
    match attrs.title.as_str() {
        TRAY_TITLE => attrs
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_has_shadow(true)
            .with_active(false),
        OVERLAY_TITLE => attrs
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_has_shadow(false)
            .with_active(false),
        _ => attrs,
    }
}

/// The NSWindow behind a Slint window, once it exists.
pub fn ns_window(w: &slint::Window) -> Option<Retained<NSWindow>> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    w.with_winit_window(|ww| {
        let handle = ww.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::AppKit(h) => {
                let view = h.ns_view.as_ptr() as *const AnyObject;
                unsafe { msg_send![view, window] }
            }
            _ => None,
        }
    })
    .flatten()
}

/// Brings the app forward and focuses a Slint window.
pub fn activate(w: &slint::Window) {
    if let Some(mtm) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }
    if let Some(ns) = ns_window(w) {
        ns.makeKeyAndOrderFront(None);
    }
    w.with_winit_window(|ww| ww.focus_window());
}

pub fn menu_bar_height(screen: &NSScreen) -> f64 {
    let f = screen.frame();
    let v = screen.visibleFrame();
    let h = (f.origin.y + f.size.height) - (v.origin.y + v.size.height);
    if h > 0.0 {
        h
    } else {
        24.0
    }
}

/// Height of the primary screen, for converting between Cocoa (origin bottom
/// left) and CoreGraphics or winit (origin top left) coordinates.
pub fn primary_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm)
        .firstObject()
        .map(|s| s.frame().size.height)
        .unwrap_or(900.0)
}

/// Places a Slint window at a rectangle given in Cocoa coordinates.
fn place(mtm: MainThreadMarker, w: &slint::Window, r: NSRect) {
    let top = primary_height(mtm) - (r.origin.y + r.size.height);
    w.set_size(LogicalSize::new(r.size.width as f32, r.size.height as f32));
    w.set_position(LogicalPosition::new(r.origin.x as f32, top as f32));
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

pub fn color(c: Rgba) -> slint::Color {
    slint::Color::from_argb_f32(c.3 as f32, c.0 as f32, c.1 as f32, c.2 as f32)
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

/// An app's icon as a 32-pixel PNG.
pub fn app_icon_png(pid: i32) -> Option<Vec<u8>> {
    unsafe {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        let icon = app.icon()?;
        let size = NSSize::new(32.0, 32.0);
        let small = NSImage::initWithSize(<NSImage as objc2::AnyThread>::alloc(), size);
        let _: () = msg_send![&*small, lockFocus];
        icon.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), size));
        let _: () = msg_send![&*small, unlockFocus];
        let tiff = small.TIFFRepresentation()?;
        let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
        let props: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
        let png = rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)?;
        Some(png.to_vec())
    }
}

/// An app's icon for Slint.
pub fn app_icon(pid: i32) -> Option<slint::Image> {
    let png = app_icon_png(pid)?;
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        img.as_raw(),
        img.width(),
        img.height(),
    );
    Some(slint::Image::from_rgba8(buf))
}

/// App icons by bundle id. Icons don't change while an app runs.
#[derive(Default)]
pub struct Icons(std::collections::HashMap<String, Option<slint::Image>>);

impl Icons {
    pub fn get(&mut self, item: &MenuItem) -> Option<slint::Image> {
        self.0
            .entry(item.bundle_id.clone())
            .or_insert_with(|| app_icon(item.pid))
            .clone()
    }
}

// ---------------------------------------------------------------------------
// Tray
// ---------------------------------------------------------------------------

pub struct Tray {
    win: TrayWindow,
    pub items: Vec<MenuItem>,
    pub left_at: Option<f64>,
    frame: NSRect,
    configured: bool,
    /// The app that was in front, so clicking the tray doesn't leave
    /// Stowaway active.
    previous: Option<Retained<NSRunningApplication>>,
}

impl Tray {
    /// Opens the tray under the menu bar, right-aligned to `anchor_x`
    /// (Cocoa coordinates), showing `items` as app icons.
    pub fn open(
        mtm: MainThreadMarker,
        items: Vec<MenuItem>,
        icons: &mut Icons,
        anchor_x: f64,
    ) -> anyhow::Result<Tray> {
        let screen = NSScreen::mainScreen(mtm).ok_or_else(|| anyhow::anyhow!("no screen"))?;
        let sf = screen.frame();
        let mb = menu_bar_height(&screen);
        let w = ((items.len().max(1) as f64) * 32.0 + 12.0).max(140.0);
        let h = 54.0;
        let x = (anchor_x - w).clamp(sf.origin.x + 4.0, sf.origin.x + sf.size.width - w - 4.0);
        let y = sf.origin.y + sf.size.height - mb - h - 4.0;
        let frame = rect(x, y, w, h);

        let win = TrayWindow::new()?;
        let rows: Vec<TrayItem> = items
            .iter()
            .map(|i| {
                let icon = icons.get(i);
                TrayItem {
                    name: i.name.clone().into(),
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                }
            })
            .collect();
        win.set_items(ModelRc::from(Rc::new(VecModel::from(rows))));
        win.on_clicked(|i| enqueue(Action::TrayClicked(i as usize)));
        place(mtm, win.window(), frame);
        let previous = NSWorkspace::sharedWorkspace().frontmostApplication();
        win.show()?;
        let mut tray = Tray {
            win,
            items,
            left_at: None,
            frame,
            configured: false,
            previous,
        };
        tray.configure();
        Ok(tray)
    }

    /// Sets what Slint can't: the level, and showing on every Space.
    pub fn configure(&mut self) {
        if self.configured {
            return;
        }
        if let Some(ns) = ns_window(self.win.window()) {
            ns.setLevel(26);
            ns.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            ns.setFrame_display(self.frame, true);
            self.configured = true;
        }
    }

    pub fn frame(&self) -> NSRect {
        self.frame
    }

    pub fn close(&self) {
        let _ = self.win.hide();
    }

    /// Gives the focus back to the app that had it before the tray opened.
    pub fn restore_focus(&self) {
        if let Some(p) = &self.previous {
            #[allow(deprecated)]
            p.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
        }
    }
}

// ---------------------------------------------------------------------------
// Quick Search
// ---------------------------------------------------------------------------

pub struct Search {
    win: SearchWindow,
    pub hits: Vec<ItemId>,
    model: Rc<VecModel<Hit>>,
}

impl Search {
    pub fn open(mtm: MainThreadMarker, initial: &str) -> anyhow::Result<Search> {
        let win = SearchWindow::new()?;
        let model = Rc::new(VecModel::default());
        win.set_hits(ModelRc::from(model.clone()));
        win.set_initial(initial.into());
        win.on_edited(|q| enqueue(Action::SearchQuery(q.to_string())));
        win.on_submit(|i| enqueue(Action::SearchSubmit(i.max(0) as usize)));
        win.on_cancel(|| enqueue(Action::SearchClose));
        if let Some(screen) = NSScreen::mainScreen(mtm) {
            let sf = screen.frame();
            let (w, h) = (460.0, 330.0);
            place(
                mtm,
                win.window(),
                rect(
                    sf.origin.x + (sf.size.width - w) / 2.0,
                    sf.origin.y + sf.size.height * 0.55,
                    w,
                    h,
                ),
            );
        }
        win.show()?;
        activate(win.window());
        Ok(Search {
            win,
            hits: vec![],
            model,
        })
    }

    pub fn is_visible(&self) -> bool {
        self.win.window().is_visible()
    }

    pub fn set_hits(&mut self, hits: Vec<(ItemId, Hit)>) {
        let (ids, rows): (Vec<_>, Vec<_>) = hits.into_iter().unzip();
        self.hits = ids;
        self.model.set_vec(rows);
        self.win.set_selected(0);
    }

    pub fn close(&self) {
        let _ = self.win.hide();
    }
}

// ---------------------------------------------------------------------------
// Menu bar tint
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Overlay {
    windows: Vec<(OverlayWindow, NSRect, bool)>,
}

impl Overlay {
    /// Draws `a` behind the menu bar on every screen, or removes it.
    pub fn apply(&mut self, mtm: MainThreadMarker, a: &Appearance, menu_bar_autohides: bool) {
        for (w, _, _) in self.windows.drain(..) {
            let _ = w.hide();
        }
        if !a.enabled || menu_bar_autohides || (a.fill == Fill::None && a.border.is_none()) {
            return;
        }
        for screen in NSScreen::screens(mtm).iter() {
            let sf = screen.frame();
            let mb = menu_bar_height(&screen);
            let frame = rect(
                sf.origin.x,
                sf.origin.y + sf.size.height - mb,
                sf.size.width,
                mb,
            );
            let Ok(w) = OverlayWindow::new() else {
                continue;
            };
            match &a.fill {
                Fill::None => w.set_fill(0),
                Fill::Solid { color: c } => {
                    w.set_fill(1);
                    w.set_c1(color(*c));
                }
                Fill::Gradient { stops, angle } => {
                    w.set_fill(2);
                    let first = stops
                        .first()
                        .map(|s| s.1)
                        .unwrap_or(Rgba(0.0, 0.0, 0.0, 0.0));
                    let last = stops.last().map(|s| s.1).unwrap_or(first);
                    w.set_c1(color(first));
                    w.set_c2(color(last));
                    w.set_angle(*angle as f32);
                }
            }
            w.set_pill(a.shape == BarShape::Pill);
            w.set_radius(a.corner_radius as f32);
            w.set_margin(a.margin as f32);
            if let Some((c, width)) = a.border {
                w.set_border(true);
                w.set_border_color(color(c));
                w.set_border_width(width as f32);
            }
            w.set_shadow(a.shadow);
            place(mtm, w.window(), frame);
            if w.show().is_ok() {
                self.windows.push((w, frame, false));
            }
        }
        self.configure();
    }

    /// Just below the menu bar's own level, on every Space, and never in the
    /// way of a click.
    pub fn configure(&mut self) {
        for (w, frame, done) in self.windows.iter_mut().filter(|(_, _, d)| !*d) {
            if let Some(ns) = ns_window(w.window()) {
                ns.setLevel(23);
                ns.setIgnoresMouseEvents(true);
                ns.setHasShadow(false);
                ns.setCollectionBehavior(
                    NSWindowCollectionBehavior::CanJoinAllSpaces
                        | NSWindowCollectionBehavior::Stationary
                        | NSWindowCollectionBehavior::IgnoresCycle,
                );
                ns.setFrame_display(*frame, true);
                ns.orderFrontRegardless();
                *done = true;
            }
        }
    }
}

/// Saves PNGs of the tray and Quick Search with sample rows into `dir`,
/// then quits. A development aid: `Stowaway --snapshot-panels <dir>`.
pub fn snapshot_panels(dir: std::path::PathBuf) -> anyhow::Result<()> {
    let finder = app_icon(std::process::id() as i32);
    let rows = ["Dropbox", "Zoom", "1Password", "Bluetooth"];
    let tray = TrayWindow::new()?;
    tray.set_items(ModelRc::from(Rc::new(VecModel::from(
        rows.iter()
            .map(|n| TrayItem {
                name: (*n).into(),
                has_icon: finder.is_some(),
                icon: finder.clone().unwrap_or_default(),
            })
            .collect::<Vec<_>>(),
    ))));
    tray.window()
        .set_size(LogicalSize::new(4.0 * 32.0 + 12.0 + 20.0, 54.0));
    tray.show()?;
    let search = SearchWindow::new()?;
    search.set_initial("zo".into());
    search.set_hits(ModelRc::from(Rc::new(VecModel::from(
        rows.iter()
            .map(|n| Hit {
                name: (*n).into(),
                sub: format!("com.example.{}", n.to_lowercase()).into(),
                section: "Hidden".into(),
                has_icon: finder.is_some(),
                icon: finder.clone().unwrap_or_default(),
            })
            .collect::<Vec<_>>(),
    ))));
    search.window().set_size(LogicalSize::new(460.0, 330.0));
    search.show()?;
    let save = move |w: &slint::Window, name: &str| {
        if let Ok(buf) = w.take_snapshot() {
            if let Some(img) =
                image::RgbaImage::from_raw(buf.width(), buf.height(), buf.as_bytes().to_vec())
            {
                let _ = img.save(dir.join(name));
            }
        }
    };
    slint::Timer::single_shot(std::time::Duration::from_millis(1200), move || {
        save(tray.window(), "tray.png");
        save(search.window(), "search.png");
        let _ = slint::quit_event_loop();
    });
    Ok(())
}
