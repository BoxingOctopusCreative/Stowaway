//! The app controller: owns the configuration, the status items and the
//! reveal state, and turns every input (clicks, hotkeys, the mouse,
//! triggers, CLI and URL commands) into changes to the menu bar.

use crate::scan::{self, AppNames, OwnWindows};
use crate::server::Request;
use crate::ui::{self, Overlay, Search, Tray};
use crate::{hotkeys, logf, mover, system};

#[path = "settings.rs"]
mod settings;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSEventModifierFlags, NSEventType, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSWorkspace,
};
use objc2_foundation::{MainThreadMarker, NSString};
use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Instant;
use stowaway_core::automation::{Click, Command, ItemDetails, Response};
use stowaway_core::config::{Config, Layout, RevealStyle};
use stowaway_core::hotkey::Hotkey;
use stowaway_core::layout::{
    self as lay, CONTROL, DIVIDER_ALWAYS, DIVIDER_FOCUS, DIVIDER_HIDDEN, SYSTEM_HIDER,
};
use stowaway_core::model::{ItemId, MenuItem, Rect, Section};
use stowaway_core::profiles::{self, Overrides};
use stowaway_core::search;
use stowaway_core::triggers::{Condition, Effect, Engine};
use stowaway_core::visibility::{Reveal, Visibility, USER_OWNER};

const COLLAPSED: f64 = 10_000.0;
const DIVIDER_WIDTH: f64 = 14.0;

// ---------------------------------------------------------------------------
// Objective-C target for AppKit callbacks
// ---------------------------------------------------------------------------

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "StowawayTarget"]
    pub struct Target;

    impl Target {
        #[unsafe(method(controlClicked:))]
        fn control_clicked(&self, _sender: Option<&AnyObject>) {
            let mtm = self.mtm();
            let app = NSApplication::sharedApplication(mtm);
            let (right, option) = match app.currentEvent() {
                Some(e) => {
                    let flags = e.modifierFlags();
                    let ty = e.r#type();
                    (
                        ty == NSEventType::RightMouseUp
                            || ty == NSEventType::RightMouseDown
                            || flags.contains(NSEventModifierFlags::Control),
                        flags.contains(NSEventModifierFlags::Option),
                    )
                }
                None => (false, false),
            };
            enqueue(Action::ControlClicked { right, option });
        }

        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: Option<&NSMenuItem>) {
            if let Some(s) = sender {
                enqueue(Action::Menu(s.tag()));
            }
        }

        #[unsafe(method(groupClicked:))]
        fn group_clicked(&self, sender: Option<&AnyObject>) {
            if let Some(s) = sender {
                let tag: isize = unsafe { msg_send![s, tag] };
                enqueue(Action::Group(tag as usize));
            }
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            enqueue(Action::OpenSettings);
        }

        #[unsafe(method(handleURL:withReply:))]
        fn handle_url(&self, event: Option<&AnyObject>, _reply: Option<&AnyObject>) {
            let Some(event) = event else { return };
            let url: Option<String> = unsafe {
                let desc: *const AnyObject =
                    msg_send![event, paramDescriptorForKeyword: crate::ffi::kEventParamDirectObject];
                desc.as_ref().and_then(|d| {
                    let s: Option<Retained<NSString>> = msg_send![d, stringValue];
                    s.map(|s| s.to_string())
                })
            };
            if let Some(url) = url {
                enqueue(Action::Url(url));
            }
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

// ---------------------------------------------------------------------------
// Action queue
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum Action {
    ControlClicked {
        right: bool,
        option: bool,
    },
    Menu(isize),
    Group(usize),
    TrayClicked(usize),
    SearchQuery(String),
    /// The chosen row of the search results.
    SearchSubmit(usize),
    SearchClose,
    Url(String),
    /// Global mouse events, in CoreGraphics coordinates.
    MouseMoved(f64, f64),
    MouseDown(f64, f64),
    Scroll(f64, f64, f64),
    Tick,
    OpenSettings,
    /// Something happened in the settings window.
    Settings(settings::Msg),
}

/// UI that runs a nested event loop, so it must run after the app is no
/// longer borrowed.
enum Deferred {
    PopUp(Retained<NSStatusItem>, Retained<NSMenu>),
    /// Save panels run a nested event loop.
    ExportFile,
    ImportFile,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Action>> = const { RefCell::new(VecDeque::new()) };
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub fn enqueue(a: Action) {
    QUEUE.with(|q| q.borrow_mut().push_back(a));
    pump();
}

/// Processes queued actions. Safe to call re-entrantly: if the app is busy,
/// the actions stay queued and are picked up when it is done.
pub fn pump() {
    loop {
        let mut deferred = vec![];
        let progressed = APP.with(|cell| {
            let Ok(mut guard) = cell.try_borrow_mut() else {
                return false;
            };
            let Some(app) = guard.as_mut() else {
                return false;
            };
            let mut any = false;
            for f in hotkeys::take_fired() {
                app.on_hotkey(f, &mut deferred);
                any = true;
            }
            while let Some(a) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
                app.handle(a, &mut deferred);
                any = true;
            }
            any
        });
        for d in deferred {
            run_deferred(d);
        }
        if !progressed {
            break;
        }
    }
}

fn run_deferred(d: Deferred) {
    match d {
        Deferred::ExportFile => {
            let mtm = MainThreadMarker::new().expect("main thread");
            let panel = objc2_app_kit::NSSavePanel::savePanel(mtm);
            panel.setNameFieldStringValue(&NSString::from_str("Stowaway.stowawayconfig"));
            if panel.runModal() == 1 {
                if let Some(path) = panel.URL().and_then(|u| u.path()) {
                    with_app(|app| {
                        let r = serde_json::to_vec_pretty(&app.cfg)
                            .map_err(anyhow::Error::from)
                            .and_then(|b| std::fs::write(path.to_string(), b).map_err(Into::into));
                        let msg = match r {
                            Ok(()) => format!("Exported to {path}."),
                            Err(e) => format!("Couldn't save: {e}"),
                        };
                        app.settings_toast(&msg);
                    });
                }
            }
        }
        Deferred::ImportFile => {
            let mtm = MainThreadMarker::new().expect("main thread");
            let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
            panel.setCanChooseDirectories(false);
            panel.setAllowsMultipleSelection(false);
            if panel.runModal() == 1 {
                let path = panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| p.to_string())
                    .unwrap_or_default();
                let parsed = std::fs::read_to_string(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|t| Ok(serde_json::from_str::<serde_json::Value>(&t)?));
                with_app(|app| {
                    let msg = match parsed {
                        Ok(v) => match app.run_command(Command::Import { config: v }) {
                            Response::Error { message } => message,
                            _ => "Imported. Imported triggers stay off until you turn them on."
                                .to_string(),
                        },
                        Err(e) => format!("Couldn't read {path}: {e}"),
                    };
                    app.settings_reload();
                    app.settings_toast(&msg);
                });
            }
        }
        Deferred::PopUp(item, menu) => {
            #[allow(deprecated)]
            item.popUpStatusItemMenu(&menu);
        }
    }
}

