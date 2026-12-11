//! Triggers: conditions that show items or switch profiles automatically.

use crate::model::ItemId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Condition {
    BatteryAbove {
        percent: u8,
    },
    BatteryBelow {
        percent: u8,
    },
    OnBattery,
    OnPower,
    WifiNetwork {
        ssid: String,
    },
    AppFrontmost {
        bundle_id: String,
    },
    AppRunning {
        bundle_id: String,
    },
    /// Runs `command` with `/bin/sh -c`. Without `output_contains` it holds when
    /// the command exits 0.
    Script {
        command: String,
        #[serde(default)]
        output_contains: Option<String>,
    },
    /// Local time, minutes after midnight. A window may wrap past midnight.
    /// `weekdays` uses 1 for Monday through 7 for Sunday; empty means every day.
    TimeWindow {
        start_minute: u16,
        end_minute: u16,
        #[serde(default)]
        weekdays: Vec<u8>,
    },
    DisplayConnected {
        name: String,
    },
    ExternalDisplay,
    /// The item's captured image changed since the previous check.
    ItemImageChanged {
        item: ItemId,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    #[default]
    All,
    Any,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Action {
    /// Reveal the items while the trigger holds, and for `linger` seconds after.
    ShowItems {
        items: Vec<ItemId>,
        #[serde(default)]
        linger: f64,
    },
    /// Apply a profile as a temporary override while the trigger holds.
    ApplyProfile { name: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub mode: Match,
    pub conditions: Vec<Condition>,
    pub action: Action,
}

fn yes() -> bool {
    true
}

impl Trigger {
    pub fn new(name: &str) -> Self {
        Trigger {
            name: name.into(),
            enabled: true,
            mode: Match::All,
            conditions: vec![],
            action: Action::ShowItems {
                items: vec![],
                linger: 0.0,
            },
        }
    }
}

/// System state sampled once per evaluation, so every trigger sees the same values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub battery_percent: Option<u8>,
    pub on_ac_power: bool,
    pub wifi_ssid: Option<String>,
    pub frontmost_bundle: Option<String>,
    pub running_bundles: BTreeSet<String>,
    pub displays: Vec<String>,
    pub has_external_display: bool,
    /// Minutes after local midnight.
    pub minute_of_day: u16,
    /// 1 for Monday through 7 for Sunday.
    pub weekday: u8,
    /// Script command and its result, filled in by the host.
    pub script_results: BTreeMap<String, ScriptResult>,
    /// Items whose image changed since the previous snapshot.
    pub changed_images: BTreeSet<ItemId>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptResult {
    pub success: bool,
    pub stdout: String,
}

impl Condition {
    pub fn holds(&self, s: &Snapshot) -> bool {
        match self {
            Condition::BatteryAbove { percent } => s.battery_percent.is_some_and(|b| b > *percent),
            Condition::BatteryBelow { percent } => s.battery_percent.is_some_and(|b| b < *percent),
            Condition::OnBattery => s.battery_percent.is_some() && !s.on_ac_power,
            Condition::OnPower => s.on_ac_power,
            Condition::WifiNetwork { ssid } => s.wifi_ssid.as_deref() == Some(ssid.as_str()),
            Condition::AppFrontmost { bundle_id } => {
                s.frontmost_bundle.as_deref() == Some(bundle_id.as_str())
            }
            Condition::AppRunning { bundle_id } => s.running_bundles.contains(bundle_id),
            Condition::Script {
                command,
                output_contains,
            } => match s.script_results.get(command) {
                None => false,
                Some(r) => match output_contains {
                    None => r.success,
                    Some(needle) => r.stdout.contains(needle.as_str()),
                },
            },
            Condition::TimeWindow {
                start_minute,
                end_minute,
                weekdays,
            } => {
                let day_ok = weekdays.is_empty() || weekdays.contains(&s.weekday);
                let m = s.minute_of_day;
                let in_window = if start_minute <= end_minute {
                    m >= *start_minute && m < *end_minute
                } else {
                    m >= *start_minute || m < *end_minute
                };
                day_ok && in_window
            }
            Condition::DisplayConnected { name } => s.displays.iter().any(|d| d == name),
            Condition::ExternalDisplay => s.has_external_display,
            Condition::ItemImageChanged { item } => s.changed_images.contains(item),
        }
    }

    /// The script commands this condition needs the host to run.
    pub fn script(&self) -> Option<&str> {
        match self {
            Condition::Script { command, .. } => Some(command),
            _ => None,
        }
    }
}

impl Trigger {
    pub fn holds(&self, s: &Snapshot) -> bool {
        if !self.enabled || self.conditions.is_empty() {
            return false;
        }
        match self.mode {
            Match::All => self.conditions.iter().all(|c| c.holds(s)),
            Match::Any => self.conditions.iter().any(|c| c.holds(s)),
        }
    }
}

/// A change the trigger engine asks the host to make.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Show { owner: String, items: Vec<ItemId> },
    Release { owner: String, after: f64 },
    BeginProfileOverride { trigger: String, profile: String },
    EndProfileOverride { trigger: String },
}

/// Turns each evaluation into edge-triggered effects, so the host only acts
/// when a trigger starts or stops holding.
#[derive(Debug, Default)]
pub struct Engine {
    active: BTreeSet<String>,
}

impl Engine {
    pub fn scripts_needed(triggers: &[Trigger]) -> BTreeSet<String> {
        triggers
            .iter()
            .filter(|t| t.enabled)
            .flat_map(|t| {
                t.conditions
                    .iter()
                    .filter_map(|c| c.script().map(str::to_string))
            })
            .collect()
    }

    pub fn evaluate(&mut self, triggers: &[Trigger], snap: &Snapshot) -> Vec<Effect> {
        let mut effects = vec![];
        let mut now_active = BTreeSet::new();
        for t in triggers {
            let holds = t.holds(snap);
            let was = self.active.contains(&t.name);
            if holds {
                now_active.insert(t.name.clone());
            }
            if holds == was {
                continue;
            }
            let owner = format!("trigger:{}", t.name);
            effects.push(match (&t.action, holds) {
                (Action::ShowItems { items, .. }, true) => Effect::Show {
                    owner,
                    items: items.clone(),
                },
                (Action::ShowItems { linger, .. }, false) => Effect::Release {
                    owner,
                    after: *linger,
                },
                (Action::ApplyProfile { name }, true) => Effect::BeginProfileOverride {
                    trigger: t.name.clone(),
                    profile: name.clone(),
                },
                (Action::ApplyProfile { .. }, false) => Effect::EndProfileOverride {
                    trigger: t.name.clone(),
                },
            });
        }
        // A trigger that was deleted while active still has to release what it holds.
        for gone in self.active.difference(&now_active) {
            if !triggers.iter().any(|t| &t.name == gone) {
                effects.push(Effect::Release {
                    owner: format!("trigger:{gone}"),
                    after: 0.0,
                });
                effects.push(Effect::EndProfileOverride {
                    trigger: gone.clone(),
                });
            }
        }
        self.active = now_active;
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap() -> Snapshot {
        Snapshot {
            battery_percent: Some(15),
            weekday: 3,
            minute_of_day: 23 * 60 + 30,
            ..Default::default()
        }
    }

    #[test]
    fn battery_and_time_wrap() {
        let s = snap();
        assert!(Condition::BatteryBelow { percent: 20 }.holds(&s));
        assert!(!Condition::BatteryAbove { percent: 20 }.holds(&s));
        assert!(Condition::OnBattery.holds(&s));
        let night = Condition::TimeWindow {
            start_minute: 22 * 60,
            end_minute: 6 * 60,
            weekdays: vec![],
        };
        assert!(night.holds(&s));
        let weekend = Condition::TimeWindow {
            start_minute: 0,
            end_minute: 1440,
            weekdays: vec![6, 7],
        };
        assert!(!weekend.holds(&s));
    }

    #[test]
    fn engine_is_edge_triggered() {
        let mut t = Trigger::new("low");
        t.conditions = vec![Condition::BatteryBelow { percent: 20 }];
        t.action = Action::ShowItems {
            items: vec![ItemId("bat".into())],
            linger: 5.0,
        };
        let mut e = Engine::default();
        let triggers = vec![t];
        let mut s = snap();
        assert!(matches!(
            e.evaluate(&triggers, &s)[..],
            [Effect::Show { .. }]
        ));
        assert!(e.evaluate(&triggers, &s).is_empty());
        s.battery_percent = Some(80);
        assert_eq!(
            e.evaluate(&triggers, &s),
            vec![Effect::Release {
                owner: "trigger:low".into(),
                after: 5.0
            }]
        );
    }

    #[test]
    fn any_mode_and_scripts() {
        let mut t = Trigger::new("x");
        t.mode = Match::Any;
        t.conditions = vec![
            Condition::AppFrontmost {
                bundle_id: "com.a".into(),
            },
            Condition::Script {
                command: "echo hi".into(),
                output_contains: Some("hi".into()),
            },
        ];
        let mut s = Snapshot::default();
        assert!(!t.holds(&s));
        s.script_results.insert(
            "echo hi".into(),
            ScriptResult {
                success: true,
                stdout: "hi\n".into(),
            },
        );
        assert!(t.holds(&s));
        assert_eq!(Engine::scripts_needed(&[t]).len(), 1);
    }

    #[test]
    fn deleted_trigger_releases() {
        let mut t = Trigger::new("d");
        t.conditions = vec![Condition::OnPower];
        let mut e = Engine::default();
        let s = Snapshot {
            on_ac_power: true,
            ..Default::default()
        };
        e.evaluate(&[t], &s);
        let fx = e.evaluate(&[], &s);
        assert!(fx.contains(&Effect::Release {
            owner: "trigger:d".into(),
            after: 0.0
        }));
    }
}
