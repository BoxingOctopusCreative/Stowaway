//! Persistent configuration: layout, profiles, triggers, hotkeys, appearance.

use crate::model::{ItemId, Section};
use crate::triggers::Trigger;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CONFIG_VERSION: u32 = 1;

/// Where revealed hidden items appear relative to the shown items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShowBehaviour {
    #[default]
    InPlace,
    AtEnd,
    AtStart,
}

/// How hidden items are presented when revealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RevealStyle {
    /// Expand the items in the menu bar itself.
    #[default]
    InMenuBar,
    /// Show them in a floating tray under the menu bar.
    Tray,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub autohide: bool,
    /// Seconds before temporarily shown items hide again.
    pub autohide_delay: f64,
    pub show_behaviour: ShowBehaviour,
    pub reveal_style: RevealStyle,
    /// Switch to the tray automatically when the reveal would not fit.
    pub auto_tray_when_overflowing: bool,
    pub show_on_hover: bool,
    pub hover_delay: f64,
    pub show_on_empty_click: bool,
    pub show_on_scroll: bool,
    /// Hide shown items while hidden ones are revealed.
    pub hide_shown_when_revealing: bool,
    pub automatic_overflow: bool,
    pub hide_control_item: bool,
    /// Section that new, unknown items go to.
    pub new_item_section: Section,
    /// Seconds between trigger evaluations.
    pub trigger_interval: f64,
    pub launch_profile: Option<String>,
    /// Menu bar item spacing in points (`None` means the system default).
    pub item_spacing: Option<u32>,
    pub hide_notifications: bool,
}