/// Opens the settings window and saves each page as a PNG; see
/// `settings::snapshot_pages`.
pub fn snapshot_settings(dir: std::path::PathBuf, dark: bool) {
    let win = with_app(|app| {
        app.open_settings();
        app.settings.as_ref().map(|s| s.handle())
    })
    .flatten();
    match win {
        Some(w) => settings::snapshot_pages(w, dir, dark),
        None => logf!("snapshot: no settings window"),
    }
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut g| g.as_mut().map(f))
    })
}

// ---------------------------------------------------------------------------
// The app
// ---------------------------------------------------------------------------

/// What a menu entry does.
#[derive(Clone)]
enum MenuCmd {
    Cmd(Command),
    SaveProfilePrompt,
    OpenLog,
    Arrange,
    OpenSettings,
}

/// What a registered hotkey does.
#[derive(Clone)]
enum HotkeyCmd {
    Cmd(Command),
}

struct Bar {
    control: Retained<NSStatusItem>,
    div_hidden: Retained<NSStatusItem>,
    div_always: Retained<NSStatusItem>,
    div_focus: Retained<NSStatusItem>,
    extras: Vec<(ItemId, Retained<NSStatusItem>)>,
}

pub struct App {
    mtm: MainThreadMarker,
    cfg: Config,
    target: Retained<Target>,
    bar: Bar,
    vis: Visibility,
    items: Vec<MenuItem>,
    names: AppNames,
    clock: Instant,
    last_scan: f64,
    last_trigger: f64,
    last_overflow: f64,
    engine: Engine,
    overrides: Overrides,
    scripts: system::ScriptRunner,
    requests: Receiver<Request>,
    hotkey_cmds: Vec<HotkeyCmd>,
    menu_cmds: Vec<MenuCmd>,
    arranging: Option<(Receiver<anyhow::Result<usize>>, f64)>,
    pending_clicks: Vec<(f64, ItemId, Click)>,
    hover_since: Option<f64>,
    front_menu_edge: f64,
    overflowed: Vec<ItemId>,
    tray: Option<Tray>,
    search: Option<Search>,
    overlay: Overlay,
    applied_lengths: (f64, f64, f64),
    last_error: Option<String>,
    own: OwnWindows,
    settings: Option<settings::Settings>,
    icons: ui::Icons,
    /// A layout change arrived while arranging; arrange again afterwards.
    rearrange_pending: bool,
    /// macOS's own hidden-items button (macOS 27), if the bar has one:
    /// whether its items are showing, as of the last scan.
    hider_open: Option<bool>,
    /// What we last asked macOS's button for, so that we only click it when
    /// Stowaway's own wish changes and leave the user's clicks alone.
    applied_reveal: Option<bool>,
    /// Whether our dividers are on the bar (not with macOS's button).
    dividers_shown: Option<bool>,
    /// The control item was found in macOS's hidden group and moved out once.
    control_placed: bool,
    /// CLI callers waiting for the current arrangement to finish.
    arrange_waiters: Vec<Sender<Response>>,
    /// The layout before a `move`, put back if the move can't be made.
    arrange_undo: Option<Layout>,
}

fn status_item(mtm: MainThreadMarker, autosave: &str, length: f64) -> Retained<NSStatusItem> {
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(length);
    item.setAutosaveName(Some(&NSString::from_str(autosave)));
    let _ = mtm;
    item
}

fn symbol(name: &str, desc: &str) -> Option<Retained<NSImage>> {
    let img = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(desc)),
    )?;
    img.setTemplate(true);
    Some(img)
}

