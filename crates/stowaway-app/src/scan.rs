//! Finding menu bar items: status windows from the window server, plus names
//! and identifiers from each app's Accessibility "extras" menu bar.

use crate::ffi::{self, Ax, WindowInfo};
use objc2_app_kit::NSRunningApplication;
use std::collections::HashMap;
use stowaway_core::model::{sort_left_to_right, ItemId, ItemKind, MenuItem, Rect};

/// Our own status items and where they are, in global top-left coordinates.
/// Kept up to date by the main thread, which owns the status items.
pub type OwnWindows = std::sync::Arc<std::sync::Mutex<Vec<(ItemId, Rect)>>>;

struct AxItem {
    frame: Rect,
    role: Option<String>,
    title: Option<String>,
    description: Option<String>,
    identifier: Option<String>,
    el: Ax,
}

fn ax_items(pid: i32) -> Vec<AxItem> {
    let app = Ax::app(pid);
    let mut out = vec![];
    for bar in app.children("AXExtrasMenuBar") {
        for child in bar.children("AXChildren") {
            let Some((p, s)) = child.frame() else {
                continue;
            };
            let role = child.string("AXRole");
            // macOS 27 wraps each system item in an unlabelled group; the
            // labels and the pressable element are on the item inside.
            let el = if role.as_deref() == Some("AXGroup")
                && child.string("AXIdentifier").is_none()
                && child.string("AXDescription").is_none()
            {
                child
                    .children("AXChildren")
                    .into_iter()
                    .find(|c| c.string("AXRole").as_deref() == Some("AXMenuBarItem"))
                    .unwrap_or(child)
            } else {
                child
            };
            out.push(AxItem {
                frame: Rect::new(p.x, p.y, s.width, s.height),
                role,
                title: el.string("AXTitle"),
                description: el.string("AXDescription").or_else(|| el.string("AXHelp")),
                identifier: el.string("AXIdentifier"),
                el,
            });
        }
    }
    out
}

/// Bundle id and display name for a process, cached by pid.
#[derive(Default)]
pub struct AppNames(HashMap<i32, (String, String)>);

impl AppNames {
    pub fn get(&mut self, pid: i32, fallback: &str) -> (String, String) {
        self.0
            .entry(pid)
            .or_insert_with(|| unsafe {
                match NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
                    Some(app) => (
                        app.bundleIdentifier()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| fallback.to_string()),
                        app.localizedName()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| fallback.to_string()),
                    ),
                    None => (fallback.to_string(), fallback.to_string()),
                }
            })
            .clone()
    }

    pub fn forget_dead(&mut self, live: &[i32]) {
        self.0.retain(|pid, _| live.contains(pid));
    }
}

/// One item as found: frame, label, Accessibility identifier, window number.
type Entry = (Rect, Option<String>, Option<String>, Option<u32>);

pub struct Scan {
    pub items: Vec<MenuItem>,
    /// macOS's own hidden-items button, when the system has one (macOS 27):
    /// whether its hidden items are showing.
    pub hider_open: Option<bool>,
}

const MENU_BAR_AGENT: &str = "com.apple.MenuBarAgent";

/// Finds macOS's hidden-items button: a plain button in the agent's extras bar.
fn find_hider(ax: &[AxItem]) -> Option<&AxItem> {
    ax.iter()
        .find(|a| a.role.as_deref() == Some("AXButton") && a.identifier.is_none())
}

/// Whether macOS is showing its hidden items. Its button reads "Hide…" while
/// they show; in other languages, hidden items parked under the button give
/// it away.
fn hider_open(frame: Rect, description: Option<&str>, others: &[Rect]) -> bool {
    match description {
        Some(d) if d.starts_with("Hide") => true,
        Some(d) if d.starts_with("Show") => false,
        _ => !others
            .iter()
            .any(|r| r.x < frame.max_x() && r.max_x() > frame.x),
    }
}

/// macOS's hidden-items button on its own, read straight from Accessibility:
/// where it is and whether its items are showing.
pub fn system_hider() -> Option<(Rect, bool)> {
    let pid = objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(
        &objc2_foundation::NSString::from_str(MENU_BAR_AGENT),
    )
    .iter()
    .next()?
    .processIdentifier();
    let ax = ax_items(pid);
    let h = find_hider(&ax)?;
    let others: Vec<Rect> = ax
        .iter()
        .filter(|a| !std::ptr::eq(*a, h))
        .map(|a| a.frame)
        .collect();
    Some((
        h.frame,
        hider_open(h.frame, h.description.as_deref(), &others),
    ))
}

