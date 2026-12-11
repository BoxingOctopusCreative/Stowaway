//! The settings window, drawn with Slint.
//!
//! The window edits a draft of the configuration. Every change is checked
//! and, when valid, applied straight away (typing waits for a short pause).
//! Invalid drafts stay in the window with the problems listed, and the app
//! keeps running on the last valid configuration.
//!
//! This module is a child of `app`, so its handlers work on the app directly.

use super::{enqueue, Action, App, Deferred};
use crate::slint_ui::{
    Check, Chip, CondRow, GeneralData, GroupRow, ItemKey, KeyRow, LookData, NameRow, ProfileData,
    SettingsWindow, SpacerRow, TriggerData,
};
use crate::{hotkeys, logf, ui};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSWorkspace};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::ptr::NonNull;
use std::rc::Rc;
use stowaway_core::automation::Command;
use stowaway_core::config::{BarShape, Config, Fill, Group, RevealStyle, Rgba, Spacer};
use stowaway_core::hotkey;
use stowaway_core::model::{ItemId, Section};
use stowaway_core::triggers::{Action as TriggerAction, Condition, Match, Trigger};

const SPACER: &str = "stowaway.spacer/";
const GROUP: &str = "stowaway.group/";

/// What the window reported.
#[derive(Debug)]
pub enum Msg {
    Bool(String, bool),
    Text(String, String),
    Pick(String, i32),
    Act(String),
    ActAt(String, i32),
    ToggleId(String, String, bool),
    Move(String, i32, i32),
    Record(String),
    /// A recorded shortcut: `Some(Some(combo))`, cleared: `Some(None)`,
    /// cancelled: `None`.
    Recorded(Option<Option<String>>),
    /// Recording needs a modifier.
    RecordHint(String),
    Confirm(bool),
    Closed,
}

/// Something waiting for the user to confirm.
enum Pending {
    DeleteTrigger(usize),
    DeleteProfile(String),
    UpdateProfile(String),
    Reset,
}

#[derive(PartialEq)]
enum Save {
    No,
    Soon,
    Now,
}

/// How much of the window to update afterwards.
#[derive(PartialEq)]
pub(super) enum Refresh {
    /// Update values; fields being typed in keep their text.
    Soft,
    /// Rebuild the page, so every field shows the current value.
    Hard,
}

struct Models {
    launch_choices: Rc<VecModel<SharedString>>,
    errors: Rc<VecModel<SharedString>>,
    shown: Rc<VecModel<Chip>>,
    hidden: Rc<VecModel<Chip>>,
    always: Rc<VecModel<Chip>>,
    spacers: Rc<VecModel<SpacerRow>>,
    groups: Rc<VecModel<GroupRow>>,
    group_members: Rc<VecModel<Check>>,
    keys: Rc<VecModel<KeyRow>>,
    item_keys: Rc<VecModel<ItemKey>>,
    item_choices: Rc<VecModel<SharedString>>,
    trig_rows: Rc<VecModel<NameRow>>,
    conds: Rc<VecModel<CondRow>>,
    trig_items: Rc<VecModel<Check>>,
    profile_names: Rc<VecModel<SharedString>>,
    app_choices: Rc<VecModel<SharedString>>,
    display_choices: Rc<VecModel<SharedString>>,
    prof_rows: Rc<VecModel<NameRow>>,
    prof_shown: Rc<VecModel<SharedString>>,
    prof_hidden: Rc<VecModel<SharedString>>,
    prof_always: Rc<VecModel<SharedString>>,
}

fn model<T: Clone + 'static>() -> Rc<VecModel<T>> {
    Rc::new(VecModel::default())
}

/// Updates a model to `new`, keeping row instances when only values changed.
fn sync<T: Clone + PartialEq + 'static>(m: &VecModel<T>, new: Vec<T>) {
    if m.row_count() != new.len() {
        m.set_vec(new);
        return;
    }
    for (i, row) in new.into_iter().enumerate() {
        if m.row_data(i).as_ref() != Some(&row) {
            m.set_row_data(i, row);
        }
    }
}

fn strings(v: impl IntoIterator<Item = String>) -> Vec<SharedString> {
    v.into_iter().map(SharedString::from).collect()
}

pub struct Settings {
    win: SettingsWindow,
    m: Models,
    pub draft: Config,
    errors: Vec<String>,
    save_at: Option<f64>,
    sel_trigger: usize,
    sel_profile: usize,
    sel_group: i32,
    pending: Option<Pending>,
    recording: Option<String>,
    monitor: Option<Retained<AnyObject>>,
    toast_until: f64,
    epoch: i32,
    last_render: f64,
    /// Index ↔ id for the item and app pickers.
    item_ids: Vec<ItemId>,
    app_ids: Vec<String>,
    displays: Vec<String>,
}

const KEY_FIELDS: [(&str, &str, &str); 6] = [
    ("toggle_hidden", "Show or hide hidden items", ""),
    (
        "toggle_always_hidden",
        "Show or hide all items",
        "Includes Always Hidden.",
    ),
    ("show_all", "Show all items", "Always reveals, never hides."),
    (
        "search",
        "Quick Search",
        "Find an item by name and click it.",
    ),
    (
        "focus",
        "Focus mode",
        "Hide everything except the clock and Control Center.",
    ),
    ("tray", "Toggle the tray", ""),
];

impl Settings {
    fn new(draft: Config) -> anyhow::Result<Settings> {
        let win = SettingsWindow::new()?;
        let m = Models {
            launch_choices: model(),
            errors: model(),
            shown: model(),
            hidden: model(),
            always: model(),
            spacers: model(),
            groups: model(),
            group_members: model(),
            keys: model(),
            item_keys: model(),
            item_choices: model(),
            trig_rows: model(),
            conds: model(),
            trig_items: model(),
            profile_names: model(),
            app_choices: model(),
            display_choices: model(),
            prof_rows: model(),
            prof_shown: model(),
            prof_hidden: model(),
            prof_always: model(),
        };
        win.set_launch_choices(m.launch_choices.clone().into());
        win.set_errors(m.errors.clone().into());
        win.set_shown(m.shown.clone().into());
        win.set_hidden(m.hidden.clone().into());
        win.set_always(m.always.clone().into());
        win.set_spacers(m.spacers.clone().into());
        win.set_groups(m.groups.clone().into());
        win.set_group_members(m.group_members.clone().into());
        win.set_keys(m.keys.clone().into());
        win.set_item_keys(m.item_keys.clone().into());
        win.set_item_choices(m.item_choices.clone().into());
        win.set_trig_rows(m.trig_rows.clone().into());
        win.set_conds(m.conds.clone().into());
        win.set_trig_items(m.trig_items.clone().into());
        win.set_profile_names(m.profile_names.clone().into());
        win.set_app_choices(m.app_choices.clone().into());
        win.set_display_choices(m.display_choices.clone().into());
        win.set_prof_rows(m.prof_rows.clone().into());
        win.set_prof_shown(m.prof_shown.clone().into());
        win.set_prof_hidden(m.prof_hidden.clone().into());
        win.set_prof_always(m.prof_always.clone().into());
        win.set_version(env!("CARGO_PKG_VERSION").into());

        let send = |m: Msg| enqueue(Action::Settings(m));
        win.on_set_bool(move |k, v| send(Msg::Bool(k.into(), v)));
        win.on_set_text(move |k, v| send(Msg::Text(k.into(), v.into())));
        win.on_pick(move |k, i| send(Msg::Pick(k.into(), i)));
        win.on_act(move |k| send(Msg::Act(k.into())));
        win.on_act_at(move |k, i| send(Msg::ActAt(k.into(), i)));
        win.on_toggle_id(move |k, id, v| send(Msg::ToggleId(k.into(), id.into(), v)));
        win.on_move_item(move |id, s, i| send(Msg::Move(id.into(), s, i)));
        win.on_record(move |f| send(Msg::Record(f.into())));
        win.on_confirm(move |yes| send(Msg::Confirm(yes)));
        win.window().on_close_requested(|| {
            enqueue(Action::Settings(Msg::Closed));
            slint::CloseRequestResponse::HideWindow
        });

        Ok(Settings {
            win,
            m,
            draft,
            errors: vec![],
            save_at: None,
            sel_trigger: 0,
            sel_profile: 0,
            sel_group: -1,
            pending: None,
            recording: None,
            monitor: None,
            toast_until: 0.0,
            epoch: 0,
            last_render: 0.0,
            item_ids: vec![],
            app_ids: vec![],
            displays: vec![],
        })
    }

