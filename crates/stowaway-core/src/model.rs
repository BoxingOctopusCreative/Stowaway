//! Core domain types shared by the app, the CLI and the tests.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Which part of the menu bar an item lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    #[default]
    Shown,
    Hidden,
    AlwaysHidden,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Shown, Section::Hidden, Section::AlwaysHidden];

    pub fn label(self) -> &'static str {
        match self {
            Section::Shown => "Shown",
            Section::Hidden => "Hidden",
            Section::AlwaysHidden => "Always Hidden",
        }
    }
}

/// A stable identity for a menu bar item that survives relaunches.
///
/// It is the owning app's bundle id plus a discriminator taken from the item's
/// accessibility identifier or title. If the item has neither, its index among
/// the owner's items is used. Written as `bundle.id/discriminator`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemId(pub String);

impl ItemId {
    pub fn new(owner: &str, discriminator: &str) -> Self {
        let d = discriminator.trim();
        if d.is_empty() {
            ItemId(owner.to_string())
        } else {
            ItemId(format!("{owner}/{d}"))
        }
    }
    pub fn owner(&self) -> &str {
        self.0.split('/').next().unwrap_or(&self.0)
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Rect { x, y, w, h }
    }
    pub fn max_x(&self) -> f64 {
        self.x + self.w
    }
    pub fn mid_x(&self) -> f64 {
        self.x + self.w / 2.0
    }
    pub fn mid_y(&self) -> f64 {
        self.y + self.h / 2.0
    }
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.max_x() && py >= self.y && py <= self.y + self.h
    }
    /// True when every edge is within `tol` points of `other`.
    pub fn approx_eq(&self, other: &Rect, tol: f64) -> bool {
        (self.x - other.x).abs() <= tol
            && (self.y - other.y).abs() <= tol
            && (self.w - other.w).abs() <= tol
            && (self.h - other.h).abs() <= tol
    }
}

/// What kind of entry this is in the layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    #[default]
    App,
    /// Owned by the system (Control Center, clock, Siri, Spotlight…).
    System,
    /// One of Stowaway's own control items.
    Control,
    Spacer,
    Group,
}

/// A menu bar item as observed right now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuItem {
    pub id: ItemId,
    pub name: String,
    #[serde(default)]
    pub subtitle: String,
    pub bundle_id: String,
    pub pid: i32,
    #[serde(default)]
    pub window_id: Option<u32>,
    pub frame: Rect,
    #[serde(default)]
    pub kind: ItemKind,
    /// Why the item can't be moved, if it can't.
    #[serde(default)]
    pub unmovable_reason: Option<String>,
}

impl MenuItem {
    pub fn is_movable(&self) -> bool {
        self.unmovable_reason.is_none()
    }

    /// Items that stay visible in focus mode: the clock, Control Center and Siri.
    pub fn is_focus_essential(&self) -> bool {
        let d = self.id.0.to_lowercase();
        match self.bundle_id.as_str() {
            "com.apple.controlcenter" => {
                d.contains("clock") || d.contains("bentobox") || d.ends_with("/control center")
            }
            // From macOS 27 one agent hosts them, named by their identifiers.
            "com.apple.MenuBarAgent" => {
                d.ends_with("/com.apple.menuextra.clock")
                    || d.ends_with("/com.apple.menuextra.controlcenter")
            }
            "com.apple.Siri" | "com.apple.siri.launcher" => true,
            _ => false,
        }
    }
}

/// Sorts items left-to-right, then top-to-bottom for multiple displays.
pub fn sort_left_to_right(items: &mut [MenuItem]) {
    items.sort_by(|a, b| {
        a.frame
            .x
            .partial_cmp(&b.frame.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.frame
                    .y
                    .partial_cmp(&b.frame.y)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_id_owner() {
        let id = ItemId::new("com.example.app", "Status");
        assert_eq!(id.0, "com.example.app/Status");
        assert_eq!(id.owner(), "com.example.app");
        assert_eq!(ItemId::new("x", "  ").0, "x");
    }

    #[test]
    fn rect_tolerance() {
        let a = Rect::new(10.0, 0.0, 22.0, 24.0);
        assert!(a.approx_eq(&Rect::new(13.0, 1.0, 20.0, 24.0), 5.0));
        assert!(!a.approx_eq(&Rect::new(16.0, 1.0, 20.0, 24.0), 5.0));
    }
}