impl Default for General {
    fn default() -> Self {
        General {
            autohide: true,
            autohide_delay: 15.0,
            show_behaviour: ShowBehaviour::InPlace,
            reveal_style: RevealStyle::InMenuBar,
            auto_tray_when_overflowing: true,
            show_on_hover: false,
            hover_delay: 0.4,
            show_on_empty_click: true,
            show_on_scroll: false,
            hide_shown_when_revealing: false,
            automatic_overflow: false,
            hide_control_item: false,
            new_item_section: Section::Shown,
            trigger_interval: 5.0,
            launch_profile: None,
            item_spacing: None,
            hide_notifications: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spacer {
    pub id: String,
    pub width: f64,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// SF Symbol name used for the group's own item.
    #[serde(default = "default_group_symbol")]
    pub symbol: String,
    pub members: Vec<ItemId>,
}

fn default_group_symbol() -> String {
    "square.grid.2x2".into()
}

/// The authored arrangement: an ordered list of ids for each section.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub shown: Vec<ItemId>,
    pub hidden: Vec<ItemId>,
    pub always_hidden: Vec<ItemId>,
}

impl Layout {
    pub fn section_of(&self, id: &ItemId) -> Option<Section> {
        if self.shown.contains(id) {
            Some(Section::Shown)
        } else if self.hidden.contains(id) {
            Some(Section::Hidden)
        } else if self.always_hidden.contains(id) {
            Some(Section::AlwaysHidden)
        } else {
            None
        }
    }

    pub fn list(&self, s: Section) -> &Vec<ItemId> {
        match s {
            Section::Shown => &self.shown,
            Section::Hidden => &self.hidden,
            Section::AlwaysHidden => &self.always_hidden,
        }
    }

    pub fn list_mut(&mut self, s: Section) -> &mut Vec<ItemId> {
        match s {
            Section::Shown => &mut self.shown,
            Section::Hidden => &mut self.hidden,
            Section::AlwaysHidden => &mut self.always_hidden,
        }
    }

    pub fn remove(&mut self, id: &ItemId) {
        for s in Section::ALL {
            self.list_mut(s).retain(|x| x != id);
        }
    }

    /// Moves `id` into `section` at `index` (clamped). `None` means the end.
    pub fn place(&mut self, id: ItemId, section: Section, index: Option<usize>) {
        self.remove(&id);
        let list = self.list_mut(section);
        let i = index.unwrap_or(list.len()).min(list.len());
        list.insert(i, id);
    }

    pub fn all(&self) -> impl Iterator<Item = (&ItemId, Section)> {
        Section::ALL
            .into_iter()
            .flat_map(move |s| self.list(s).iter().map(move |id| (id, s)))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub layout: Layout,
    /// Turn this profile on automatically when exactly these displays are attached.
    #[serde(default)]
    pub displays: Option<Vec<String>>,
    #[serde(default)]
    pub hotkey: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub toggle_hidden: Option<String>,
    pub toggle_always_hidden: Option<String>,
    pub show_all: Option<String>,
    pub search: Option<String>,
    pub focus: Option<String>,
    pub tray: Option<String>,
    /// Per-item "show and click" shortcuts.
    pub items: BTreeMap<String, ItemId>,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Hotkeys {
            toggle_hidden: Some("ctrl+opt+cmd+b".into()),
            toggle_always_hidden: Some("ctrl+opt+shift+cmd+b".into()),
            show_all: None,
            search: Some("ctrl+opt+cmd+space".into()),
            focus: None,
            tray: None,
            items: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgba(pub f64, pub f64, pub f64, pub f64);

impl Rgba {
    /// Parses `#rrggbb` or `#rrggbbaa`.
    pub fn from_hex(s: &str) -> Option<Rgba> {
        let s = s.trim().trim_start_matches('#');
        if !(s.len() == 6 || s.len() == 8) || !s.is_ascii() {
            return None;
        }
        let byte = |i: usize| {
            u8::from_str_radix(&s[i..i + 2], 16)
                .ok()
                .map(|b| b as f64 / 255.0)
        };
        let a = if s.len() == 8 { byte(6)? } else { 1.0 };
        Some(Rgba(byte(0)?, byte(2)?, byte(4)?, a))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Fill {
    #[default]
    None,
    Solid {
        color: Rgba,
    },
    Gradient {
        stops: Vec<(f64, Rgba)>,
        angle: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BarShape {
    #[default]
    Full,
    /// A rounded capsule inset from the screen edges.
    Pill,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub enabled: bool,
    pub fill: Fill,
    pub border: Option<(Rgba, f64)>,
    pub shadow: bool,
    pub shape: BarShape,
    pub corner_radius: f64,
    pub margin: f64,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            enabled: false,
            fill: Fill::None,
            border: None,
            shadow: false,
            shape: BarShape::Full,
            corner_radius: 8.0,
            margin: 4.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub general: General,
    pub layout: Layout,
    pub spacers: Vec<Spacer>,
    pub groups: Vec<Group>,
    pub profiles: Vec<Profile>,
    pub active_profile: Option<String>,
    pub triggers: Vec<Trigger>,
    pub hotkeys: Hotkeys,
    pub appearance: Appearance,
    /// Ids the app has seen before, so it can tell a new item from a known one.
    pub known_items: Vec<ItemId>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: CONFIG_VERSION,
            general: General::default(),
            layout: Layout::default(),
            spacers: vec![],
            groups: vec![],
            profiles: vec![],
            active_profile: None,
            triggers: vec![],
            hotkeys: Hotkeys::default(),
            appearance: Appearance::default(),
            known_items: vec![],
        }
    }
}

pub fn support_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/tmp".into());
    home.join("Library/Application Support/Stowaway")
}

pub fn config_path() -> PathBuf {
    support_dir().join("config.json")
}

pub fn socket_path() -> PathBuf {
    support_dir().join("control.sock")
}

impl Config {
    pub fn load_from(path: &Path) -> Result<Config> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let cfg: Config = serde_json::from_slice(&bytes)
                    .with_context(|| format!("parsing {}", path.display()))?;
                Ok(cfg.migrated())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn load() -> Result<Config> {
        Self::load_from(&config_path())
    }

    /// Writes atomically: to a temporary file first, then renamed into place.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&config_path())
    }

    fn migrated(mut self) -> Config {
        self.version = CONFIG_VERSION;
        self
    }

    /// Merges an exported configuration. Profiles and triggers with clashing
    /// names are kept, under a new name. Imported triggers start disabled.
    pub fn import(&mut self, other: Config) -> ImportSummary {
        let mut summary = ImportSummary::default();
        for mut p in other.profiles {
            p.name = unique_name(&p.name, self.profiles.iter().map(|x| x.name.as_str()));
            self.profiles.push(p);
            summary.profiles += 1;
        }
        for mut t in other.triggers {
            if self.triggers.iter().any(|x| x == &t) {
                summary.skipped_triggers += 1;
                continue;
            }
            t.name = unique_name(&t.name, self.triggers.iter().map(|x| x.name.as_str()));
            t.enabled = false;
            self.triggers.push(t);
            summary.triggers += 1;
        }
        summary
    }

    /// Everything wrong with this configuration, as messages for the user.
    pub fn validate(&self) -> Vec<String> {
        use crate::hotkey::Hotkey;
        use crate::triggers::Action;
        let mut errs = vec![];
        let g = &self.general;
        if !(0.0..=3600.0).contains(&g.autohide_delay) {
            errs.push("Autohide delay must be between 0 and 3600 seconds.".into());
        }
        if !(0.0..=10.0).contains(&g.hover_delay) {
            errs.push("Hover delay must be between 0 and 10 seconds.".into());
        }
        if g.trigger_interval < 1.0 {
            errs.push("Triggers can be checked at most once a second.".into());
        }
        if let Some(p) = &g.launch_profile {
            if self.profile(p).is_none() {
                errs.push(format!("The launch profile “{p}” doesn't exist."));
            }
        }
        if let Some(s) = g.item_spacing {
            if s > 32 {
                errs.push("Item spacing must be 32 points or less.".into());
            }
        }
        let mut keys: Vec<(String, String)> = vec![];
        let h = &self.hotkeys;
        for (label, k) in [
            ("Show hidden items", &h.toggle_hidden),
            ("Show all items", &h.toggle_always_hidden),
            ("Show all (no toggle)", &h.show_all),
            ("Quick Search", &h.search),
            ("Focus mode", &h.focus),
            ("Tray", &h.tray),
        ] {
            if let Some(k) = k {
                keys.push((label.to_string(), k.clone()));
            }
        }
        for (k, id) in &h.items {
            keys.push((format!("Item {id}"), k.clone()));
        }
        for p in &self.profiles {
            if let Some(k) = &p.hotkey {
                keys.push((format!("Profile “{}”", p.name), k.clone()));
            }
        }
        let mut seen: Vec<(Hotkey, String)> = vec![];
        for (label, k) in keys {
            match Hotkey::parse(&k) {
                Err(e) => errs.push(format!("{label}: {e}")),
                Ok(hk) => {
                    if let Some((_, other)) = seen.iter().find(|(x, _)| *x == hk) {
                        errs.push(format!("{label} uses the same shortcut as {other}."));
                    }
                    seen.push((hk, label));
                }
            }
        }
        let mut names = std::collections::BTreeSet::new();
        for p in &self.profiles {
            if p.name.trim().is_empty() {
                errs.push("Every profile needs a name.".into());
            } else if !names.insert(p.name.as_str()) {
                errs.push(format!("There are two profiles called “{}”.", p.name));
            }
        }
        let mut tnames = std::collections::BTreeSet::new();
        for t in &self.triggers {
            if t.name.trim().is_empty() {
                errs.push("Every trigger needs a name.".into());
            } else if !tnames.insert(t.name.as_str()) {
                errs.push(format!("There are two triggers called “{}”.", t.name));
            }
            if t.enabled && t.conditions.is_empty() {
                errs.push(format!("Trigger “{}” has no conditions.", t.name));
            }
            if let Action::ApplyProfile { name } = &t.action {
                if self.profile(name).is_none() {
                    errs.push(format!(
                        "Trigger “{}” applies a profile that doesn't exist: “{name}”.",
                        t.name
                    ));
                }
            }
        }
        for s in &self.spacers {
            if !(1.0..=500.0).contains(&s.width) {
                errs.push(format!("Spacer {} must be 1 to 500 points wide.", s.id));
            }
        }
        for gr in &self.groups {
            if gr.name.trim().is_empty() {
                errs.push("Every group needs a name.".into());
            }
        }
        let mut ids = std::collections::BTreeSet::new();
        for id in self
            .spacers
            .iter()
            .map(|s| &s.id)
            .chain(self.groups.iter().map(|g| &g.id))
        {
            if !ids.insert(id) {
                errs.push(format!("Two spacers or groups share the id “{id}”."));
            }
        }
        errs
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub profiles: usize,
    pub triggers: usize,
    pub skipped_triggers: usize,
}

fn unique_name<'a>(base: &str, existing: impl Iterator<Item = &'a str> + Clone) -> String {
    if !existing.clone().any(|n| n == base) {
        return base.to_string();
    }
    (2..)
        .map(|i| format!("{base} {i}"))
        .find(|c| !existing.clone().any(|n| n == c))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("stowaway-test-{}", std::process::id()));
        let path = dir.join("c.json");
        let mut c = Config::default();
        c.layout.place(ItemId("a".into()), Section::Hidden, None);
        c.save_to(&path).unwrap();
        let back = Config::load_from(&path).unwrap();
        assert_eq!(back, c);
        // Missing fields fall back to their defaults.
        std::fs::write(&path, r#"{"general":{"autohide_delay":3}}"#).unwrap();
        let partial = Config::load_from(&path).unwrap();
        assert_eq!(partial.general.autohide_delay, 3.0);
        assert!(partial.general.autohide);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn layout_place_moves_between_sections() {
        let mut l = Layout::default();
        let a = ItemId("a".into());
        let b = ItemId("b".into());
        l.place(a.clone(), Section::Shown, None);
        l.place(b.clone(), Section::Shown, Some(0));
        assert_eq!(l.shown, vec![b.clone(), a.clone()]);
        l.place(a.clone(), Section::AlwaysHidden, Some(99));
        assert_eq!(l.section_of(&a), Some(Section::AlwaysHidden));
        assert_eq!(l.shown, vec![b]);
    }

    #[test]
    fn hex_colors() {
        assert_eq!(Rgba::from_hex("#ff0000"), Some(Rgba(1.0, 0.0, 0.0, 1.0)));
        assert!(Rgba::from_hex("#ff000080").unwrap().3 > 0.5);
        assert_eq!(Rgba::from_hex("nope"), None);
    }

    #[test]
    fn import_renames_and_disables() {
        let mut a = Config::default();
        a.profiles.push(Profile {
            name: "Work".into(),
            layout: Layout::default(),
            displays: None,
            hotkey: None,
        });
        let mut b = Config::default();
        b.profiles.push(Profile {
            name: "Work".into(),
            layout: Layout::default(),
            displays: None,
            hotkey: None,
        });
        let mut t = Trigger::new("Low battery");
        t.enabled = true;
        b.triggers.push(t);
        let s = a.import(b);
        assert_eq!(s.profiles, 1);
        assert_eq!(a.profiles[1].name, "Work 2");
        assert!(!a.triggers[0].enabled);
    }
}

#[cfg(test)]
mod validate_tests {
    use super::*;

    #[test]
    fn default_is_valid() {
        assert!(Config::default().validate().is_empty());
    }

    #[test]
    fn finds_problems() {
        let mut c = Config::default();
        c.hotkeys.search = c.hotkeys.toggle_hidden.clone();
        c.hotkeys.focus = Some("cmd+nope".into());
        c.general.launch_profile = Some("Gone".into());
        let mut t = Trigger::new("t");
        t.action = crate::triggers::Action::ApplyProfile {
            name: "Gone".into(),
        };
        c.triggers.push(t);
        let errs = c.validate();
        assert_eq!(errs.len(), 5, "{errs:#?}");
    }
}

#[cfg(test)]
mod example_tests {
    #[test]
    fn example_config_parses() {
        let text = include_str!("../../../examples/config.json");
        let cfg: super::Config = serde_json::from_str(text).expect("examples/config.json is valid");
        assert_eq!(cfg.triggers.len(), 3);
        assert_eq!(cfg.general.new_item_section, crate::model::Section::Hidden);
        for k in [
            &cfg.hotkeys.toggle_hidden,
            &cfg.hotkeys.search,
            &cfg.hotkeys.focus,
        ]
        .into_iter()
        .flatten()
        {
            crate::hotkey::Hotkey::parse(k).unwrap();
        }
    }
}
