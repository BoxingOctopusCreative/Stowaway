//! Profiles: saved layouts that can be switched between, including temporary
//! overrides from triggers that end when the trigger stops holding.

use crate::config::{Config, Layout, Profile};
use anyhow::{bail, Result};

/// Saves the current layout as `name`, replacing any profile with that name.
pub fn save_current(cfg: &mut Config, name: &str) {
    let layout = cfg.layout.clone();
    match cfg.profiles.iter_mut().find(|p| p.name == name) {
        Some(p) => p.layout = layout,
        None => cfg.profiles.push(Profile {
            name: name.into(),
            layout,
            displays: None,
            hotkey: None,
        }),
    }
    cfg.active_profile = Some(name.into());
}

pub fn delete(cfg: &mut Config, name: &str) -> Result<()> {
    let before = cfg.profiles.len();
    cfg.profiles.retain(|p| p.name != name);
    if cfg.profiles.len() == before {
        bail!("no profile named {name:?}");
    }
    if cfg.active_profile.as_deref() == Some(name) {
        cfg.active_profile = None;
    }
    Ok(())
}

/// Applies a profile. `arrange` does the physical work. If it fails, the
/// previous layout and active profile are restored and the error is returned.
pub fn apply(
    cfg: &mut Config,
    name: &str,
    arrange: impl FnOnce(&Layout) -> Result<()>,
) -> Result<()> {
    let Some(p) = cfg.profile(name) else {
        bail!("no profile named {name:?}")
    };
    let target = p.layout.clone();
    let prev_layout = std::mem::replace(&mut cfg.layout, target);
    let prev_active = cfg.active_profile.replace(name.into());
    if let Err(e) = arrange(&cfg.layout) {
        cfg.layout = prev_layout;
        cfg.active_profile = prev_active;
        return Err(e.context(format!("applying profile {name:?}")));
    }
    Ok(())
}

/// Tracks a stack of temporary overrides on top of the user's chosen profile.
#[derive(Debug, Default)]
pub struct Overrides {
    /// The authored layout from before the first override.
    base: Option<(Layout, Option<String>)>,
    /// (trigger, profile) in the order they began.
    stack: Vec<(String, String)>,
}

impl Overrides {
    pub fn active(&self) -> Option<&(String, String)> {
        self.stack.last()
    }

    /// Starts an override and returns the layout to arrange.
    pub fn begin(&mut self, cfg: &mut Config, trigger: &str, profile: &str) -> Option<Layout> {
        let layout = cfg.profile(profile)?.layout.clone();
        if self.base.is_none() {
            self.base = Some((cfg.layout.clone(), cfg.active_profile.clone()));
        }
        self.stack.retain(|(t, _)| t != trigger);
        self.stack.push((trigger.into(), profile.into()));
        cfg.layout = layout.clone();
        Some(layout)
    }

    /// Ends an override and returns the layout to go back to.
    pub fn end(&mut self, cfg: &mut Config, trigger: &str) -> Option<Layout> {
        let before = self.stack.len();
        self.stack.retain(|(t, _)| t != trigger);
        if self.stack.len() == before {
            return None;
        }
        let layout = match self.stack.last() {
            Some((_, p)) => cfg.profile(p).map(|p| p.layout.clone())?,
            None => {
                let (l, active) = self.base.take()?;
                cfg.active_profile = active;
                l
            }
        };
        cfg.layout = layout.clone();
        Some(layout)
    }

    /// True while an override is active. Layout edits should then go to the
    /// base layout, not the override.
    pub fn is_overriding(&self) -> bool {
        !self.stack.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ItemId, Section};

    fn cfg() -> Config {
        let mut c = Config::default();
        c.layout.place(ItemId("a".into()), Section::Shown, None);
        save_current(&mut c, "Home");
        c.layout.place(ItemId("a".into()), Section::Hidden, None);
        save_current(&mut c, "Work");
        c
    }

    #[test]
    fn failed_apply_rolls_back() {
        let mut c = cfg();
        let before = c.layout.clone();
        assert!(apply(&mut c, "Home", |_| anyhow::bail!("mover busy")).is_err());
        assert_eq!(c.layout, before);
        assert_eq!(c.active_profile.as_deref(), Some("Work"));
        apply(&mut c, "Home", |_| Ok(())).unwrap();
        assert_eq!(
            c.layout.section_of(&ItemId("a".into())),
            Some(Section::Shown)
        );
    }

    #[test]
    fn overrides_nest_and_restore() {
        let mut c = cfg();
        let mut o = Overrides::default();
        o.begin(&mut c, "t1", "Home").unwrap();
        assert_eq!(
            c.layout.section_of(&ItemId("a".into())),
            Some(Section::Shown)
        );
        o.begin(&mut c, "t2", "Work").unwrap();
        o.end(&mut c, "t2").unwrap();
        assert_eq!(
            c.layout.section_of(&ItemId("a".into())),
            Some(Section::Shown)
        );
        o.end(&mut c, "t1").unwrap();
        assert_eq!(
            c.layout.section_of(&ItemId("a".into())),
            Some(Section::Hidden)
        );
        assert!(!o.is_overriding());
    }
}