impl App {
    pub fn start(mtm: MainThreadMarker, requests: Receiver<Request>) {
        let cfg = match Config::load() {
            Ok(c) => c,
            Err(e) => {
                logf!("config unreadable, using defaults: {e:#}");
                Config::default()
            }
        };
        let target = Target::new(mtm);

        // Created right to left: the first one ends up rightmost.
        let control = status_item(mtm, "stowaway.control", -1.0);
        let div_hidden = status_item(mtm, "stowaway.divider.hidden", DIVIDER_WIDTH);
        let div_always = status_item(mtm, "stowaway.divider.always", DIVIDER_WIDTH);
        let div_focus = status_item(mtm, "stowaway.divider.focus", 0.0);
        if let Some(b) = control.button(mtm) {
            b.setImage(symbol("chevron.left.2", "Stowaway").as_deref());
            unsafe {
                b.setTarget(Some(&target));
                b.setAction(Some(sel!(controlClicked:)));
            }
            b.sendActionOn(
                objc2_app_kit::NSEventMask::LeftMouseUp | objc2_app_kit::NSEventMask::RightMouseUp,
            );
            b.setToolTip(Some(&NSString::from_str(
                "Click to show hidden items · ⌥-click for all · right-click for the menu",
            )));
        }
        for (d, sym) in [
            (&div_hidden, "poweron"),
            (&div_always, "poweron"),
            (&div_focus, "circle.dotted"),
        ] {
            if let Some(b) = d.button(mtm) {
                b.setImage(symbol(sym, "divider").as_deref());
                b.setAlphaValue(0.45);
            }
        }

        let mut app = App {
            mtm,
            cfg,
            target,
            bar: Bar {
                control,
                div_hidden,
                div_always,
                div_focus,
                extras: vec![],
            },
            vis: Visibility::default(),
            items: vec![],
            names: AppNames::default(),
            clock: Instant::now(),
            last_scan: -100.0,
            last_trigger: -100.0,
            last_overflow: -100.0,
            engine: Engine::default(),
            overrides: Overrides::default(),
            scripts: system::ScriptRunner::default(),
            requests,
            hotkey_cmds: vec![],
            menu_cmds: vec![],
            arranging: None,
            pending_clicks: vec![],
            hover_since: None,
            front_menu_edge: 0.0,
            overflowed: vec![],
            tray: None,
            search: None,
            overlay: Overlay::default(),
            applied_lengths: (-1.0, -1.0, -1.0),
            last_error: None,
            own: OwnWindows::default(),
            settings: None,
            icons: Default::default(),
            rearrange_pending: false,
            hider_open: None,
            applied_reveal: None,
            dividers_shown: None,
            control_placed: false,
            arrange_waiters: vec![],
            arrange_undo: None,
        };
        app.reload_extras();
        app.apply_settings();
        app.rescan();
        if let Some(p) = app.cfg.general.launch_profile.clone() {
            if let Err(e) = app.apply_profile(&p) {
                logf!("launch profile: {e:#}");
            }
        }
        app.sync_bar();
        APP.with(|cell| *cell.borrow_mut() = Some(app));
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    fn autohide(&self) -> Option<f64> {
        self.cfg
            .general
            .autohide
            .then_some(self.cfg.general.autohide_delay)
    }

    // -- configuration -----------------------------------------------------

    /// Spacers and groups are extra status items of our own.
    fn reload_extras(&mut self) {
        let bar = NSStatusBar::systemStatusBar();
        for (_, it) in self.bar.extras.drain(..) {
            bar.removeStatusItem(&it);
        }
        for s in &self.cfg.spacers {
            let it = status_item(
                self.mtm,
                &format!("stowaway.spacer.{}", s.id),
                s.width.max(1.0),
            );
            self.bar
                .extras
                .push((ItemId(format!("stowaway.spacer/{}", s.id)), it));
        }
        for (i, g) in self.cfg.groups.iter().enumerate() {
            let it = status_item(self.mtm, &format!("stowaway.group.{}", g.id), -1.0);
            if let Some(b) = it.button(self.mtm) {
                b.setImage(symbol(&g.symbol, &g.name).as_deref());
                b.setToolTip(Some(&NSString::from_str(&g.name)));
                b.setTag(i as isize);
                unsafe {
                    b.setTarget(Some(&self.target));
                    b.setAction(Some(sel!(groupClicked:)));
                }
            }
            self.bar
                .extras
                .push((ItemId(format!("stowaway.group/{}", g.id)), it));
        }
    }

    fn apply_settings(&mut self) {
        self.apply_settings_with(true);
    }

    /// `redraw_tint` rebuilds the menu bar tint, which flickers, so it's
    /// only done when the appearance changed.
    fn apply_settings_with(&mut self, redraw_tint: bool) {
        self.bar
            .control
            .setVisible(!self.cfg.general.hide_control_item);
        self.register_hotkeys();
        if !redraw_tint {
            self.apply_spacing();
            return;
        }
        let autohides = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "NSGlobalDomain", "_HIHideMenuBar"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
            .unwrap_or(false);
        self.overlay
            .apply(self.mtm, &self.cfg.appearance, autohides);
        self.apply_spacing();
    }

    fn apply_spacing(&self) {
        if let Some(sp) = self.cfg.general.item_spacing {
            for key in ["NSStatusItemSpacing", "NSStatusItemSelectionPadding"] {
                let _ = std::process::Command::new("/usr/bin/defaults")
                    .args([
                        "-currentHost",
                        "write",
                        "-globalDomain",
                        key,
                        "-int",
                        &sp.to_string(),
                    ])
                    .status();
            }
        }
    }

    fn register_hotkeys(&mut self) {
        let h = &self.cfg.hotkeys;
        let mut list: Vec<(String, HotkeyCmd)> = vec![];
        let mut add = |k: &Option<String>, c: Command| {
            if let Some(k) = k {
                list.push((k.clone(), HotkeyCmd::Cmd(c)));
            }
        };
        add(&h.toggle_hidden, Command::Toggle);
        add(&h.toggle_always_hidden, Command::ToggleAlwaysHidden);
        add(&h.show_all, Command::ShowAll);
        add(&h.search, Command::Search { query: None });
        add(&h.focus, Command::Focus { on: None });
        add(&h.tray, Command::Tray { on: None });
        for (k, item) in &h.items {
            list.push((
                k.clone(),
                HotkeyCmd::Cmd(Command::Activate { item: item.clone() }),
            ));
        }
        for p in &self.cfg.profiles {
            if let Some(k) = &p.hotkey {
                list.push((
                    k.clone(),
                    HotkeyCmd::Cmd(Command::ApplyProfile {
                        name: p.name.clone(),
                    }),
                ));
            }
        }
        let mut parsed = vec![];
        self.hotkey_cmds.clear();
        for (k, c) in list {
            match Hotkey::parse(&k) {
                Ok(hk) => {
                    parsed.push((k, hk));
                    self.hotkey_cmds.push(c);
                }
                Err(e) => logf!("hotkey {k:?}: {e}"),
            }
        }
        for f in hotkeys::register(&parsed) {
            logf!("hotkey not registered: {f}");
        }
    }

    fn save(&mut self) {
        // Edits made while a trigger overrides the profile are kept in memory
        // only, so the override never overwrites the user's own layout.
        if self.overrides.is_overriding() {
            return;
        }
        if let Err(e) = self.cfg.save() {
            logf!("saving config: {e:#}");
        }
    }

    // -- scanning and the physical bar ------------------------------------

    /// Our own status items' frames, converted to global top-left coordinates.
    fn own_frames(&self) -> Vec<(ItemId, Rect)> {
        let ph = ui::primary_height(self.mtm);
        let mut out = vec![];
        let mut add = |item: &NSStatusItem, id: &str| {
            if !item.isVisible() {
                return;
            }
            if let Some(w) = item.button(self.mtm).and_then(|b| b.window()) {
                let f = w.frame();
                if f.size.width > 0.0 {
                    out.push((
                        ItemId(id.into()),
                        Rect::new(
                            f.origin.x,
                            ph - f.origin.y - f.size.height,
                            f.size.width,
                            f.size.height,
                        ),
                    ));
                }
            }
        };
        add(&self.bar.control, CONTROL);
        add(&self.bar.div_hidden, DIVIDER_HIDDEN);
        add(&self.bar.div_always, DIVIDER_ALWAYS);
        add(&self.bar.div_focus, DIVIDER_FOCUS);
        for (id, it) in &self.bar.extras {
            add(it, &id.0);
        }
        out
    }

    fn refresh_own(&self) {
        if let Ok(mut g) = self.own.lock() {
            *g = self.own_frames();
        }
    }

    fn rescan(&mut self) {
        self.last_scan = self.now();
        self.refresh_own();
        let scanned = scan::scan(&self.own, &mut self.names);
        self.items = scanned.items;
        if scanned.hider_open.is_some() != self.hider_open.is_some() {
            logf!(
                "{}",
                if scanned.hider_open.is_some() {
                    "macOS's own button for hidden items is on the bar; using it instead of Stowaway's dividers"
                } else {
                    "macOS's button for hidden items is gone; using Stowaway's dividers"
                }
            );
        }
        self.hider_open = scanned.hider_open;
        // Only learn sections from the bar when it is fully expanded and
        // stable; while collapsed, hidden items are off screen and their
        // order still says which section they are in.
        if self.arranging.is_none() {
            let observed: Vec<(ItemId, Section)> = lay::observe_sections(&self.items)
                .into_iter()
                .filter(|(id, _)| !self.is_essential(id))
                .collect();
            let fresh = lay::adopt_new_items(&mut self.cfg, &observed);
            if !fresh.is_empty() {
                logf!(
                    "new items: {}",
                    fresh
                        .iter()
                        .map(|i| i.0.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                self.save();
                if self.cfg.general.new_item_section != Section::Shown {
                    self.arrange(self.effective_layout());
                }
            }
        }
        if let Some(front) = NSWorkspace::sharedWorkspace().frontmostApplication() {
            self.front_menu_edge =
                scan::app_menu_right_edge(front.processIdentifier()).unwrap_or(0.0);
        }
        // With macOS's button, new status items start out in its hidden group,
        // our own control included. Bring the control out once per launch.
        // Wait a few seconds after launch: until macOS has placed it, the
        // control's frame says nothing about where it will be.
        if self.system_mode()
            && !self.control_placed
            && self.arranging.is_none()
            && self.now() > 4.0
            && crate::ffi::ax_trusted(false)
        {
            let x = |id: &str| self.items.iter().find(|i| i.id.0 == id).map(|i| i.frame.x);
            if let (Some(c), Some(h)) = (x(CONTROL), x(SYSTEM_HIDER)) {
                self.control_placed = true;
                if c < h + 1.0 {
                    logf!("Stowaway's icon is in macOS's hidden group; moving it next to macOS's button");
                    self.arrange(self.effective_layout());
                }
            }
        }
    }

    /// Whether macOS's own hidden-items button does the hiding (macOS 27).
    fn system_mode(&self) -> bool {
        self.hider_open.is_some()
    }

    fn is_essential(&self, id: &ItemId) -> bool {
        self.items
            .iter()
            .any(|i| &i.id == id && (i.is_focus_essential() || !i.is_movable()))
    }

    /// The authored layout with automatic-overflow items pushed into Hidden.
    fn effective_layout(&self) -> Layout {
        let mut l = self.cfg.layout.clone();
        for (i, id) in self.overflowed.iter().enumerate() {
            l.place(id.clone(), Section::Hidden, Some(i));
        }
        l
    }

    /// Starts rearranging the menu bar to match `layout` on a worker thread.
    fn arrange(&mut self, layout: Layout) {
        if self.arranging.is_some() {
            self.rearrange_pending = true;
            return;
        }
        if !crate::ffi::ax_trusted(false) {
            self.report("Stowaway needs Accessibility access to move menu bar items.");
            return;
        }
        let present: Vec<ItemId> = self
            .items
            .iter()
            .filter(|i| !lay::is_own(&i.id) && !i.is_focus_essential() && i.is_movable())
            .map(|i| i.id.clone())
            .chain(self.bar.extras.iter().map(|(id, _)| id.clone()))
            .collect();
        let target = if self.system_mode() {
            mover::Target::System(layout, present)
        } else {
            mover::Target::Order(lay::desired_order(&layout, &present))
        };
        let own = self.own.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        // Expand everything first so every item is on screen to be dragged.
        self.arranging = Some((rx, self.now()));
        self.sync_bar();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            let _ = tx.send(mover::arrange(&target, &own));
        });
    }

    fn poll_arrange(&mut self) {
        let Some((rx, _)) = &self.arranging else {
            return;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.arranging = None;
                self.finish_arrange(Err(anyhow::anyhow!("the arranging thread stopped")));
            }
            Ok(res) => {
                self.arranging = None;
                self.finish_arrange(res);
                self.sync_bar();
                self.rescan();
                if std::mem::take(&mut self.rearrange_pending) {
                    self.arrange(self.effective_layout());
                }
            }
        }
    }

