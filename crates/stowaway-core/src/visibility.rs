//! The reveal state machine.
//!
//! Many sources can ask for items to be revealed at once: a click, a hotkey,
//! hovering, search, triggers and the tray. Each request is a *hold* keyed by
//! its owner. The menu bar shows the union of all holds. A hold ends when its
//! owner releases it or when it expires. Expiry pauses while a revealed item's
//! menu is open, so a menu never vanishes while it is in use.

use crate::config::Layout;
use crate::model::{ItemId, Section};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub enum Reveal {
    /// The Hidden section.
    Hidden,
    /// Hidden and Always Hidden.
    All,
    /// Only the sections that contain these items.
    Items(BTreeSet<ItemId>),
}

#[derive(Debug, Clone, PartialEq)]
struct Hold {
    reveal: Reveal,
    /// Absolute time in seconds. `None` means until released.
    expires: Option<f64>,
}

/// What the menu bar should look like right now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Presentation {
    pub hidden_visible: bool,
    pub always_hidden_visible: bool,
    /// Focus mode hides everything except essentials.
    pub focus: bool,
}

pub const USER_OWNER: &str = "user";

#[derive(Debug, Default)]
pub struct Visibility {
    holds: BTreeMap<String, Hold>,
    pub focus: bool,
    menu_open: bool,
}

impl Visibility {
    pub fn is_held(&self, owner: &str) -> bool {
        self.holds.contains_key(owner)
    }

    pub fn owners(&self) -> impl Iterator<Item = &str> {
        self.holds.keys().map(String::as_str)
    }

    /// Adds or replaces `owner`'s hold. `duration` of `None` holds until released.
    pub fn reveal(&mut self, owner: &str, reveal: Reveal, now: f64, duration: Option<f64>) {
        self.holds.insert(
            owner.to_string(),
            Hold {
                reveal,
                expires: duration.map(|d| now + d.max(0.0)),
            },
        );
    }

    /// Ends `owner`'s hold, now or after `after` seconds.
    pub fn release(&mut self, owner: &str, now: f64, after: f64) {
        if after <= 0.0 {
            self.holds.remove(owner);
        } else if let Some(h) = self.holds.get_mut(owner) {
            h.expires = Some(now + after);
        }
    }

    pub fn clear(&mut self) {
        self.holds.clear();
    }

    /// The click / hotkey toggle. Returns true if it now reveals.
    pub fn toggle(&mut self, reveal: Reveal, now: f64, autohide: Option<f64>) -> bool {
        let p = self.presentation(&Layout::default());
        let already = match reveal {
            Reveal::All => p.always_hidden_visible,
            _ => p.hidden_visible,
        };
        if already {
            // Hiding ends every hold, triggers included, as the user asked for it.
            self.holds.clear();
            false
        } else {
            self.focus = false;
            self.reveal(USER_OWNER, reveal, now, autohide);
            true
        }
    }

    /// While a menu is open, expiry is pushed back. When it closes, the
    /// remaining holds get `grace` more seconds.
    pub fn set_menu_open(&mut self, open: bool, now: f64, grace: f64) {
        if self.menu_open && !open {
            for h in self.holds.values_mut() {
                if let Some(e) = h.expires.as_mut() {
                    *e = e.max(now + grace);
                }
            }
        }
        self.menu_open = open;
    }

    /// Drops expired holds. Returns true if any were dropped.
    pub fn tick(&mut self, now: f64) -> bool {
        if self.menu_open {
            return false;
        }
        let before = self.holds.len();
        self.holds.retain(|_, h| h.expires.is_none_or(|e| e > now));
        before != self.holds.len()
    }

    /// The earliest time something expires, so the host can schedule a timer.
    pub fn next_deadline(&self) -> Option<f64> {
        self.holds
            .values()
            .filter_map(|h| h.expires)
            .min_by(|a, b| a.total_cmp(b))
    }

    pub fn presentation(&self, layout: &Layout) -> Presentation {
        let mut p = Presentation {
            focus: self.focus,
            ..Default::default()
        };
        for h in self.holds.values() {
            match &h.reveal {
                Reveal::Hidden => p.hidden_visible = true,
                Reveal::All => {
                    p.hidden_visible = true;
                    p.always_hidden_visible = true;
                }
                Reveal::Items(ids) => {
                    for id in ids {
                        match layout.section_of(id) {
                            Some(Section::Hidden) => p.hidden_visible = true,
                            // An always-hidden item can only be uncovered by
                            // opening both dividers.
                            Some(Section::AlwaysHidden) => {
                                p.hidden_visible = true;
                                p.always_hidden_visible = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if !self.holds.is_empty() {
            // Any explicit reveal suspends focus mode for as long as it lasts.
            p.focus = false;
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        let mut l = Layout::default();
        l.place(ItemId("h".into()), Section::Hidden, None);
        l.place(ItemId("ah".into()), Section::AlwaysHidden, None);
        l
    }

    #[test]
    fn toggle_and_autohide() {
        let mut v = Visibility::default();
        assert!(v.toggle(Reveal::Hidden, 0.0, Some(5.0)));
        assert!(v.presentation(&layout()).hidden_visible);
        assert!(!v.tick(4.9));
        assert!(v.tick(5.0));
        assert!(!v.presentation(&layout()).hidden_visible);
    }

    #[test]
    fn overlapping_owners() {
        let mut v = Visibility::default();
        let l = layout();
        v.reveal(
            "trigger:a",
            Reveal::Items([ItemId("h".into())].into()),
            0.0,
            None,
        );
        v.reveal("hover", Reveal::Hidden, 0.0, None);
        v.release("hover", 1.0, 0.0);
        assert!(v.presentation(&l).hidden_visible, "trigger still holds");
        v.release("trigger:a", 1.0, 0.0);
        assert!(!v.presentation(&l).hidden_visible);
    }

    #[test]
    fn always_hidden_item_opens_both() {
        let mut v = Visibility::default();
        v.reveal(
            "search",
            Reveal::Items([ItemId("ah".into())].into()),
            0.0,
            Some(3.0),
        );
        let p = v.presentation(&layout());
        assert!(p.hidden_visible && p.always_hidden_visible);
    }

    #[test]
    fn open_menu_pauses_expiry() {
        let mut v = Visibility::default();
        v.reveal(USER_OWNER, Reveal::Hidden, 0.0, Some(2.0));
        v.set_menu_open(true, 1.0, 1.0);
        assert!(!v.tick(10.0));
        v.set_menu_open(false, 10.0, 1.0);
        assert!(!v.tick(10.5));
        assert!(v.tick(11.0));
    }

    #[test]
    fn reveal_suspends_focus() {
        let mut v = Visibility {
            focus: true,
            ..Default::default()
        };
        assert!(v.presentation(&layout()).focus);
        v.reveal("x", Reveal::Hidden, 0.0, None);
        assert!(!v.presentation(&layout()).focus);
    }
}