    /// A second handle to the window, for the snapshot tool.
    pub fn handle(&self) -> SettingsWindow {
        self.win.clone_strong()
    }

    fn toast(&mut self, msg: &str, now: f64) {
        self.win.set_toast(msg.into());
        self.toast_until = now + 3.5;
    }

    fn ask(&mut self, p: Pending, title: &str, text: &str, ok: &str, danger: bool) {
        self.pending = Some(p);
        self.win.set_confirm_title(title.into());
        self.win.set_confirm_text(text.into());
        self.win.set_confirm_ok(ok.into());
        self.win.set_confirm_danger(danger);
    }

    fn stop_recording(&mut self) {
        if let Some(m) = self.monitor.take() {
            unsafe { NSEvent::removeMonitor(&m) };
        }
        self.recording = None;
        self.win.set_recording("".into());
        self.win.set_record_hint("".into());
    }

    /// Captures the next key press in the app, for the shortcut recorder.
    /// Stowaway's own hotkeys are switched off meanwhile, so the shortcut
    /// being replaced doesn't fire.
    fn start_recording(&mut self, field: String) {
        self.stop_recording();
        hotkeys::register(&[]);
        let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
            let e = unsafe { event.as_ref() };
            let code = e.keyCode() as u32;
            let flags = e.modifierFlags();
            let mut mods = vec![];
            if flags.contains(NSEventModifierFlags::Control) {
                mods.push("ctrl");
            }
            if flags.contains(NSEventModifierFlags::Option) {
                mods.push("opt");
            }
            if flags.contains(NSEventModifierFlags::Shift) {
                mods.push("shift");
            }
            if flags.contains(NSEventModifierFlags::Command) {
                mods.push("cmd");
            }
            let msg = match hotkey::key_name(code) {
                Some("escape") if mods.is_empty() => Msg::Recorded(None),
                Some("delete") if mods.is_empty() => Msg::Recorded(Some(None)),
                Some(key) if mods.is_empty() && !(key.starts_with('f') && key.len() > 1) => {
                    Msg::RecordHint("Add ⌘, ⌥, ⌃ or ⇧".into())
                }
                Some(key) => {
                    mods.push(key);
                    Msg::Recorded(Some(Some(mods.join("+"))))
                }
                None => Msg::RecordHint("That key can't be used".into()),
            };
            enqueue(Action::Settings(msg));
            std::ptr::null_mut()
        });
        self.monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
        };
        self.win.set_recording(field.clone().into());
        self.win.set_record_hint("".into());
        self.recording = Some(field);
    }
}

fn num(text: &str, what: &str) -> Result<f64, String> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .map_err(|_| format!("{what} must be a number."))
}

fn fmt_num(v: f64) -> String {
    format!("{}", (v * 100.0).round() / 100.0)
}

fn hex(c: Rgba) -> String {
    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.0), b(c.1), b(c.2))
}