    /// Logs the outcome of an arrangement, undoes a `move` that couldn't be
    /// made, and answers whoever is waiting.
    fn finish_arrange(&mut self, res: anyhow::Result<usize>) {
        // Ask macOS's button again for whatever Stowaway wants now.
        self.applied_reveal = None;
        let reply = match res {
            Ok(n) => {
                logf!("arranged menu bar with {n} moves");
                self.arrange_undo = None;
                Response::data(serde_json::json!({ "moves": n }))
            }
            Err(e) => {
                let mut msg = format!("Couldn't arrange the menu bar: {e:#}");
                if let Some(prev) = self.arrange_undo.take() {
                    self.cfg.layout = prev;
                    self.save();
                    msg.push_str(". The layout was left as it was.");
                }
                self.report(&msg);
                Response::err(msg)
            }
        };
        // A newer change is still to come; its outcome is the one to report.
        if !self.rearrange_pending {
            for w in self.arrange_waiters.drain(..) {
                let _ = w.send(reply.clone());
            }
        }
    }

    fn report(&mut self, msg: &str) {
        logf!("{msg}");
        self.last_error = Some(msg.to_string());
    }

    /// Makes the status items match the reveal state.
    fn sync_bar(&mut self) {
        let p = self.vis.presentation(&self.cfg.layout);
        let tray = self.tray.is_some();
        let arranging = self.arranging.is_some();
        let system = self.system_mode();
        if self.dividers_shown != Some(!system) {
            // macOS's button does the hiding; our dividers would only sit in
            // its hidden group doing nothing.
            self.dividers_shown = Some(!system);
            for d in [
                &self.bar.div_hidden,
                &self.bar.div_always,
                &self.bar.div_focus,
            ] {
                d.setVisible(!system);
            }
            self.applied_lengths = (-1.0, -1.0, -1.0);
        }
        if system {
            // The mover opens macOS's hidden items itself while arranging.
            if !arranging {
                let want = (p.hidden_visible || p.always_hidden_visible) && !tray;
                if self.applied_reveal != Some(want) {
                    self.applied_reveal = Some(want);
                    if self.hider_open != Some(want)
                        || scan::system_hider().is_some_and(|(_, o)| o != want)
                    {
                        let ok = mover::set_system_hider(want);
                        if ok {
                            self.hider_open = Some(want);
                        } else {
                            logf!("macOS's button for hidden items didn't respond");
                        }
                    }
                }
            }
            if let Some(b) = self.bar.control.button(self.mtm) {
                let name = if p.hidden_visible {
                    "chevron.right.2"
                } else {
                    "chevron.left.2"
                };
                b.setImage(symbol(name, "Stowaway").as_deref());
            }
            return;
        }
        let hidden = if arranging || (p.hidden_visible && !tray) {
            DIVIDER_WIDTH
        } else {
            COLLAPSED
        };
        let always = if arranging || (p.always_hidden_visible && !tray) {
            DIVIDER_WIDTH
        } else {
            COLLAPSED
        };
        let focus = if arranging {
            DIVIDER_WIDTH
        } else if p.focus {
            COLLAPSED
        } else {
            0.0
        };
        if self.applied_lengths != (hidden, always, focus) {
            self.applied_lengths = (hidden, always, focus);
            self.bar.div_hidden.setLength(hidden);
            self.bar.div_always.setLength(always);
            self.bar.div_focus.setLength(focus);
            if let Some(b) = self.bar.control.button(self.mtm) {
                let name = if p.hidden_visible {
                    "chevron.right.2"
                } else {
                    "chevron.left.2"
                };
                b.setImage(symbol(name, "Stowaway").as_deref());
            }
        }
    }

    // -- input -------------------------------------------------------------