/// Finds every menu bar item.
///
/// Up to macOS 15 each status item is a window of its own at the status
/// window level. From macOS 26 a system agent draws them all, so the frames
/// come from each app's Accessibility "extras" menu bar instead. Both are
/// tried; window ids are attached when they exist.
pub fn scan(own: &OwnWindows, names: &mut AppNames) -> Scan {
    let me = std::process::id() as i32;
    let windows: Vec<WindowInfo> = ffi::window_list(false)
        .into_iter()
        .filter(|w| w.layer == ffi::kCGStatusWindowLevel && w.w > 0.0 && w.h > 0.0 && w.w < 400.0)
        .collect();

    let mut items = vec![];
    for (id, frame) in own.lock().map(|g| g.clone()).unwrap_or_default() {
        items.push(MenuItem {
            name: id.0.rsplit('/').next().unwrap_or("").to_string(),
            subtitle: "Stowaway".into(),
            bundle_id: "stowaway".into(),
            pid: me,
            window_id: None,
            frame,
            kind: ItemKind::Control,
            unmovable_reason: None,
            id,
        });
    }

    let mut hider: Option<Rect> = None;
    let mut hider_label: Option<String> = None;
    let mut pids: Vec<i32> = running_pids();
    for w in &windows {
        if !pids.contains(&w.pid) {
            pids.push(w.pid);
        }
    }
    names.forget_dead(&pids);
    for pid in pids {
        if pid == me {
            continue;
        }
        let ax = ax_items(pid);
        let wins: Vec<&WindowInfo> = windows.iter().filter(|w| w.pid == pid).collect();
        if ax.is_empty() && wins.is_empty() {
            continue;
        }
        let fallback = wins.first().map(|w| w.owner.clone()).unwrap_or_default();
        let (bundle, app_name) = names.get(pid, &fallback);
        let system = bundle.starts_with("com.apple.");
        let agent = bundle == MENU_BAR_AGENT;
        let hider_frame = if agent {
            find_hider(&ax).map(|h| h.frame)
        } else {
            None
        };
        // Prefer AX entries; fall back to bare windows when AX has nothing.
        let mut entries: Vec<Entry> = if !ax.is_empty() {
            ax.iter()
                .map(|a| {
                    if Some(a.frame) == hider_frame {
                        hider = Some(a.frame);
                        hider_label = a.description.clone();
                        // A fixed id, whatever it says right now.
                        return (
                            a.frame,
                            a.description.clone(),
                            Some("hidden-items-button".into()),
                            None,
                        );
                    }
                    let wid = wins
                        .iter()
                        .find(|w| Rect::new(w.x, w.y, w.w, w.h).approx_eq(&a.frame, 5.0))
                        .map(|w| w.number);
                    (
                        a.frame,
                        a.description.clone().or_else(|| a.title.clone()),
                        a.identifier.clone(),
                        wid,
                    )
                })
                .collect()
        } else {
            wins.iter()
                .map(|w| {
                    (
                        Rect::new(w.x, w.y, w.w, w.h),
                        (!w.title.is_empty()).then(|| w.title.clone()),
                        None,
                        Some(w.number),
                    )
                })
                .collect()
        };
        entries.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        // Unlabelled items are numbered among themselves, so a labelled one
        // coming or going doesn't renumber them.
        let unlabelled = entries
            .iter()
            .filter(|e| e.2.is_none() && e.1.is_none())
            .count();
        let mut nth = 0;
        let single = entries.len() == 1;
        for (frame, label, identifier, wid) in entries.into_iter() {
            // An app's only item is named by the app alone: some labels change
            // all the time (a countdown, a speed), and the id must not.
            let named = if single && identifier.is_none() {
                None
            } else {
                label.clone()
            };
            let disc = identifier.or(named).unwrap_or_else(|| {
                nth += 1;
                if unlabelled > 1 {
                    format!("item{}", nth - 1)
                } else {
                    String::new()
                }
            });
            let id = ItemId::new(&bundle, &disc);
            let lower = disc.to_lowercase();
            let is_hider = Some(frame) == hider_frame;
            let pinned = (bundle == "com.apple.controlcenter"
                && (lower.contains("clock") || lower.contains("bentobox")))
                || (agent
                    && (lower.ends_with("menuextra.clock")
                        || lower.ends_with("menuextra.controlcenter")));
            items.push(MenuItem {
                name: label.clone().unwrap_or_else(|| app_name.clone()),
                subtitle: if label.is_some() {
                    app_name.clone()
                } else {
                    String::new()
                },
                bundle_id: bundle.clone(),
                pid,
                window_id: wid,
                frame,
                kind: if system {
                    ItemKind::System
                } else {
                    ItemKind::App
                },
                unmovable_reason: if is_hider {
                    Some("this is macOS's own button for hidden items".to_string())
                } else {
                    pinned.then(|| "macOS keeps this item at the right edge".to_string())
                },
                id,
            });
        }
    }
    sort_left_to_right(&mut items);
    dedupe_ids(&mut items);
    let hider_open = hider.map(|h| {
        let others: Vec<Rect> = items
            .iter()
            .filter(|i| i.frame != h && i.frame.y < 40.0)
            .map(|i| i.frame)
            .collect();
        self::hider_open(h, hider_label.as_deref(), &others)
    });
    Scan { items, hider_open }
}

fn running_pids() -> Vec<i32> {
    objc2_app_kit::NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .map(|a| a.processIdentifier())
        .filter(|p| *p > 0)
        .collect()
}

/// Two items of one app with the same label get `#2`, `#3`… so ids stay unique.
fn dedupe_ids(items: &mut [MenuItem]) {
    let mut seen: HashMap<ItemId, usize> = HashMap::new();
    for it in items.iter_mut() {
        let n = seen.entry(it.id.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            it.id = ItemId(format!("{}#{}", it.id.0, n));
        }
    }
}

/// Presses an item through Accessibility. Returns false if it could not.
pub fn ax_press(item: &MenuItem) -> bool {
    ax_items(item.pid)
        .into_iter()
        .find(|a| a.frame.approx_eq(&item.frame, 5.0))
        .is_some_and(|a| a.el.press())
}

/// Whether any menu is open (a pop-up menu window is on screen).
pub fn menu_open() -> bool {
    ffi::window_list(true)
        .iter()
        .any(|w| w.layer == ffi::kCGPopUpMenuWindowLevel)
}

/// The right edge of the frontmost app's own menus, in global coordinates.
pub fn app_menu_right_edge(pid: i32) -> Option<f64> {
    let app = Ax::app(pid);
    let bar = app.children("AXMenuBar").into_iter().next()?;
    bar.children("AXChildren")
        .iter()
        .filter_map(|c| c.frame())
        .map(|(p, s)| p.x + s.width)
        .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
}