fn parse_time(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn time(m: u16) -> String {
    format!("{:02}:{:02}", (m / 60) % 24, m % 60)
}

fn cond_kind(c: &Condition) -> i32 {
    match c {
        Condition::BatteryBelow { .. } => 0,
        Condition::BatteryAbove { .. } => 1,
        Condition::OnBattery => 2,
        Condition::OnPower => 3,
        Condition::WifiNetwork { .. } => 4,
        Condition::AppFrontmost { .. } => 5,
        Condition::AppRunning { .. } => 6,
        Condition::Script { .. } => 7,
        Condition::TimeWindow { .. } => 8,
        Condition::DisplayConnected { .. } => 9,
        Condition::ExternalDisplay => 10,
        Condition::ItemImageChanged { .. } => 11,
    }
}

fn default_cond(kind: i32) -> Condition {
    match kind {
        0 => Condition::BatteryBelow { percent: 20 },
        1 => Condition::BatteryAbove { percent: 80 },
        2 => Condition::OnBattery,
        3 => Condition::OnPower,
        4 => Condition::WifiNetwork {
            ssid: String::new(),
        },
        5 => Condition::AppFrontmost {
            bundle_id: String::new(),
        },
        6 => Condition::AppRunning {
            bundle_id: String::new(),
        },
        7 => Condition::Script {
            command: String::new(),
            output_contains: None,
        },
        8 => Condition::TimeWindow {
            start_minute: 540,
            end_minute: 1020,
            weekdays: vec![],
        },
        9 => Condition::DisplayConnected {
            name: String::new(),
        },
        10 => Condition::ExternalDisplay,
        _ => Condition::ItemImageChanged {
            item: ItemId(String::new()),
        },
    }
}

fn cond_row(c: &Condition) -> CondRow {
    let mut row = CondRow {
        kind: cond_kind(c),
        ..Default::default()
    };
    match c {
        Condition::BatteryBelow { percent } | Condition::BatteryAbove { percent } => {
            row.a = percent.to_string().into()
        }
        Condition::WifiNetwork { ssid } => row.a = ssid.clone().into(),
        Condition::AppFrontmost { bundle_id } | Condition::AppRunning { bundle_id } => {
            row.a = bundle_id.clone().into()
        }
        Condition::Script {
            command,
            output_contains,
        } => {
            row.a = command.clone().into();
            row.b = output_contains.clone().unwrap_or_default().into();
        }
        Condition::TimeWindow {
            start_minute,
            end_minute,
            weekdays,
        } => {
            row.start = time(*start_minute).into();
            row.end = time(*end_minute).into();
            row.days = weekdays
                .iter()
                .filter(|d| (1..=7).contains(*d))
                .map(|d| 1 << (d - 1))
                .sum();
        }
        Condition::DisplayConnected { name } => row.a = name.clone().into(),
        Condition::ItemImageChanged { item } => row.a = item.0.clone().into(),
        Condition::OnBattery | Condition::OnPower | Condition::ExternalDisplay => {}
    }
    row
}

/// Removes an id from every section of a layout.
fn unplace(cfg: &mut Config, id: &ItemId) {
    cfg.layout.shown.retain(|x| x != id);
    cfg.layout.hidden.retain(|x| x != id);
    cfg.layout.always_hidden.retain(|x| x != id);
}

fn list_mut(cfg: &mut Config, s: Section) -> &mut Vec<ItemId> {
    match s {
        Section::Shown => &mut cfg.layout.shown,
        Section::Hidden => &mut cfg.layout.hidden,
        Section::AlwaysHidden => &mut cfg.layout.always_hidden,
    }
}

fn unique_id(cfg: &Config, base: &str) -> String {
    let taken =
        |id: &str| cfg.spacers.iter().any(|s| s.id == id) || cfg.groups.iter().any(|g| g.id == id);
    let mut id = base.to_string();
    let mut n = 2;
    while taken(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

impl App {
    pub(super) fn open_settings(&mut self) {
        if self.settings.is_none() {
            match Settings::new(self.cfg.clone()) {
                Ok(s) => {
                    if let Some(screen) = objc2_app_kit::NSScreen::mainScreen(self.mtm) {
                        let f = screen.visibleFrame();
                        let top = ui::primary_height(self.mtm) - (f.origin.y + f.size.height);
                        let (w, h) = (880.0, 620.0f64.min(f.size.height - 40.0));
                        s.win
                            .window()
                            .set_size(slint::LogicalSize::new(w as f32, h as f32));
                        s.win.window().set_position(slint::LogicalPosition::new(
                            (f.origin.x + (f.size.width - w) / 2.0) as f32,
                            (top + 30.0) as f32,
                        ));
                    }
                    self.settings = Some(s);
                }
                Err(e) => {
                    self.report(&format!("Couldn't open the settings window: {e}"));
                    return;
                }
            }
        }
        let Some(mut s) = self.settings.take() else {
            return;
        };
        if s.save_at.is_none() && s.errors.is_empty() {
            s.draft = self.cfg.clone();
        }
        self.render_settings(&mut s, Refresh::Hard);
        if let Err(e) = s.win.show() {
            logf!("settings window: {e}");
        }
        ui::activate(s.win.window());
        self.settings = Some(s);
    }

    /// Opens the Profiles page with a new profile of the current layout,
    /// ready to be named.
    pub(super) fn settings_new_profile(&mut self) {
        self.open_settings();
        if let Some(s) = self.settings.as_ref() {
            s.win.set_pane(4);
        }
        self.on_settings(Msg::Act("profile.add".into()), &mut vec![]);
    }

    pub(super) fn settings_toast(&mut self, msg: &str) {
        let now = self.now();
        if let Some(s) = self.settings.as_mut() {
            s.toast(msg, now);
        }
    }

    /// Re-reads the configuration into the window, after it changed
    /// outside the window (an import, for example).
    pub(super) fn settings_reload(&mut self) {
        let Some(mut s) = self.settings.take() else {
            return;
        };
        s.draft = self.cfg.clone();
        s.errors.clear();
        s.save_at = None;
        self.render_settings(&mut s, Refresh::Hard);
        self.settings = Some(s);
    }

    /// Saves due edits, expires messages, and picks up changes made
    /// elsewhere (the menu, the CLI, triggers).
    pub(super) fn settings_tick(&mut self) {
        let Some(mut s) = self.settings.take() else {
            return;
        };
        let now = self.now();
        if s.toast_until > 0.0 && now > s.toast_until {
            s.toast_until = 0.0;
            s.win.set_toast("".into());
        }
        if s.save_at.is_some_and(|t| now >= t) {
            s.save_at = None;
            self.apply_draft(&mut s);
            self.render_settings(&mut s, Refresh::Soft);
        }
        let visible = s.win.window().is_visible();
        if visible
            && s.save_at.is_none()
            && s.errors.is_empty()
            && s.recording.is_none()
            && s.draft != self.cfg
        {
            s.draft = self.cfg.clone();
            self.render_settings(&mut s, Refresh::Hard);
        } else if visible && now - s.last_render > 5.0 {
            self.render_settings(&mut s, Refresh::Soft);
        }
        self.settings = Some(s);
    }

    /// Applies the draft if it's valid; otherwise lists what's wrong.
    fn apply_draft(&mut self, s: &mut Settings) {
        match self.apply_config(s.draft.clone()) {
            Ok(spacing_changed) => {
                s.errors.clear();
                s.draft = self.cfg.clone();
                if spacing_changed {
                    let now = self.now();
                    s.toast("Spacing takes effect after you log out and back in.", now);
                }
            }
            Err(errs) => s.errors = errs,
        }
    }

    /// Saves pending edits before running something that changes the
    /// configuration on the app's side.
    fn flush_draft(&mut self, s: &mut Settings) {
        if s.save_at.take().is_some() {
            self.apply_draft(s);
        }
    }

    pub(super) fn on_settings(&mut self, msg: Msg, deferred: &mut Vec<Deferred>) {
        let Some(mut s) = self.settings.take() else {
            return;
        };
        let (save, refresh) = self.settings_edit(&mut s, msg, deferred);
        let now = self.now();
        match save {
            Save::No => {}
            Save::Soon => s.save_at = Some(now + 0.4),
            Save::Now => {
                s.save_at = None;
                self.apply_draft(&mut s);
            }
        }
        self.render_settings(&mut s, refresh);
        self.settings = Some(s);
    }

    fn settings_edit(
        &mut self,
        s: &mut Settings,
        msg: Msg,
        deferred: &mut Vec<Deferred>,
    ) -> (Save, Refresh) {
        let now = self.now();
        let fail = |s: &mut Settings, e: String| {
            s.errors = vec![e];
            (Save::No, Refresh::Soft)
        };
        match msg {
            Msg::Bool(key, v) => {
                let d = &mut s.draft;
                let g = &mut d.general;
                let a = &mut d.appearance;
                match key.as_str() {
                    "general.tray" => {
                        g.reveal_style = if v {
                            RevealStyle::Tray
                        } else {
                            RevealStyle::InMenuBar
                        }
                    }
                    "general.auto-tray" => g.auto_tray_when_overflowing = v,
                    "general.hover" => g.show_on_hover = v,
                    "general.empty-click" => g.show_on_empty_click = v,
                    "general.scroll" => g.show_on_scroll = v,
                    "general.autohide" => g.autohide = v,
                    "general.overflow" => g.automatic_overflow = v,
                    "general.hide-control" => g.hide_control_item = v,
                    "look.enabled" => a.enabled = v,
                    "look.pill" => a.shape = if v { BarShape::Pill } else { BarShape::Full },
                    "look.border" => a.border = v.then_some((Rgba(1.0, 1.0, 1.0, 0.2), 1.0)),
                    "look.shadow" => a.shadow = v,
                    "look.spacing-custom" => g.item_spacing = v.then_some(8),
                    "trigger.enabled" | "trigger.any" | "trigger.show" => {
                        let first_profile = d
                            .profiles
                            .first()
                            .map(|p| p.name.clone())
                            .unwrap_or_default();
                        let Some(t) = d.triggers.get_mut(s.sel_trigger) else {
                            return (Save::No, Refresh::Soft);
                        };
                        match key.as_str() {
                            "trigger.enabled" => t.enabled = v,
                            "trigger.any" => t.mode = if v { Match::Any } else { Match::All },
                            _ => {
                                t.action = if v {
                                    TriggerAction::ShowItems {
                                        items: vec![],
                                        linger: 5.0,
                                    }
                                } else {
                                    TriggerAction::ApplyProfile {
                                        name: first_profile,
                                    }
                                };
                                return (Save::Now, Refresh::Hard);
                            }
                        }
                    }
                    "profile.displays" | "profile.launch" => {
                        let displays = super::system::display_names(self.mtm);
                        let Some(p) = d.profiles.get_mut(s.sel_profile) else {
                            return (Save::No, Refresh::Soft);
                        };
                        if key == "profile.displays" {
                            p.displays = v.then_some(displays);
                        } else {
                            d.general.launch_profile = v.then(|| p.name.clone());
                        }
                    }
                    k if k.starts_with("cond.") => {
                        // cond.<i>.day.<j>
                        let parts: Vec<&str> = k.split('.').collect();
                        let i = parts.get(1).and_then(|x| x.parse::<usize>().ok());
                        let j = parts.get(3).and_then(|x| x.parse::<u8>().ok());
                        let (Some(i), Some(j)) = (i, j) else {
                            return (Save::No, Refresh::Soft);
                        };
                        if let Some(Condition::TimeWindow { weekdays, .. }) = d
                            .triggers
                            .get_mut(s.sel_trigger)
                            .and_then(|t| t.conditions.get_mut(i))
                        {
                            weekdays.retain(|x| *x != j + 1);
                            if v {
                                weekdays.push(j + 1);
                                weekdays.sort();
                            }
                        }
                    }
                    _ => return (Save::No, Refresh::Soft),
                }
                (Save::Now, Refresh::Soft)
            }

            Msg::Text(key, text) => {
                let d = &mut s.draft;
                let parts: Vec<&str> = key.split('.').collect();
                let idx = parts.get(1).and_then(|x| x.parse::<usize>().ok());
                let field = parts.last().copied().unwrap_or("");
                match parts.first().copied().unwrap_or("") {
                    "general" => {
                        let (what, slot) = match field {
                            "hover-delay" => ("The hover delay", &mut d.general.hover_delay),
                            "autohide-delay" => ("The hiding delay", &mut d.general.autohide_delay),
                            "trigger-interval" => {
                                ("The trigger interval", &mut d.general.trigger_interval)
                            }
                            _ => return (Save::No, Refresh::Soft),
                        };
                        match num(&text, what) {
                            Ok(v) => *slot = v,
                            Err(e) => return fail(s, e),
                        }
                    }
                    "spacer" => {
                        let Some(sp) = idx.and_then(|i| d.spacers.get_mut(i)) else {
                            return (Save::No, Refresh::Soft);
                        };
                        if field == "label" {
                            sp.label = text;
                        } else {
                            match num(&text, "A spacer's width") {
                                Ok(v) => sp.width = v,
                                Err(e) => return fail(s, e),
                            }
                        }
                    }
                    "group" => {
                        let Some(g) = idx.and_then(|i| d.groups.get_mut(i)) else {
                            return (Save::No, Refresh::Soft);
                        };
                        if field == "name" {
                            g.name = text;
                        } else {
                            g.symbol = if text.trim().is_empty() {
                                "square.grid.2x2".into()
                            } else {
                                text.trim().into()
                            };
                        }
                    }
                    "trigger" => {
                        let Some(t) = d.triggers.get_mut(s.sel_trigger) else {
                            return (Save::No, Refresh::Soft);
                        };
                        if field == "name" {
                            t.name = text;
                        } else {
                            let v = match num(&text, "How long items keep showing") {
                                Ok(v) => v,
                                Err(e) => return fail(s, e),
                            };
                            if let TriggerAction::ShowItems { linger, .. } = &mut t.action {
                                *linger = v;
                            }
                        }
                    }
                    "cond" => {
                        let Some(c) = idx
                            .and_then(|i| d.triggers.get_mut(s.sel_trigger)?.conditions.get_mut(i))
                        else {
                            return (Save::No, Refresh::Soft);
                        };
                        match (c, field) {
                            (
                                Condition::BatteryBelow { percent }
                                | Condition::BatteryAbove { percent },
                                _,
                            ) => {
                                match text.trim().parse::<u8>() {
                                    Ok(v) if v <= 100 => *percent = v,
                                    _ => return fail(
                                        s,
                                        "The battery level must be a whole number from 0 to 100."
                                            .into(),
                                    ),
                                }
                            }
                            (Condition::WifiNetwork { ssid }, _) => *ssid = text,
                            (
                                Condition::AppFrontmost { bundle_id }
                                | Condition::AppRunning { bundle_id },
                                _,
                            ) => *bundle_id = text.trim().into(),
                            (Condition::Script { command, .. }, "a") => *command = text,
                            (
                                Condition::Script {
                                    output_contains, ..
                                },
                                _,
                            ) => *output_contains = (!text.is_empty()).then_some(text),
                            (
                                Condition::TimeWindow {
                                    start_minute,
                                    end_minute,
                                    ..
                                },
                                f,
                            ) => match parse_time(&text) {
                                Some(m) if f == "start" => *start_minute = m,
                                Some(m) => *end_minute = m,
                                None => return fail(s, "Times look like 09:30 or 17:00.".into()),
                            },
                            (Condition::DisplayConnected { name }, _) => *name = text,
                            (Condition::ItemImageChanged { item }, _) => {
                                *item = ItemId(text.trim().into())
                            }
                            _ => {}
                        }
                    }
                    "profile" => {
                        // Renames apply as you type, whenever the name is usable.
                        let name = text.trim().to_string();
                        let Some(old) = d.profiles.get(s.sel_profile).map(|p| p.name.clone())
                        else {
                            return (Save::No, Refresh::Soft);
                        };
                        if name.is_empty()
                            || name == old
                            || d.profiles.iter().any(|p| p.name == name)
                        {
                            return (Save::No, Refresh::Soft);
                        }
                        d.profiles[s.sel_profile].name = name.clone();
                        if d.active_profile.as_deref() == Some(old.as_str()) {
                            d.active_profile = Some(name.clone());
                        }
                        if d.general.launch_profile.as_deref() == Some(old.as_str()) {
                            d.general.launch_profile = Some(name.clone());
                        }
                        for t in &mut d.triggers {
                            if let TriggerAction::ApplyProfile { name: n } = &mut t.action {
                                if *n == old {
                                    *n = name.clone();
                                }
                            }
                        }
                    }
                    "look" => {
                        let target = parts.get(1).copied().unwrap_or("");
                        let value: Option<f64> = text.trim().parse().ok();
                        let a = &mut d.appearance;
                        match target {
                            "angle" => {
                                if let (Fill::Gradient { angle, .. }, Some(v)) =
                                    (&mut a.fill, value)
                                {
                                    *angle = v;
                                }
                            }
                            "radius" => a.corner_radius = value.unwrap_or(a.corner_radius),
                            "margin" => a.margin = value.unwrap_or(a.margin),
                            "bw" => match num(&text, "The border width") {
                                Ok(v) => {
                                    if let Some(b) = &mut a.border {
                                        b.1 = v;
                                    }
                                }
                                Err(e) => return fail(s, e),
                            },
                            "spacing" => {
                                if let Some(v) = value {
                                    d.general.item_spacing = Some(v.round().max(0.0) as u32);
                                }
                            }
                            which => {
                                let slot: Option<&mut Rgba> =
                                    match (which, &mut a.fill, &mut a.border) {
                                        ("c1", Fill::Solid { color }, _) => Some(color),
                                        ("c1", Fill::Gradient { stops, .. }, _) => {
                                            stops.first_mut().map(|s| &mut s.1)
                                        }
                                        ("c2", Fill::Gradient { stops, .. }, _) => {
                                            stops.last_mut().map(|s| &mut s.1)
                                        }
                                        ("bc", _, Some((c, _))) => Some(c),
                                        _ => None,
                                    };
                                let Some(c) = slot else {
                                    return (Save::No, Refresh::Soft);
                                };
                                if field == "alpha" {
                                    c.3 = value.unwrap_or(c.3 * 100.0).clamp(0.0, 100.0) / 100.0;
                                } else {
                                    // Only whole colours; ignore what's still being typed.
                                    let t = text.trim().trim_start_matches('#');
                                    match (t.len(), Rgba::from_hex(t)) {
                                        (6, Some(n)) => *c = Rgba(n.0, n.1, n.2, c.3),
                                        _ => return (Save::No, Refresh::Soft),
                                    }
                                }
                            }
                        }
                    }
                    _ => return (Save::No, Refresh::Soft),
                }
                (Save::Soon, Refresh::Soft)
            }

            Msg::Pick(key, i) => {
                let parts: Vec<&str> = key.split('.').collect();
                let idx = parts.get(1).and_then(|x| x.parse::<usize>().ok());
                let n = i.max(0) as usize;
                let d = &mut s.draft;
                match parts.first().copied().unwrap_or("") {
                    "general" if key.ends_with("new-section") => {
                        d.general.new_item_section =
                            Section::ALL.get(n).copied().unwrap_or_default()
                    }
                    "general" => {
                        d.general.launch_profile = if i <= 0 {
                            None
                        } else {
                            d.profiles.get(n - 1).map(|p| p.name.clone())
                        }
                    }
                    "itemkey" => {
                        let Some(id) = s.item_ids.get(n).cloned() else {
                            return (Save::No, Refresh::Soft);
                        };
                        let Some(combo) = idx.and_then(|k| d.hotkeys.items.keys().nth(k).cloned())
                        else {
                            return (Save::No, Refresh::Soft);
                        };
                        d.hotkeys.items.insert(combo, id);
                    }
                    "cond" => {
                        let field = parts.get(2).copied().unwrap_or("");
                        let Some(c) = idx
                            .and_then(|k| d.triggers.get_mut(s.sel_trigger)?.conditions.get_mut(k))
                        else {
                            return (Save::No, Refresh::Soft);
                        };
                        match field {
                            "kind" => {
                                if cond_kind(c) != i {
                                    *c = default_cond(i);
                                }
                            }
                            "app" => {
                                if let (
                                    Condition::AppFrontmost { bundle_id }
                                    | Condition::AppRunning { bundle_id },
                                    Some(id),
                                ) = (c, n.checked_sub(1).and_then(|n| s.app_ids.get(n)))
                                {
                                    *bundle_id = id.clone();
                                }
                            }
                            _ => {
                                if let (Condition::DisplayConnected { name }, Some(dn)) =
                                    (c, n.checked_sub(1).and_then(|n| s.displays.get(n)))
                                {
                                    *name = dn.clone();
                                }
                            }
                        }
                    }
                    "trigger" => {
                        let name = d.profiles.get(n).map(|p| p.name.clone());
                        if let (Some(t), Some(name)) = (d.triggers.get_mut(s.sel_trigger), name) {
                            t.action = TriggerAction::ApplyProfile { name };
                        }
                    }
                    "look" => {
                        let a = &mut d.appearance;
                        let (c1, c2) = match &a.fill {
                            Fill::Solid { color } => (*color, Rgba(0.05, 0.4, 0.55, 0.55)),
                            Fill::Gradient { stops, .. } => (
                                stops
                                    .first()
                                    .map(|s| s.1)
                                    .unwrap_or(Rgba(0.35, 0.2, 0.6, 0.55)),
                                stops
                                    .last()
                                    .map(|s| s.1)
                                    .unwrap_or(Rgba(0.05, 0.4, 0.55, 0.55)),
                            ),
                            Fill::None => (Rgba(0.35, 0.2, 0.6, 0.55), Rgba(0.05, 0.4, 0.55, 0.55)),
                        };
                        a.fill = match i {
                            0 => Fill::None,
                            1 => Fill::Solid { color: c1 },
                            _ => Fill::Gradient {
                                stops: vec![(0.0, c1), (1.0, c2)],
                                angle: 0.0,
                            },
                        };
                    }
                    _ => return (Save::No, Refresh::Soft),
                }
                (Save::Now, Refresh::Hard)
            }

            Msg::Act(key) => {
                match key.as_str() {
                    "pane" => {
                        if s.recording.is_some() {
                            s.stop_recording();
                            self.register_hotkeys();
                        }
                        return (Save::No, Refresh::Soft);
                    }
                    "open-accessibility" => {
                        crate::ffi::ax_trusted(true);
                        let _ = std::process::Command::new("/usr/bin/open")
                            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
                            .status();
                        return (Save::No, Refresh::Soft);
                    }
                    "clear-error" => {
                        self.last_error = None;
                        return (Save::No, Refresh::Soft);
                    }
                    "refresh" => {
                        self.rescan();
                        return (Save::No, Refresh::Soft);
                    }
                    "arrange" => {
                        self.flush_draft(s);
                        let _ = self.run_command(Command::Arrange);
                        return (Save::No, Refresh::Soft);
                    }
                    "reveal-config" => {
                        self.save();
                        let _ = std::process::Command::new("/usr/bin/open")
                            .args([
                                "-R",
                                &stowaway_core::config::config_path().to_string_lossy(),
                            ])
                            .status();
                        return (Save::No, Refresh::Soft);
                    }
                    "open-log" => {
                        let home = std::env::var("HOME").unwrap_or_default();
                        let _ = std::process::Command::new("/usr/bin/open")
                            .arg(format!("{home}/Library/Logs/Stowaway.log"))
                            .status();
                        return (Save::No, Refresh::Soft);
                    }
                    "export" => {
                        self.flush_draft(s);
                        deferred.push(Deferred::ExportFile);
                        return (Save::No, Refresh::Soft);
                    }
                    "import" => {
                        self.flush_draft(s);
                        deferred.push(Deferred::ImportFile);
                        return (Save::No, Refresh::Soft);
                    }
                    "reset" => {
                        s.ask(
                            Pending::Reset,
                            "Reset all settings?",
                            "This can't be undone unless you exported your settings.",
                            "Reset",
                            true,
                        );
                        return (Save::No, Refresh::Soft);
                    }
                    "group.add" => {
                        let d = &mut s.draft;
                        let mut name = "New Group".to_string();
                        let mut n = 2;
                        while d.groups.iter().any(|g| g.name == name) {
                            name = format!("New Group {n}");
                            n += 1;
                        }
                        let id = unique_id(d, "group");
                        d.groups.push(Group {
                            id: id.clone(),
                            name,
                            symbol: "square.grid.2x2".into(),
                            members: vec![],
                        });
                        d.layout.shown.push(ItemId(format!("{GROUP}{id}")));
                        s.sel_group = d.groups.len() as i32 - 1;
                    }
                    "itemkey.add" => {
                        let Some(first) = s.item_ids.first().cloned() else {
                            return (Save::No, Refresh::Soft);
                        };
                        let d = &mut s.draft;
                        let free = (1..=9)
                            .map(|n| format!("ctrl+opt+cmd+{n}"))
                            .find(|c| !d.hotkeys.items.contains_key(c));
                        match free {
                            Some(c) => {
                                d.hotkeys.items.insert(c, first);
                            }
                            None => {
                                s.toast("Change one of the existing shortcuts first.", now);
                                return (Save::No, Refresh::Soft);
                            }
                        }
                    }
                    "trigger.add" => {
                        let d = &mut s.draft;
                        let mut name = "New Trigger".to_string();
                        let mut n = 2;
                        while d.triggers.iter().any(|t| t.name == name) {
                            name = format!("New Trigger {n}");
                            n += 1;
                        }
                        let mut t = Trigger::new(&name);
                        t.enabled = false;
                        t.conditions.push(Condition::BatteryBelow { percent: 20 });
                        t.action = TriggerAction::ShowItems {
                            items: vec![],
                            linger: 5.0,
                        };
                        d.triggers.push(t);
                        s.sel_trigger = d.triggers.len() - 1;
                    }
                    "trigger.remove" => {
                        if let Some(t) = s.draft.triggers.get(s.sel_trigger) {
                            let title = format!("Delete “{}”?", t.name);
                            s.ask(
                                Pending::DeleteTrigger(s.sel_trigger),
                                &title,
                                "",
                                "Delete",
                                true,
                            );
                        }
                        return (Save::No, Refresh::Soft);
                    }
                    "cond.add" => {
                        if let Some(t) = s.draft.triggers.get_mut(s.sel_trigger) {
                            t.conditions.push(Condition::OnBattery);
                        }
                    }
                    "profile.add" => {
                        self.flush_draft(s);
                        let mut n = self.cfg.profiles.len() + 1;
                        let mut name = format!("Profile {n}");
                        while self.cfg.profiles.iter().any(|p| p.name == name) {
                            n += 1;
                            name = format!("Profile {n}");
                        }
                        let _ = self.run_command(Command::SaveProfile { name: name.clone() });
                        s.draft = self.cfg.clone();
                        s.sel_profile = s
                            .draft
                            .profiles
                            .iter()
                            .position(|p| p.name == name)
                            .unwrap_or(0);
                        s.toast("Saved the current layout. Give the profile a name.", now);
                        return (Save::No, Refresh::Hard);
                    }
                    "profile.remove" => {
                        if let Some(p) = s.draft.profiles.get(s.sel_profile) {
                            let (title, name) = (format!("Delete “{}”?", p.name), p.name.clone());
                            s.ask(
                                Pending::DeleteProfile(name),
                                &title,
                                "Your menu bar stays as it is.",
                                "Delete",
                                true,
                            );
                        }
                        return (Save::No, Refresh::Soft);
                    }
                    "profile.update" => {
                        if let Some(p) = s.draft.profiles.get(s.sel_profile) {
                            let (title, name) = (
                                format!("Replace “{}” with the current layout?", p.name),
                                p.name.clone(),
                            );
                            s.ask(Pending::UpdateProfile(name), &title, "", "Replace", false);
                        }
                        return (Save::No, Refresh::Soft);
                    }
                    "profile.apply" => {
                        self.flush_draft(s);
                        if let Some(name) =
                            s.draft.profiles.get(s.sel_profile).map(|p| p.name.clone())
                        {
                            if let stowaway_core::automation::Response::Error { message } =
                                self.run_command(Command::ApplyProfile { name })
                            {
                                s.toast(&message, now);
                            }
                            s.draft = self.cfg.clone();
                        }
                        return (Save::No, Refresh::Hard);
                    }
                    _ => return (Save::No, Refresh::Soft),
                }
                (Save::Now, Refresh::Hard)
            }

            Msg::ActAt(key, i) => {
                let n = i.max(0) as usize;
                if let Some(field) = key.strip_prefix("key.clear.") {
                    set_shortcut(s, field, None);
                    return (Save::Now, Refresh::Soft);
                }
                let d = &mut s.draft;
                match key.as_str() {
                    "spacer.add" => {
                        let id = unique_id(d, "spacer");
                        d.spacers.push(Spacer {
                            id: id.clone(),
                            width: 12.0,
                            label: String::new(),
                        });
                        let sec = Section::ALL.get(n).copied().unwrap_or_default();
                        list_mut(d, sec).push(ItemId(format!("{SPACER}{id}")));
                    }
                    "spacer.remove" => {
                        if n < d.spacers.len() {
                            let sp = d.spacers.remove(n);
                            unplace(d, &ItemId(format!("{SPACER}{}", sp.id)));
                        }
                    }
                    "group.select" => {
                        s.sel_group = i;
                        return (Save::No, Refresh::Soft);
                    }
                    "group.remove" => {
                        if n < d.groups.len() {
                            let g = d.groups.remove(n);
                            unplace(d, &ItemId(format!("{GROUP}{}", g.id)));
                            s.sel_group = -1;
                        }
                    }
                    "itemkey.remove" => {
                        if let Some(combo) = d.hotkeys.items.keys().nth(n).cloned() {
                            d.hotkeys.items.remove(&combo);
                        }
                    }
                    "trigger.select" => {
                        s.sel_trigger = n;
                        return (Save::No, Refresh::Hard);
                    }
                    "cond.remove" => {
                        if let Some(t) = d.triggers.get_mut(s.sel_trigger) {
                            if n < t.conditions.len() {
                                t.conditions.remove(n);
                            }
                        }
                    }
                    "profile.select" => {
                        s.sel_profile = n;
                        return (Save::No, Refresh::Hard);
                    }
                    _ => return (Save::No, Refresh::Soft),
                }
                (Save::Now, Refresh::Hard)
            }

            Msg::ToggleId(key, id, on) => {
                let id = ItemId(id);
                let d = &mut s.draft;
                match key.as_str() {
                    "item.remove" => {
                        unplace(d, &id);
                        if let Some(sp) = id.0.strip_prefix(SPACER) {
                            d.spacers.retain(|x| x.id != sp);
                        }
                        if let Some(g) = id.0.strip_prefix(GROUP) {
                            d.groups.retain(|x| x.id != g);
                        }
                        d.known_items.retain(|x| *x != id);
                        return (Save::Now, Refresh::Hard);
                    }
                    "group.member" => {
                        if let Some(g) = d.groups.get_mut(s.sel_group.max(0) as usize) {
                            g.members.retain(|x| *x != id);
                            if on {
                                g.members.push(id);
                            }
                        }
                    }
                    "trigger.item" => {
                        if let Some(TriggerAction::ShowItems { items, .. }) =
                            d.triggers.get_mut(s.sel_trigger).map(|t| &mut t.action)
                        {
                            items.retain(|x| *x != id);
                            if on {
                                items.push(id);
                            }
                        }
                    }
                    _ => return (Save::No, Refresh::Soft),
                }
                (Save::Now, Refresh::Soft)
            }

            Msg::Move(id, section, index) => {
                let id = ItemId(id);
                let d = &mut s.draft;
                let target = Section::ALL
                    .get(section.max(0) as usize)
                    .copied()
                    .unwrap_or_default();
                let mut index = index.max(0) as usize;
                if let Some(from) = d.layout.section_of(&id) {
                    let pos = d
                        .layout
                        .list(from)
                        .iter()
                        .position(|x| *x == id)
                        .unwrap_or(0);
                    if from == target && pos < index {
                        index -= 1;
                    }
                }
                unplace(d, &id);
                let list = list_mut(d, target);
                list.insert(index.min(list.len()), id);
                (Save::Now, Refresh::Hard)
            }

            Msg::Record(field) => {
                if s.recording.as_deref() == Some(field.as_str()) {
                    s.stop_recording();
                    self.register_hotkeys();
                } else {
                    s.start_recording(field);
                }
                (Save::No, Refresh::Soft)
            }
            Msg::RecordHint(h) => {
                s.win.set_record_hint(h.into());
                (Save::No, Refresh::Soft)
            }
            Msg::Recorded(result) => {
                let field = s.recording.clone();
                s.stop_recording();
                self.register_hotkeys();
                match (field, result) {
                    (Some(field), Some(combo)) => {
                        set_shortcut(s, &field, combo);
                        (Save::Now, Refresh::Soft)
                    }
                    _ => (Save::No, Refresh::Soft),
                }
            }

            Msg::Confirm(yes) => {
                s.win.set_confirm_title("".into());
                let Some(p) = s.pending.take() else {
                    return (Save::No, Refresh::Soft);
                };
                if !yes {
                    return (Save::No, Refresh::Soft);
                }
                match p {
                    Pending::DeleteTrigger(i) => {
                        if i < s.draft.triggers.len() {
                            s.draft.triggers.remove(i);
                        }
                        (Save::Now, Refresh::Hard)
                    }
                    Pending::DeleteProfile(name) => {
                        self.flush_draft(s);
                        let _ = self.run_command(Command::DeleteProfile { name });
                        s.draft = self.cfg.clone();
                        (Save::No, Refresh::Hard)
                    }
                    Pending::UpdateProfile(name) => {
                        self.flush_draft(s);
                        let _ = self.run_command(Command::SaveProfile { name });
                        s.draft = self.cfg.clone();
                        s.toast("Profile updated.", now);
                        (Save::No, Refresh::Hard)
                    }
                    Pending::Reset => {
                        s.save_at = None;
                        s.draft = Config::default();
                        s.toast("Settings reset.", now);
                        (Save::Now, Refresh::Hard)
                    }
                }
            }

            Msg::Closed => {
                if s.recording.is_some() {
                    s.stop_recording();
                    self.register_hotkeys();
                }
                self.flush_draft(s);
                (Save::No, Refresh::Soft)
            }
        }
    }

    // -- showing the configuration ------------------------------------------

    /// The name and description of an item id, and whether it's missing.
    fn describe(&self, cfg: &Config, id: &ItemId) -> (String, String, bool) {
        if let Some(sid) = id.0.strip_prefix(SPACER) {
            let sp = cfg.spacers.iter().find(|s| s.id == sid);
            let name = sp
                .map(|s| s.label.clone())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| "Spacer".into());
            return (
                name,
                sp.map(|s| format!("{} pt gap", fmt_num(s.width)))
                    .unwrap_or_default(),
                false,
            );
        }
        if let Some(gid) = id.0.strip_prefix(GROUP) {
            let g = cfg.groups.iter().find(|g| g.id == gid);
            let count = g.map(|g| g.members.len()).unwrap_or(0);
            let sub = if count == 1 {
                "1 item".to_string()
            } else {
                format!("{count} items")
            };
            return (
                g.map(|g| g.name.clone()).unwrap_or_else(|| "Group".into()),
                sub,
                false,
            );
        }
        if let Some(it) = self.items.iter().find(|i| i.id == *id) {
            let sub = if it.subtitle.is_empty() {
                it.bundle_id.clone()
            } else {
                it.subtitle.clone()
            };
            return (it.name.clone(), sub, false);
        }
        let owner = id.owner().to_string();
        let rest =
            id.0.strip_prefix(&format!("{owner}/"))
                .unwrap_or("")
                .to_string();
        (
            if rest.is_empty() { owner.clone() } else { rest },
            format!("{owner} · not running"),
            true,
        )
    }

    fn chip(&mut self, cfg: &Config, id: &ItemId) -> Chip {
        let (name, sub, missing) = self.describe(cfg, id);
        let own = id.0.starts_with(SPACER) || id.0.starts_with(GROUP);
        let item = self.items.iter().find(|i| i.id == *id).cloned();
        // Our own spacers and groups get a glyph, not Stowaway's app icon.
        let icon = item
            .as_ref()
            .filter(|_| !own)
            .and_then(|i| self.icons.get(i));
        let glyph = if id.0.starts_with(SPACER) {
            "↔"
        } else if id.0.starts_with(GROUP) {
            "▦"
        } else {
            "•"
        };
        Chip {
            id: id.0.clone().into(),
            name: name.into(),
            sub: sub.into(),
            has_icon: icon.is_some(),
            icon: icon.unwrap_or_default(),
            glyph: glyph.into(),
            missing,
            locked: item.as_ref().is_some_and(|i| i.unmovable_reason.is_some()),
            removable: missing || own,
        }
    }

    /// Every item that can be picked: those in the layout, then any others
    /// on screen. Our own items aren't included.
    fn pickable(&self, cfg: &Config) -> Vec<ItemId> {
        let mut ids: Vec<ItemId> = Section::ALL
            .iter()
            .flat_map(|s| cfg.layout.list(*s).iter().cloned())
            .collect();
        for it in &self.items {
            if !ids.contains(&it.id) {
                ids.push(it.id.clone());
            }
        }
        ids.retain(|id| !id.0.starts_with("stowaway"));
        ids
    }

    fn checks(&self, cfg: &Config, ids: &[ItemId], selected: &[ItemId]) -> Vec<Check> {
        ids.iter()
            .map(|id| {
                let (name, sub, _) = self.describe(cfg, id);
                Check {
                    id: id.0.clone().into(),
                    label: name.into(),
                    sub: sub.into(),
                    checked: selected.contains(id),
                }
            })
            .collect()
    }

    pub(super) fn render_settings(&mut self, s: &mut Settings, refresh: Refresh) {
        s.last_render = self.now();
        let cfg = s.draft.clone();

        // Banners
        sync(&s.m.errors, strings(s.errors.clone()));
        s.win.set_ax_ok(crate::ffi::ax_trusted(false));
        s.win.set_override_text(
            self.overrides
                .active()
                .map(|(t, p)| {
                    format!("The trigger “{t}” is temporarily applying the profile “{p}”. Layout changes made now aren't saved.")
                })
                .unwrap_or_default()
                .into(),
        );
        s.win
            .set_last_error(self.last_error.clone().unwrap_or_default().into());

        // General
        let g = &cfg.general;
        let launch_index = g
            .launch_profile
            .as_ref()
            .and_then(|n| cfg.profiles.iter().position(|p| &p.name == n))
            .map(|i| i as i32 + 1)
            .unwrap_or(0);
        sync(
            &s.m.launch_choices,
            strings(
                std::iter::once("None".to_string())
                    .chain(cfg.profiles.iter().map(|p| p.name.clone())),
            ),
        );
        s.win.set_g(GeneralData {
            tray: g.reveal_style == RevealStyle::Tray,
            auto_tray: g.auto_tray_when_overflowing,
            hover: g.show_on_hover,
            hover_delay: fmt_num(g.hover_delay).into(),
            empty_click: g.show_on_empty_click,
            scroll: g.show_on_scroll,
            autohide: g.autohide,
            autohide_delay: fmt_num(g.autohide_delay).into(),
            new_section: Section::ALL
                .iter()
                .position(|x| *x == g.new_item_section)
                .unwrap_or(0) as i32,
            overflow: g.automatic_overflow,
            hide_control: g.hide_control_item,
            launch_profile: launch_index,
            trigger_interval: fmt_num(g.trigger_interval).into(),
        });

        // Menu Bar Items
        let visible = |id: &ItemId| !id.0.starts_with("stowaway/");
        let mut col = |sec: Section| -> Vec<Chip> {
            cfg.layout
                .list(sec)
                .iter()
                .filter(|id| visible(id))
                .map(|id| self.chip(&cfg, id))
                .collect()
        };
        let (shown, hidden, always) = (
            col(Section::Shown),
            col(Section::Hidden),
            col(Section::AlwaysHidden),
        );
        sync(&s.m.shown, shown);
        sync(&s.m.hidden, hidden);
        sync(&s.m.always, always);
        let status = if self.arranging.is_some() {
            "Arranging your menu bar…".to_string()
        } else if !crate::ffi::ax_trusted(false) {
            "Turn on Accessibility access to see your menu bar items.".to_string()
        } else {
            format!(
                "{} items found",
                self.items
                    .iter()
                    .filter(|i| !i.id.0.starts_with("stowaway"))
                    .count()
            )
        };
        s.win.set_items_status(status.into());
        sync(
            &s.m.spacers,
            cfg.spacers
                .iter()
                .map(|sp| SpacerRow {
                    label: sp.label.clone().into(),
                    width: fmt_num(sp.width).into(),
                })
                .collect(),
        );
        sync(
            &s.m.groups,
            cfg.groups
                .iter()
                .map(|g| GroupRow {
                    name: g.name.clone().into(),
                    symbol: g.symbol.clone().into(),
                    count: g.members.len() as i32,
                })
                .collect(),
        );
        if s.sel_group >= cfg.groups.len() as i32 {
            s.sel_group = -1;
        }
        s.win.set_sel_group(s.sel_group);
        let pickable = self.pickable(&cfg);
        let members = cfg
            .groups
            .get(s.sel_group.max(0) as usize)
            .map(|g| g.members.clone())
            .unwrap_or_default();
        sync(&s.m.group_members, self.checks(&cfg, &pickable, &members));

        // Hotkeys
        let h = &cfg.hotkeys;
        let value = |f: &str| -> Option<String> {
            match f {
                "toggle_hidden" => h.toggle_hidden.clone(),
                "toggle_always_hidden" => h.toggle_always_hidden.clone(),
                "show_all" => h.show_all.clone(),
                "search" => h.search.clone(),
                "focus" => h.focus.clone(),
                _ => h.tray.clone(),
            }
        };
        sync(
            &s.m.keys,
            KEY_FIELDS
                .iter()
                .map(|(f, label, hint)| KeyRow {
                    field: (*f).into(),
                    label: (*label).into(),
                    hint: (*hint).into(),
                    pretty: value(f)
                        .as_deref()
                        .map(hotkey::pretty)
                        .unwrap_or_default()
                        .into(),
                })
                .collect(),
        );
        s.item_ids = pickable.clone();
        sync(
            &s.m.item_choices,
            strings(pickable.iter().map(|id| {
                let (n, sub, _) = self.describe(&cfg, id);
                format!("{n} — {sub}")
            })),
        );
        sync(
            &s.m.item_keys,
            h.items
                .iter()
                .map(|(combo, id)| ItemKey {
                    pretty: hotkey::pretty(combo).into(),
                    item: pickable
                        .iter()
                        .position(|x| x == id)
                        .map(|i| i as i32)
                        .unwrap_or(-1),
                })
                .collect(),
        );

        // Triggers
        if s.sel_trigger >= cfg.triggers.len() {
            s.sel_trigger = cfg.triggers.len().saturating_sub(1);
        }
        sync(
            &s.m.trig_rows,
            cfg.triggers
                .iter()
                .map(|t| NameRow {
                    name: if t.name.is_empty() {
                        "Untitled".into()
                    } else {
                        t.name.clone().into()
                    },
                    live: t.enabled,
                    mark: false,
                })
                .collect(),
        );
        s.win.set_sel_trigger(s.sel_trigger as i32);
        sync(
            &s.m.profile_names,
            strings(cfg.profiles.iter().map(|p| p.name.clone())),
        );
        let t = cfg.triggers.get(s.sel_trigger);
        s.win.set_trig(match t {
            None => TriggerData::default(),
            Some(t) => TriggerData {
                exists: true,
                name: t.name.clone().into(),
                enabled: t.enabled,
                any: t.mode == Match::Any,
                show: matches!(t.action, TriggerAction::ShowItems { .. }),
                linger: match &t.action {
                    TriggerAction::ShowItems { linger, .. } => fmt_num(*linger).into(),
                    _ => "5".into(),
                },
                profile: match &t.action {
                    TriggerAction::ApplyProfile { name } => cfg
                        .profiles
                        .iter()
                        .position(|p| &p.name == name)
                        .map(|i| i as i32)
                        .unwrap_or(-1),
                    _ => -1,
                },
            },
        });
        sync(
            &s.m.conds,
            t.map(|t| t.conditions.iter().map(cond_row).collect())
                .unwrap_or_default(),
        );
        let shown_items = match t.map(|t| &t.action) {
            Some(TriggerAction::ShowItems { items, .. }) => items.clone(),
            _ => vec![],
        };
        sync(&s.m.trig_items, self.checks(&cfg, &pickable, &shown_items));
        let mut apps: Vec<(String, String)> = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|a| {
                a.activationPolicy() == objc2_app_kit::NSApplicationActivationPolicy::Regular
            })
            .filter_map(|a| {
                Some((
                    a.bundleIdentifier()?.to_string(),
                    a.localizedName().map(|s| s.to_string()).unwrap_or_default(),
                ))
            })
            .collect();
        apps.sort_by_key(|a| a.1.to_lowercase());
        apps.dedup();
        s.app_ids = apps.iter().map(|a| a.0.clone()).collect();
        sync(
            &s.m.app_choices,
            strings(
                std::iter::once("Choose a running app…".to_string())
                    .chain(apps.iter().map(|(_, n)| n.clone())),
            ),
        );
        s.displays = super::system::display_names(self.mtm);
        sync(
            &s.m.display_choices,
            strings(
                std::iter::once("Choose a display…".to_string()).chain(s.displays.iter().cloned()),
            ),
        );

        // Profiles
        if s.sel_profile >= cfg.profiles.len() {
            s.sel_profile = cfg.profiles.len().saturating_sub(1);
        }
        sync(
            &s.m.prof_rows,
            cfg.profiles
                .iter()
                .map(|p| NameRow {
                    name: p.name.clone().into(),
                    live: false,
                    mark: cfg.active_profile.as_deref() == Some(p.name.as_str()),
                })
                .collect(),
        );
        s.win.set_sel_profile(s.sel_profile as i32);
        let p = cfg.profiles.get(s.sel_profile);
        s.win.set_prof(match p {
            None => ProfileData::default(),
            Some(p) => {
                let l = &p.layout;
                ProfileData {
                    exists: true,
                    name: p.name.clone().into(),
                    summary: format!(
                        "{} shown · {} hidden · {} always hidden",
                        l.shown.len(),
                        l.hidden.len(),
                        l.always_hidden.len()
                    )
                    .into(),
                    pretty: p
                        .hotkey
                        .as_deref()
                        .map(hotkey::pretty)
                        .unwrap_or_default()
                        .into(),
                    displays_on: p.displays.is_some(),
                    displays_text: match &p.displays {
                        Some(d) => d.join(", "),
                        None => format!("Currently connected: {}", s.displays.join(", ")),
                    }
                    .into(),
                    launch: cfg.general.launch_profile.as_deref() == Some(p.name.as_str()),
                }
            }
        });
        let names = |ids: &[ItemId]| -> Vec<SharedString> {
            ids.iter()
                .filter(|id| visible(id))
                .map(|id| self.describe(&cfg, id).0.into())
                .collect()
        };
        let (ps, ph, pa) = p
            .map(|p| {
                (
                    names(&p.layout.shown),
                    names(&p.layout.hidden),
                    names(&p.layout.always_hidden),
                )
            })
            .unwrap_or_default();
        sync(&s.m.prof_shown, ps);
        sync(&s.m.prof_hidden, ph);
        sync(&s.m.prof_always, pa);

        // Appearance
        let a = &cfg.appearance;
        let none = Rgba(0.35, 0.2, 0.6, 0.55);
        let (fill, c1, c2, angle) = match &a.fill {
            Fill::None => (0, none, none, 0.0),
            Fill::Solid { color } => (1, *color, *color, 0.0),
            Fill::Gradient { stops, angle } => {
                let first = stops.first().map(|s| s.1).unwrap_or(none);
                (2, first, stops.last().map(|s| s.1).unwrap_or(first), *angle)
            }
        };
        let (bc, bw) = a.border.unwrap_or((Rgba(1.0, 1.0, 1.0, 0.2), 1.0));
        s.win.set_look(LookData {
            enabled: a.enabled,
            fill,
            c1: ui::color(c1),
            c1_hex: hex(c1).into(),
            c1_alpha: (c1.3 * 100.0) as f32,
            c2: ui::color(c2),
            c2_hex: hex(c2).into(),
            c2_alpha: (c2.3 * 100.0) as f32,
            angle: angle as f32,
            pill: a.shape == BarShape::Pill,
            radius: a.corner_radius as f32,
            margin: a.margin as f32,
            border: a.border.is_some(),
            bc: ui::color(bc),
            bc_hex: hex(bc).into(),
            bc_alpha: (bc.3 * 100.0) as f32,
            bw: fmt_num(bw).into(),
            shadow: a.shadow,
            spacing_custom: cfg.general.item_spacing.is_some(),
            spacing: cfg.general.item_spacing.unwrap_or(8) as f32,
        });

        // Advanced
        s.win.set_config_path(
            stowaway_core::config::config_path()
                .to_string_lossy()
                .to_string()
                .into(),
        );

        if refresh == Refresh::Hard {
            s.epoch += 1;
            s.win
                .set_epoch(ModelRc::from(Rc::new(VecModel::from(vec![s.epoch]))));
        }
    }
}

/// Sets a shortcut in the draft. `field` names a hotkey, `item:<n>` an item
/// shortcut, or `profile` the selected profile's.
fn set_shortcut(s: &mut Settings, field: &str, combo: Option<String>) {
    let sel_profile = s.sel_profile;
    let d = &mut s.draft;
    let h = &mut d.hotkeys;
    match field {
        "toggle_hidden" => h.toggle_hidden = combo,
        "toggle_always_hidden" => h.toggle_always_hidden = combo,
        "show_all" => h.show_all = combo,
        "search" => h.search = combo,
        "focus" => h.focus = combo,
        "tray" => h.tray = combo,
        "profile" => {
            if let Some(p) = d.profiles.get_mut(sel_profile) {
                p.hotkey = combo;
            }
        }
        f => {
            let Some(n) = f
                .strip_prefix("item:")
                .and_then(|n| n.parse::<usize>().ok())
            else {
                return;
            };
            let Some((old, id)) = h.items.iter().nth(n).map(|(k, v)| (k.clone(), v.clone())) else {
                return;
            };
            h.items.remove(&old);
            if let Some(c) = combo {
                h.items.insert(c, id);
            }
        }
    }
}

/// Saves a PNG of every settings page into `dir`. A development aid, run
/// with `Stowaway --snapshot-settings <dir>`; it quits when done.
pub fn snapshot_pages(win: SettingsWindow, dir: std::path::PathBuf, dark: bool) {
    fn step(win: SettingsWindow, dir: std::path::PathBuf, page: i32, dark: bool) {
        if page > 6 {
            let _ = slint::quit_event_loop();
            return;
        }
        win.set_pane(page);
        slint::Timer::single_shot(std::time::Duration::from_millis(600), move || {
            match win.window().take_snapshot() {
                Ok(buf) => {
                    let name = format!("page-{page}{}.png", if dark { "-dark" } else { "" });
                    let img = image::RgbaImage::from_raw(
                        buf.width(),
                        buf.height(),
                        buf.as_bytes().to_vec(),
                    );
                    if let Some(img) = img {
                        if let Err(e) = img.save(dir.join(&name)) {
                            logf!("snapshot {name}: {e}");
                        }
                    }
                }
                Err(e) => logf!("snapshot: {e}"),
            }
            step(win, dir, page + 1, dark);
        });
    }
    slint::Timer::single_shot(std::time::Duration::from_millis(1200), move || {
        step(win, dir, 0, dark)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time("09:30"), Some(570));
        assert_eq!(parse_time(" 7:05 "), Some(425));
        assert_eq!(parse_time("24:00"), None);
        assert_eq!(parse_time("nine"), None);
        assert_eq!(time(1020), "17:00");
    }

    #[test]
    fn weekday_mask() {
        let row = cond_row(&Condition::TimeWindow {
            start_minute: 0,
            end_minute: 60,
            weekdays: vec![1, 7],
        });
        assert_eq!(row.days, 1 | 64);
    }

    #[test]
    fn numbers_and_colours() {
        assert_eq!(fmt_num(15.0), "15");
        assert_eq!(fmt_num(0.4), "0.4");
        assert_eq!(num("1,5", "x"), Ok(1.5));
        assert!(num("abc", "x").is_err());
        assert_eq!(hex(Rgba(1.0, 0.0, 0.5, 0.3)), "#ff0080");
    }

    #[test]
    fn moving_within_a_section_accounts_for_the_gap() {
        let mut cfg = Config::default();
        cfg.layout.shown = vec![ItemId("a".into()), ItemId("b".into()), ItemId("c".into())];
        // Drop "a" between "b" and "c": displayed index 2.
        let id = ItemId("a".into());
        let mut index = 2;
        let pos = cfg.layout.shown.iter().position(|x| *x == id).unwrap();
        if pos < index {
            index -= 1;
        }
        unplace(&mut cfg, &id);
        cfg.layout.shown.insert(index, id);
        let ids: Vec<&str> = cfg.layout.shown.iter().map(|i| i.0.as_str()).collect();
        assert_eq!(ids, ["b", "a", "c"]);
    }
}