    fn handle(&mut self, a: Action, deferred: &mut Vec<Deferred>) {
        match a {
            Action::ControlClicked { right: true, .. } => {
                let menu = self.build_menu();
                deferred.push(Deferred::PopUp(self.bar.control.clone(), menu));
            }
            Action::ControlClicked { option, .. } => {
                let cmd = if option {
                    Command::ToggleAlwaysHidden
                } else {
                    Command::Toggle
                };
                let _ = self.run_command(cmd);
            }
            Action::Menu(tag) => {
                if let Some(c) = self.menu_cmds.get(tag as usize).cloned() {
                    match c {
                        MenuCmd::Cmd(c) => {
                            if let Response::Error { message } = self.run_command(c) {
                                self.report(&message);
                            }
                        }
                        MenuCmd::SaveProfilePrompt => self.settings_new_profile(),
                        MenuCmd::OpenLog => {
                            let home = std::env::var("HOME").unwrap_or_default();
                            let _ = std::process::Command::new("/usr/bin/open")
                                .arg(format!("{home}/Library/Logs/Stowaway.log"))
                                .status();
                        }
                        MenuCmd::Arrange => self.arrange(self.effective_layout()),
                        MenuCmd::OpenSettings => self.open_settings(),
                    }
                }
            }
            Action::Group(i) => {
                if let Some(g) = self.cfg.groups.get(i) {
                    let ids: BTreeSet<ItemId> = g.members.iter().cloned().collect();
                    let owner = format!("group:{}", g.id);
                    let now = self.now();
                    if self.vis.is_held(&owner) {
                        self.vis.release(&owner, now, 0.0);
                    } else {
                        self.vis
                            .reveal(&owner, Reveal::Items(ids), now, self.autohide());
                    }
                }
            }
            Action::TrayClicked(i) => {
                if let Some(item) = self.tray.as_ref().and_then(|t| t.items.get(i).cloned()) {
                    if let Some(t) = self.tray.as_ref() {
                        t.restore_focus();
                    }
                    self.close_tray();
                    self.show_item(&item.id, Click::Left);
                }
            }
            Action::SearchQuery(q) => self.search_query(&q),
            Action::SearchSubmit(i) => {
                let id = self.search.as_ref().and_then(|s| s.hits.get(i).cloned());
                if let Some(s) = self.search.take() {
                    s.close();
                }
                if let Some(id) = id {
                    self.show_item(&id, Click::Left);
                }
            }
            Action::SearchClose => {
                if let Some(s) = self.search.take() {
                    s.close();
                }
            }
            Action::Url(url) => match stowaway_core::automation::parse_url(&url) {
                Ok(c) => {
                    if let Response::Error { message } = self.run_command(c) {
                        self.report(&message);
                    }
                }
                Err(e) => self.report(&format!("{url}: {e}")),
            },
            // Our own posted clicks and drags show up here too; skip them.
            Action::MouseMoved(..) | Action::MouseDown(..) | Action::Scroll(..)
                if self.arranging.is_some() || crate::ffi::posted_recently() => {}
            Action::MouseMoved(x, y) => self.on_mouse_moved(x, y),
            Action::MouseDown(x, y) => {
                if self.cfg.general.show_on_empty_click && self.is_empty_menu_bar_point(x, y) {
                    let _ = self.run_command(Command::Toggle);
                }
            }
            Action::Scroll(x, y, dy) => {
                if self.cfg.general.show_on_scroll && self.in_menu_bar(x, y) && dy.abs() > 0.5 {
                    let now = self.now();
                    if dy > 0.0 {
                        self.vis
                            .reveal(USER_OWNER, Reveal::Hidden, now, self.autohide());
                    } else {
                        self.vis.release(USER_OWNER, now, 0.0);
                    }
                }
            }
            Action::Tick => self.tick(),
            Action::OpenSettings => self.open_settings(),
            Action::Settings(msg) => self.on_settings(msg, deferred),
        }
        self.sync_bar();
    }

    fn on_hotkey(&mut self, id: u32, _deferred: &mut Vec<Deferred>) {
        if let Some(HotkeyCmd::Cmd(c)) = self.hotkey_cmds.get(id as usize).cloned() {
            if let Response::Error { message } = self.run_command(c) {
                self.report(&message);
            }
            self.sync_bar();
        }
    }

    fn in_menu_bar(&self, _x: f64, y: f64) -> bool {
        // The menu bar sits at the top of each screen; in global CG
        // coordinates, the primary one starts at y = 0.
        (0.0..=26.0).contains(&y)
    }

    fn is_empty_menu_bar_point(&self, x: f64, y: f64) -> bool {
        self.in_menu_bar(x, y)
            && x > self.front_menu_edge + 8.0
            && !self
                .items
                .iter()
                .any(|i| i.frame.contains(x, y.max(i.frame.y + 1.0)))
    }

    fn on_mouse_moved(&mut self, x: f64, y: f64) {
        let now = self.now();
        if self.cfg.general.show_on_hover {
            if self.is_empty_menu_bar_point(x, y) {
                let since = *self.hover_since.get_or_insert(now);
                if now - since >= self.cfg.general.hover_delay && !self.vis.is_held("hover") {
                    self.vis.reveal("hover", Reveal::Hidden, now, None);
                }
            } else {
                self.hover_since = None;
                if !self.in_menu_bar(x, y) && self.vis.is_held("hover") {
                    self.vis.release("hover", now, 1.0);
                }
            }
        }
        // The tray hides a moment after the pointer leaves it.
        if let Some(t) = self.tray.as_mut() {
            let f = t.frame();
            let ph = ui::primary_height(self.mtm);
            let cy = ph - y;
            let inside = x >= f.origin.x - 20.0
                && x <= f.origin.x + f.size.width + 20.0
                && cy >= f.origin.y - 20.0
                && cy <= ph;
            t.left_at = if inside {
                None
            } else {
                t.left_at.or(Some(now))
            };
        }
    }

    // -- the periodic tick ---------------------------------------------------

    fn tick(&mut self) {
        let now = self.now();
        // CLI requests. Moves and arranging answer once the bar has settled.
        while let Ok((cmd, reply)) = self.requests.try_recv() {
            let waits = matches!(cmd, Command::SetSection { .. } | Command::Arrange);
            let r = self.run_command(cmd);
            if waits && matches!(r, Response::Ok { .. }) && self.arranging.is_some() {
                self.arrange_waiters.push(reply);
            } else {
                let _ = reply.send(r);
            }
        }
        self.poll_arrange();
        if self.arranging.is_some() {
            self.refresh_own();
            return;
        }

        // Open menus pause autohide.
        let menu_open = scan::menu_open();
        self.vis.set_menu_open(menu_open, now, 1.0);
        self.vis.tick(now);

        // Clicks waiting for a reveal to settle.
        if !self.pending_clicks.is_empty() {
            let (due, later): (Vec<_>, Vec<_>) = self
                .pending_clicks
                .drain(..)
                .partition(|(t, _, _)| *t <= now);
            self.pending_clicks = later;
            if !due.is_empty() {
                self.rescan();
                for (_, id, click) in due {
                    match self.items.iter().find(|i| i.id == id) {
                        Some(item) if item.frame.x >= 0.0 => mover::click(item, click),
                        _ => self.report(&format!("{id} isn't on screen to click")),
                    }
                }
            }
        }

        if let Some(t) = &self.tray {
            if t.left_at.is_some_and(|l| now - l > 1.0) && !menu_open {
                self.close_tray();
            }
        }

        if self.search.as_ref().is_some_and(|s| !s.is_visible()) {
            self.search = None;
        }
        if let Some(t) = self.tray.as_mut() {
            t.configure();
        }
        self.overlay.configure();
        self.settings_tick();

        if now - self.last_scan > 5.0 {
            self.rescan();
        }
        if now - self.last_trigger > self.cfg.general.trigger_interval.max(1.0) {
            self.last_trigger = now;
            self.run_triggers();
            self.auto_profile_for_displays();
        }
        if self.cfg.general.automatic_overflow && now - self.last_overflow > 2.0 {
            self.last_overflow = now;
            self.update_overflow();
        }
    }

    fn run_triggers(&mut self) {
        if self.cfg.triggers.iter().all(|t| !t.enabled) && self.engine_idle() {
            return;
        }
        self.scripts
            .request(Engine::scripts_needed(&self.cfg.triggers));
        let wants_wifi = self.cfg.triggers.iter().any(|t| {
            t.enabled
                && t.conditions
                    .iter()
                    .any(|c| matches!(c, Condition::WifiNetwork { .. }))
        });
        let wifi = if wants_wifi {
            system::wifi_ssid()
        } else {
            None
        };
        let snap = system::snapshot(self.mtm, &self.scripts, wifi);
        let now = self.now();
        for fx in self.engine.evaluate(&self.cfg.triggers, &snap) {
            logf!("trigger effect: {fx:?}");
            match fx {
                Effect::Show { owner, items } => self.vis.reveal(
                    &owner,
                    Reveal::Items(items.into_iter().collect()),
                    now,
                    None,
                ),
                Effect::Release { owner, after } => self.vis.release(&owner, now, after),
                Effect::BeginProfileOverride { trigger, profile } => {
                    if let Some(l) = self.overrides.begin(&mut self.cfg, &trigger, &profile) {
                        self.arrange(l);
                    }
                }
                Effect::EndProfileOverride { trigger } => {
                    if let Some(l) = self.overrides.end(&mut self.cfg, &trigger) {
                        self.arrange(l);
                    }
                }
            }
        }
    }

    fn engine_idle(&self) -> bool {
        !self.vis.owners().any(|o| o.starts_with("trigger:")) && !self.overrides.is_overriding()
    }

    /// Switches to the profile tied to the attached displays, if any.
    fn auto_profile_for_displays(&mut self) {
        let mut displays = system::display_names(self.mtm);
        displays.sort();
        let wanted = self.cfg.profiles.iter().find(|p| {
            p.displays.as_ref().is_some_and(|d| {
                let mut d = d.clone();
                d.sort();
                d == displays
            })
        });
        if let Some(p) = wanted {
            if self.cfg.active_profile.as_deref() != Some(p.name.as_str())
                && !self.overrides.is_overriding()
            {
                let name = p.name.clone();
                logf!("displays changed; applying profile {name}");
                if let Err(e) = self.apply_profile(&name) {
                    self.report(&format!("{e:#}"));
                }
            }
        }
    }

    /// Automatic overflow: when the shown items collide with the frontmost
    /// app's menus, move the leftmost ones into Hidden until they fit.
    fn update_overflow(&mut self) {
        // macOS's own button already keeps what doesn't fit out of the way.
        if self.system_mode() {
            return;
        }
        let Some(screen) = objc2_app_kit::NSScreen::mainScreen(self.mtm) else {
            return;
        };
        let width = screen.frame().size.width;
        let control_x = self
            .items
            .iter()
            .find(|i| i.id.0 == CONTROL)
            .map(|i| i.frame.max_x())
            .unwrap_or(width);
        let shown: Vec<(ItemId, f64)> = self
            .items
            .iter()
            .filter(|i| {
                i.frame.x >= control_x - 1.0
                    && self.cfg.layout.section_of(&i.id) == Some(Section::Shown)
            })
            .map(|i| (i.id.clone(), i.frame.w))
            .collect();
        let right_edge = self
            .items
            .iter()
            .filter(|i| i.is_focus_essential() || !i.is_movable())
            .map(|i| i.frame.x)
            .fold(width, f64::min);
        // Room between the app menus and the first fixed system item, less
        // what our own control item and dividers take.
        let available = right_edge - self.front_menu_edge.max(0.0) - 60.0;
        let all_shown: Vec<(ItemId, f64)> = self
            .cfg
            .layout
            .shown
            .iter()
            .filter_map(|id| {
                shown.iter().find(|(s, _)| s == id).cloned().or_else(|| {
                    // Already overflowed: use its last known width.
                    self.items
                        .iter()
                        .find(|i| &i.id == id)
                        .map(|i| (i.id.clone(), i.frame.w))
                })
            })
            .collect();
        let want = lay::overflow(&all_shown, available, 4.0);
        if want != self.overflowed {
            logf!("overflow: {} item(s) moved out of the way", want.len());
            self.overflowed = want;
            self.arrange(self.effective_layout());
        }
    }

    // -- commands ------------------------------------------------------------

    fn searchable(&self) -> Vec<MenuItem> {
        self.items
            .iter()
            .filter(|i| !lay::is_own(&i.id))
            .cloned()
            .collect()
    }

    fn show_item(&mut self, id: &ItemId, click: Click) {
        let now = self.now();
        let owner = format!("show:{id}");
        self.vis.reveal(
            &owner,
            Reveal::Items([id.clone()].into()),
            now,
            Some(self.cfg.general.autohide_delay.max(3.0)),
        );
        self.sync_bar();
        if click != Click::None {
            // macOS's button takes a moment longer to lay its items out.
            let settle = if self.system_mode() { 0.8 } else { 0.35 };
            self.pending_clicks.push((now + settle, id.clone(), click));
        }
    }

    fn open_tray(&mut self, include_always: bool) {
        let items: Vec<MenuItem> = self
            .items
            .iter()
            .filter(|i| match self.cfg.layout.section_of(&i.id) {
                Some(Section::Hidden) => true,
                Some(Section::AlwaysHidden) => include_always,
                _ => false,
            })
            .cloned()
            .collect();
        let ph = ui::primary_height(self.mtm);
        let anchor = self
            .bar
            .control
            .button(self.mtm)
            .and_then(|b| b.window())
            .map(|w| w.frame().origin.x + w.frame().size.width)
            .unwrap_or(ph);
        self.close_tray();
        match Tray::open(self.mtm, items, &mut self.icons, anchor) {
            Ok(t) => self.tray = Some(t),
            Err(e) => self.report(&format!("Couldn't open the tray: {e}")),
        }
    }

    fn close_tray(&mut self) {
        if let Some(t) = self.tray.take() {
            t.close();
        }
    }

    /// Whether revealing the hidden items in place would overflow.
    fn reveal_would_overflow(&self) -> bool {
        // macOS shows its hidden items where the app menus were; they fit.
        if self.system_mode() {
            return false;
        }
        let Some(screen) = objc2_app_kit::NSScreen::mainScreen(self.mtm) else {
            return false;
        };
        let hidden_w = self
            .items
            .iter()
            .filter(|i| self.cfg.layout.section_of(&i.id) == Some(Section::Hidden))
            .map(|i| i.frame.w);
        let control_x = self
            .items
            .iter()
            .find(|i| i.id.0 == CONTROL)
            .map(|i| i.frame.x)
            .unwrap_or(0.0);
        let available = control_x - self.front_menu_edge - 20.0;
        available < screen.frame().size.width && !lay::fits(hidden_w, available, 4.0)
    }

    fn apply_profile(&mut self, name: &str) -> anyhow::Result<()> {
        let mut layout_to_arrange = None;
        profiles::apply(&mut self.cfg, name, |l| {
            layout_to_arrange = Some(l.clone());
            Ok(())
        })?;
        self.save();
        if let Some(l) = layout_to_arrange {
            self.arrange(l);
        }
        Ok(())
    }

    pub fn run_command(&mut self, cmd: Command) -> Response {
        let now = self.now();
        match cmd {
            Command::Ping => Response::data(env!("CARGO_PKG_VERSION")),
            Command::List | Command::Details if !crate::ffi::ax_trusted(false) => Response::err(
                "Stowaway needs Accessibility access to see menu bar items. Turn it on in System Settings › Privacy & Security › Accessibility.",
            ),
            Command::List => {
                Response::data(self.searchable().iter().map(|i| i.id.0.clone()).collect::<Vec<_>>())
            }
            Command::Details => Response::data(
                self.searchable()
                    .into_iter()
                    .map(|item| ItemDetails {
                        section: self.cfg.layout.section_of(&item.id).unwrap_or(Section::Shown),
                        item,
                    })
                    .collect::<Vec<_>>(),
            ),
            Command::Toggle => {
                let tray = self.cfg.general.reveal_style == RevealStyle::Tray
                    || (self.cfg.general.auto_tray_when_overflowing && self.reveal_would_overflow());
                if tray {
                    if self.tray.is_some() {
                        self.close_tray();
                    } else {
                        self.open_tray(false);
                    }
                } else {
                    self.vis.toggle(Reveal::Hidden, now, self.autohide());
                }
                Response::ok()
            }
            Command::ToggleAlwaysHidden => {
                if self.cfg.general.reveal_style == RevealStyle::Tray {
                    self.open_tray(true);
                } else {
                    self.vis.toggle(Reveal::All, now, self.autohide());
                }
                Response::ok()
            }
            Command::ShowAll => {
                self.vis.reveal(USER_OWNER, Reveal::All, now, self.autohide());
                Response::ok()
            }
            Command::Hide => {
                self.vis.clear();
                self.close_tray();
                Response::ok()
            }
            Command::Show { item, click } => self.show_command(item, click),
            Command::Activate { item } => self.show_command(item, Click::Left),
            Command::Search { query } => {
                match self.search.as_ref() {
                    Some(s) if s.is_visible() => s.close(),
                    _ => match Search::open(self.mtm, query.as_deref().unwrap_or("")) {
                        Ok(s) => {
                            self.search = Some(s);
                            self.search_query(query.as_deref().unwrap_or(""));
                        }
                        Err(e) => self.report(&format!("Couldn't open search: {e}")),
                    },
                }
                Response::ok()
            }
            Command::Focus { on } if on != Some(false) && self.system_mode() => Response::err(
                "Focus mode isn't available while macOS hides menu bar items with its own button (macOS 27 and later).",
            ),
            Command::Focus { on } => {
                self.vis.focus = on.unwrap_or(!self.vis.focus);
                if self.vis.focus {
                    self.vis.clear();
                }
                Response::data(self.vis.focus)
            }
            Command::ApplyProfile { name } => match self.apply_profile(&name) {
                Ok(()) => Response::ok(),
                Err(e) => Response::err(format!("{e:#}")),
            },
            Command::SaveProfile { name } => {
                profiles::save_current(&mut self.cfg, &name);
                self.save();
                Response::ok()
            }
            Command::DeleteProfile { name } => match profiles::delete(&mut self.cfg, &name) {
                Ok(()) => {
                    self.save();
                    Response::ok()
                }
                Err(e) => Response::err(e),
            },
            Command::Profiles => Response::data(serde_json::json!({
                "active": self.cfg.active_profile,
                "profiles": self.cfg.profiles.iter().map(|p| &p.name).collect::<Vec<_>>(),
            })),
            Command::SetSection { item, section, index } => {
                if !self.items.iter().any(|i| i.id == item) && self.cfg.layout.section_of(&item).is_none() {
                    return Response::err(format!("no item {item}"));
                }
                if self.items.iter().any(|i| i.id == item && !i.is_movable()) {
                    return Response::err(format!("{item} can't be moved"));
                }
                if self.arranging.is_none() || self.arrange_undo.is_none() {
                    self.arrange_undo = Some(self.cfg.layout.clone());
                }
                self.cfg.layout.place(item, section, index);
                self.save();
                self.arrange(self.effective_layout());
                if self.arranging.is_none() {
                    // It couldn't even start (for example, no Accessibility).
                    if let Some(prev) = self.arrange_undo.take() {
                        self.cfg.layout = prev;
                        self.save();
                    }
                    return Response::err(self.last_error.clone().unwrap_or_else(|| "couldn't move it".into()));
                }
                Response::ok()
            }
            Command::Arrange => {
                self.arrange(self.effective_layout());
                Response::ok()
            }
            Command::Tray { on } => {
                let on = on.unwrap_or(self.cfg.general.reveal_style != RevealStyle::Tray);
                self.cfg.general.reveal_style = if on { RevealStyle::Tray } else { RevealStyle::InMenuBar };
                self.save();
                Response::data(on)
            }
            Command::Reload => match Config::load() {
                Ok(c) => {
                    self.cfg = c;
                    self.reload_extras();
                    self.apply_settings();
                    self.applied_lengths = (-1.0, -1.0, -1.0);
                    Response::ok()
                }
                Err(e) => Response::err(format!("{e:#}")),
            },
            Command::Export => Response::data(&self.cfg),
            Command::Import { config } => match serde_json::from_value::<Config>(config) {
                Ok(other) => {
                    let s = self.cfg.import(other);
                    self.save();
                    self.register_hotkeys();
                    Response::data(serde_json::json!({
                        "profiles": s.profiles,
                        "triggers": s.triggers,
                        "skipped_triggers": s.skipped_triggers,
                        "note": "Imported triggers are disabled until you review and enable them."
                    }))
                }
                Err(e) => Response::err(format!("not a Stowaway configuration: {e}")),
            },
            Command::SetConfig { config } => self.set_config(config),
            Command::Settings => {
                self.open_settings();
                Response::ok()
            }
            Command::Quit => {
                self.save();
                // Quit just after replying, so the caller gets its answer.
                let nsapp = NSApplication::sharedApplication(self.mtm);
                let none: *const AnyObject = std::ptr::null();
                unsafe {
                    let _: () = msg_send![&*nsapp, performSelector: sel!(terminate:), withObject: none, afterDelay: 0.2f64];
                }
                Response::ok()
            }
        }
    }

    /// Replaces the configuration with one sent by the CLI.
    fn set_config(&mut self, value: serde_json::Value) -> Response {
        let new: Config = match serde_json::from_value(value) {
            Ok(c) => c,
            Err(e) => return Response::err(format!("Settings couldn't be read: {e}")),
        };
        match self.apply_config(new) {
            Ok(spacing_changed) => {
                Response::data(serde_json::json!({ "spacing_changed": spacing_changed }))
            }
            Err(errs) => Response::err(errs.join("\n")),
        }
    }

    /// Validates, saves and applies a new configuration. Returns whether the
    /// item spacing changed (which needs a new login), or what's wrong.
    fn apply_config(&mut self, mut new: Config) -> Result<bool, Vec<String>> {
        let errs = new.validate();
        if !errs.is_empty() {
            return Err(errs);
        }
        if new == self.cfg {
            return Ok(false);
        }
        // Editors don't manage which items have been seen.
        for id in &self.cfg.known_items {
            if !new.known_items.contains(id) {
                new.known_items.push(id.clone());
            }
        }
        let layout_changed = new.layout != self.cfg.layout;
        let extras_changed = new.spacers != self.cfg.spacers || new.groups != self.cfg.groups;
        let spacing_changed = new.general.item_spacing != self.cfg.general.item_spacing;
        let look_changed = new.appearance != self.cfg.appearance;
        self.cfg = new;
        self.save();
        if extras_changed {
            self.reload_extras();
        }
        self.apply_settings_with(look_changed);
        self.applied_lengths = (-1.0, -1.0, -1.0);
        if layout_changed || extras_changed {
            self.rescan();
            self.arrange(self.effective_layout());
        }
        Ok(spacing_changed)
    }

    fn search_query(&mut self, q: &str) {
        let hits: Vec<(ItemId, crate::slint_ui::Hit)> = search::rank(q, &self.searchable())
            .into_iter()
            .take(8)
            .map(|i| {
                let icon = self.icons.get(i);
                let section = self.cfg.layout.section_of(&i.id).unwrap_or(Section::Shown);
                let sub = if i.subtitle.is_empty() {
                    i.bundle_id.clone()
                } else {
                    i.subtitle.clone()
                };
                (
                    i.id.clone(),
                    crate::slint_ui::Hit {
                        name: i.name.clone().into(),
                        sub: sub.into(),
                        section: section.label().into(),
                        has_icon: icon.is_some(),
                        icon: icon.unwrap_or_default(),
                    },
                )
            })
            .collect();
        if let Some(s) = self.search.as_mut() {
            s.set_hits(hits);
        }
    }

    fn show_command(&mut self, item: ItemId, click: Click) -> Response {
        if !self.items.iter().any(|i| i.id == item) {
            self.rescan();
        }
        if !self.items.iter().any(|i| i.id == item) {
            return Response::err(format!(
                "no menu bar item {item}; `stowawayctl list` shows the ids"
            ));
        }
        self.show_item(&item, click);
        Response::ok()
    }

    // -- menu ----------------------------------------------------------------

    fn build_menu(&mut self) -> Retained<NSMenu> {
        self.rescan();
        self.menu_cmds.clear();
        let items = self.searchable();
        let mtm = self.mtm;
        let menu = NSMenu::new(mtm);
        let target = self.target.clone();
        let cmds = &mut self.menu_cmds;
        let mut add = |m: &NSMenu,
                       title: &str,
                       cmd: Option<MenuCmd>,
                       checked: bool|
         -> Retained<NSMenuItem> {
            let action = cmd.as_ref().map(|_| sel!(menuAction:));
            let mi = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    action,
                    &NSString::from_str(""),
                )
            };
            if let Some(c) = cmd {
                cmds.push(c);
                mi.setTag((cmds.len() - 1) as isize);
                unsafe { mi.setTarget(Some(&target)) };
            }
            if checked {
                mi.setState(1);
            }
            m.addItem(&mi);
            mi
        };

        let p = self.vis.presentation(&self.cfg.layout);
        add(
            &menu,
            if p.hidden_visible {
                "Hide Hidden Items"
            } else {
                "Show Hidden Items"
            },
            Some(MenuCmd::Cmd(Command::Toggle)),
            false,
        );
        add(
            &menu,
            "Show All Items",
            Some(MenuCmd::Cmd(Command::ShowAll)),
            false,
        );
        add(
            &menu,
            "Search Items…",
            Some(MenuCmd::Cmd(Command::Search { query: None })),
            false,
        );
        add(
            &menu,
            "Focus Mode",
            Some(MenuCmd::Cmd(Command::Focus { on: None })),
            self.vis.focus,
        );
        add(
            &menu,
            "Show Hidden Items in Tray",
            Some(MenuCmd::Cmd(Command::Tray { on: None })),
            self.cfg.general.reveal_style == RevealStyle::Tray,
        );
        menu.addItem(&NSMenuItem::separatorItem(mtm));

        // Layout: every item, with a submenu to move it between sections.
        let layout_item = add(&menu, "Menu Bar Items", None, false);
        let layout_menu = NSMenu::new(mtm);
        for section in Section::ALL {
            let header = add(&layout_menu, section.label(), None, false);
            header.setEnabled(false);
            for it in items.iter().filter(|i| {
                self.cfg.layout.section_of(&i.id) == Some(section)
                    || (section == Section::Shown && self.cfg.layout.section_of(&i.id).is_none())
            }) {
                let label = if it.subtitle.is_empty() {
                    it.name.clone()
                } else {
                    format!("{} — {}", it.name, it.subtitle)
                };
                let row = add(&layout_menu, &format!("    {label}"), None, false);
                let sub = NSMenu::new(mtm);
                add(
                    &sub,
                    "Show and Click",
                    Some(MenuCmd::Cmd(Command::Activate {
                        item: it.id.clone(),
                    })),
                    false,
                );
                for target_section in Section::ALL {
                    let mi = add(
                        &sub,
                        &format!("Move to {}", target_section.label()),
                        it.is_movable().then(|| {
                            MenuCmd::Cmd(Command::SetSection {
                                item: it.id.clone(),
                                section: target_section,
                                index: None,
                            })
                        }),
                        target_section == section,
                    );
                    if let Some(why) = &it.unmovable_reason {
                        mi.setToolTip(Some(&NSString::from_str(why)));
                    }
                }
                row.setSubmenu(Some(&sub));
            }
        }
        layout_menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(
            &layout_menu,
            "Arrange Menu Bar Now",
            Some(MenuCmd::Arrange),
            false,
        );
        layout_item.setSubmenu(Some(&layout_menu));

        let prof_item = add(&menu, "Profiles", None, false);
        let prof_menu = NSMenu::new(mtm);
        for p in self.cfg.profiles.clone() {
            let active = self.cfg.active_profile.as_deref() == Some(p.name.as_str());
            add(
                &prof_menu,
                &p.name,
                Some(MenuCmd::Cmd(Command::ApplyProfile {
                    name: p.name.clone(),
                })),
                active,
            );
        }
        if !self.cfg.profiles.is_empty() {
            prof_menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        add(
            &prof_menu,
            "Save Current Layout as Profile…",
            Some(MenuCmd::SaveProfilePrompt),
            false,
        );
        if let Some(active) = self.cfg.active_profile.clone() {
            add(
                &prof_menu,
                &format!("Delete “{active}”"),
                Some(MenuCmd::Cmd(Command::DeleteProfile { name: active })),
                false,
            );
        }
        prof_item.setSubmenu(Some(&prof_menu));

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        if let Some(err) = self.last_error.clone() {
            let mi = add(
                &menu,
                &format!("⚠︎ {}", truncate(&err, 70)),
                Some(MenuCmd::OpenLog),
                false,
            );
            mi.setToolTip(Some(&NSString::from_str(&err)));
        }
        if !crate::ffi::ax_trusted(false) {
            add(&menu, "Grant Accessibility Access…", None, false).setEnabled(false);
        }
        add(&menu, "Settings…", Some(MenuCmd::OpenSettings), false);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(
            &menu,
            "Quit Stowaway",
            Some(MenuCmd::Cmd(Command::Quit)),
            false,
        );
        menu
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}
