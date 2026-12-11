//! Turning the authored layout into physical arrangements.
//!
//! The physical menu bar reads, left to right:
//!
//! ```text
//! [always hidden…] |AH| [hidden…] |H| (control) [shown…] |F| [essential system items]
//! ```
//!
//! `|AH|` and `|H|` are Stowaway's divider items. Collapsing a divider (making
//! it very wide) pushes everything to its left off screen. Moving an item
//! between sections means ⌘-dragging it across a divider.
//!
//! From macOS 27 the system draws the menu bar itself, ignores how wide an
//! item asks to be, and has its own button for hidden items. Items left of
//! that button are hidden until it is clicked. When the button is there,
//! Stowaway uses it in place of its dividers:
//!
//! ```text
//! [always hidden… hidden…] <macOS button> (control) [shown…] [system items]
//! ```

use crate::config::{Config, Layout};
use crate::model::{ItemId, MenuItem, Section};
use std::collections::{BTreeSet, HashMap};

pub const DIVIDER_ALWAYS: &str = "stowaway/divider-always-hidden";
pub const DIVIDER_HIDDEN: &str = "stowaway/divider-hidden";
pub const CONTROL: &str = "stowaway/control";
/// Sits right of the shown items. Collapsing it is focus mode: only the
/// system items to its right stay visible.
pub const DIVIDER_FOCUS: &str = "stowaway/divider-focus";

/// macOS's own "show hidden menu bar items" button (macOS 27 and later).
pub const SYSTEM_HIDER: &str = "com.apple.MenuBarAgent/hidden-items-button";

pub fn is_own(id: &ItemId) -> bool {
    id.0.starts_with("stowaway/")
}

/// Reads each item's section off the physical arrangement. `items` must be
/// sorted left to right and include Stowaway's own dividers.
pub fn observe_sections(items: &[MenuItem]) -> Vec<(ItemId, Section)> {
    let pos = |id: &str| items.iter().position(|i| i.id.0 == id);
    // With macOS's own button, it is the only boundary that means anything.
    let (ah, h) = match pos(SYSTEM_HIDER) {
        Some(hider) => (None, Some(hider)),
        None => (pos(DIVIDER_ALWAYS), pos(DIVIDER_HIDDEN)),
    };
    items
        .iter()
        .enumerate()
        .filter(|(_, i)| !is_own(&i.id) && i.id.0 != SYSTEM_HIDER)
        .map(|(idx, i)| {
            let s = match (ah, h) {
                (Some(a), _) if idx < a => Section::AlwaysHidden,
                (_, Some(hh)) if idx < hh => Section::Hidden,
                _ => Section::Shown,
            };
            (i.id.clone(), s)
        })
        .collect()
}

/// Brings the authored layout up to date with what is on screen. Unknown
/// items go to the configured section and are remembered. Returns the ids
/// that were new.
pub fn adopt_new_items(cfg: &mut Config, observed: &[(ItemId, Section)]) -> Vec<ItemId> {
    let known: BTreeSet<ItemId> = cfg.known_items.iter().cloned().collect();
    // The very first scan takes the menu bar as it is, rather than sending
    // everything the user already arranged to the new-item section.
    let first_run = known.is_empty()
        && cfg.layout.shown.is_empty()
        && cfg.layout.hidden.is_empty()
        && cfg.layout.always_hidden.is_empty();
    let mut fresh = vec![];
    for (id, physical) in observed {
        if cfg.layout.section_of(id).is_some() {
            continue;
        }
        // Never seen: send it where the new-item marker says. Seen before but
        // missing from the layout (for example after a reset): keep its
        // current place.
        let target = if first_run || known.contains(id) {
            *physical
        } else {
            cfg.general.new_item_section
        };
        cfg.layout.place(id.clone(), target, None);
        if !known.contains(id) {
            cfg.known_items.push(id.clone());
            fresh.push(id.clone());
        }
    }
    fresh
}

/// The order the authored layout wants, limited to items present now, with
/// the dividers in place. Leave essential system items (clock, Control
/// Center) out of `present`: they can't move and always sit at the far right.
pub fn desired_order(layout: &Layout, present: &[ItemId]) -> Vec<ItemId> {
    let here: BTreeSet<&ItemId> = present.iter().collect();
    let pick = |v: &Vec<ItemId>| {
        v.iter()
            .filter(|i| here.contains(i))
            .cloned()
            .collect::<Vec<_>>()
    };
    let mut out = pick(&layout.always_hidden);
    out.push(ItemId(DIVIDER_ALWAYS.into()));
    out.extend(pick(&layout.hidden));
    out.push(ItemId(DIVIDER_HIDDEN.into()));
    out.push(ItemId(CONTROL.into()));
    out.extend(pick(&layout.shown));
    out.push(ItemId(DIVIDER_FOCUS.into()));
    out
}

/// The drags that put items on the right side of macOS's hidden-items button,
/// then the shown ones in order. `current` is the bar left to right; only ids
/// in `present` (plus the button and the control item) take part. Returns
/// nothing when the button isn't on the bar.
pub fn plan_system_moves(current: &[ItemId], layout: &Layout, present: &[ItemId]) -> Vec<Move> {
    let hider = ItemId(SYSTEM_HIDER.into());
    let control = ItemId(CONTROL.into());
    let here: BTreeSet<&ItemId> = present.iter().collect();
    let cur: Vec<&ItemId> = current
        .iter()
        .filter(|i| here.contains(i) || **i == hider || **i == control)
        .collect();
    let Some(h) = cur.iter().position(|i| **i == hider) else {
        return vec![];
    };
    let pick = |v: &Vec<ItemId>| {
        v.iter()
            .filter(|i| here.contains(i))
            .cloned()
            .collect::<Vec<_>>()
    };
    let mut left = pick(&layout.always_hidden);
    left.extend(pick(&layout.hidden));
    let mut right = vec![control.clone()];
    right.extend(pick(&layout.shown));

    // First, anything on the wrong side of the button, dropped next to its
    // neighbour in the wanted order when that one is already in place.
    let mut moves = vec![];
    for (want, is_left) in [(&left, true), (&right, false)] {
        let placed = |id: &ItemId| {
            cur.iter()
                .position(|c| *c == id)
                .is_some_and(|i| if is_left { i < h } else { i > h })
        };
        for (k, id) in want.iter().enumerate() {
            if placed(id) || !cur.contains(&id) {
                continue;
            }
            let before = want[..k].iter().rev().find(|x| placed(x));
            let after = want[k + 1..].iter().find(|x| placed(x));
            moves.push(match (before, after) {
                (Some(b), _) => Move::RightOf {
                    item: id.clone(),
                    anchor: b.clone(),
                },
                (None, Some(a)) => Move::LeftOf {
                    item: id.clone(),
                    anchor: a.clone(),
                },
                (None, None) if is_left => Move::LeftOf {
                    item: id.clone(),
                    anchor: hider.clone(),
                },
                (None, None) => Move::RightOf {
                    item: id.clone(),
                    anchor: hider.clone(),
                },
            });
        }
    }
    if !moves.is_empty() {
        return moves;
    }
    // Then the order of the shown side. The hidden side keeps macOS's order:
    // while collapsed its items are stacked behind the button, so the order
    // they were seen in means nothing, and while open some may be off screen.
    let rcur: Vec<ItemId> = cur[h + 1..].iter().map(|i| (*i).clone()).collect();
    moves.extend(plan_moves(&rcur, &right));
    moves
}

/// One physical ⌘-drag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Move {
    /// Drop `item` immediately to the left of `anchor`.
    LeftOf { item: ItemId, anchor: ItemId },
    /// Drop `item` immediately to the right of `anchor`.
    RightOf { item: ItemId, anchor: ItemId },
}

/// The fewest moves that turn `current` into `desired`. Items that already
/// sit in a longest increasing run stay put; only the rest are dragged.
/// Items in `current` but not in `desired` (such as unmanaged system items)
/// are ignored.
pub fn plan_moves(current: &[ItemId], desired: &[ItemId]) -> Vec<Move> {
    let rank: HashMap<&ItemId, usize> = desired.iter().enumerate().map(|(i, x)| (x, i)).collect();
    let seq: Vec<&ItemId> = current.iter().filter(|x| rank.contains_key(x)).collect();
    let ranks: Vec<usize> = seq.iter().map(|x| rank[x]).collect();
    let keep: BTreeSet<usize> = lis(&ranks).into_iter().map(|i| ranks[i]).collect();

    let mut placed: Vec<&ItemId> = seq
        .iter()
        .copied()
        .filter(|x| keep.contains(&rank[x]))
        .collect();
    let mut moves = vec![];
    for (r, item) in desired.iter().enumerate() {
        if keep.contains(&r) || !seq.contains(&item) {
            continue;
        }
        // Anchor to the nearest already-placed item that comes before it in
        // the desired order, otherwise to the nearest one after it.
        let prev = placed.iter().rposition(|p| rank[p] < r);
        let mv = match prev {
            Some(p) => {
                let m = Move::RightOf {
                    item: item.clone(),
                    anchor: placed[p].clone(),
                };
                placed.insert(p + 1, item);
                m
            }
            None => match placed.first() {
                Some(first) => {
                    let m = Move::LeftOf {
                        item: item.clone(),
                        anchor: (*first).clone(),
                    };
                    placed.insert(0, item);
                    m
                }
                None => {
                    placed.push(item);
                    continue;
                }
            },
        };
        moves.push(mv);
    }
    moves
}

/// Indices of one longest strictly increasing subsequence.
fn lis(v: &[usize]) -> Vec<usize> {
    let mut tails: Vec<usize> = vec![];
    let mut prev = vec![usize::MAX; v.len()];
    for i in 0..v.len() {
        let pos = tails.partition_point(|&t| v[t] < v[i]);
        if pos > 0 {
            prev[i] = tails[pos - 1];
        }
        if pos == tails.len() {
            tails.push(i);
        } else {
            tails[pos] = i;
        }
    }
    let mut out = vec![];
    let mut cur = tails.last().copied();
    while let Some(i) = cur {
        out.push(i);
        cur = if prev[i] == usize::MAX {
            None
        } else {
            Some(prev[i])
        };
    }
    out.reverse();
    out
}

/// Applies moves to an ordering. Used by tests and to check a plan before
/// carrying it out.
pub fn apply_moves(order: &mut Vec<ItemId>, moves: &[Move]) {
    for m in moves {
        let (item, anchor, right) = match m {
            Move::LeftOf { item, anchor } => (item, anchor, false),
            Move::RightOf { item, anchor } => (item, anchor, true),
        };
        order.retain(|x| x != item);
        if let Some(i) = order.iter().position(|x| x == anchor) {
            order.insert(if right { i + 1 } else { i }, item.clone());
        }
    }
}

/// Automatic overflow: which shown items to hide so the rest fit.
///
/// `shown` lists the shown items left to right with their widths. `available`
/// is the space between the frontmost app's menus and the first system item.
/// Items are dropped from the left, the end furthest from the clock, until the
/// rest fit.
pub fn overflow(shown: &[(ItemId, f64)], available: f64, spacing: f64) -> Vec<ItemId> {
    let mut total: f64 = shown.iter().map(|(_, w)| w + spacing).sum();
    let mut out = vec![];
    for (id, w) in shown {
        if total <= available {
            break;
        }
        total -= w + spacing;
        out.push(id.clone());
    }
    out
}

/// Whether a reveal of `widths` would fit in `available` points. Used to
/// switch to the tray automatically.
pub fn fits(widths: impl IntoIterator<Item = f64>, available: f64, spacing: f64) -> bool {
    widths.into_iter().map(|w| w + spacing).sum::<f64>() <= available
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(s: &str) -> Vec<ItemId> {
        s.split_whitespace().map(|x| ItemId(x.into())).collect()
    }

    #[test]
    fn plan_reaches_target_with_few_moves() {
        let current = ids("a b c d e f");
        let desired = ids("b c d e f a");
        let moves = plan_moves(&current, &desired);
        assert_eq!(moves.len(), 1);
        let mut order = current.clone();
        apply_moves(&mut order, &moves);
        assert_eq!(order, desired);
    }

    #[test]
    fn plan_handles_reverse_and_foreign_items() {
        let current = ids("x e d sys c b a");
        let desired = ids("a b c d e");
        let moves = plan_moves(&current, &desired);
        let mut order = current.clone();
        apply_moves(&mut order, &moves);
        let managed: Vec<_> = order.into_iter().filter(|i| desired.contains(i)).collect();
        assert_eq!(managed, desired);
        assert_eq!(moves.len(), 4);
    }

    #[test]
    fn observe_by_dividers() {
        let mk = |id: &str, x: f64| MenuItem {
            id: ItemId(id.into()),
            name: id.into(),
            subtitle: String::new(),
            bundle_id: String::new(),
            pid: 0,
            window_id: None,
            frame: crate::model::Rect::new(x, 0.0, 20.0, 24.0),
            kind: Default::default(),
            unmovable_reason: None,
        };
        let items = vec![
            mk("q", 0.0),
            mk(DIVIDER_ALWAYS, 10.0),
            mk("w", 20.0),
            mk(DIVIDER_HIDDEN, 30.0),
            mk(CONTROL, 40.0),
            mk("e", 50.0),
        ];
        let s = observe_sections(&items);
        assert_eq!(
            s,
            vec![
                (ItemId("q".into()), Section::AlwaysHidden),
                (ItemId("w".into()), Section::Hidden),
                (ItemId("e".into()), Section::Shown)
            ]
        );
    }

    #[test]
    fn adopt_uses_marker_for_new_only() {
        let mut cfg = Config::default();
        cfg.general.new_item_section = Section::Hidden;
        cfg.known_items.push(ItemId("old".into()));
        let fresh = adopt_new_items(
            &mut cfg,
            &[
                (ItemId("old".into()), Section::Shown),
                (ItemId("new".into()), Section::Shown),
            ],
        );
        assert_eq!(fresh, ids("new"));
        assert_eq!(
            cfg.layout.section_of(&ItemId("old".into())),
            Some(Section::Shown)
        );
        assert_eq!(
            cfg.layout.section_of(&ItemId("new".into())),
            Some(Section::Hidden)
        );
    }

    #[test]
    fn overflow_drops_from_left() {
        let shown: Vec<_> = ids("a b c").into_iter().zip([20.0, 30.0, 40.0]).collect();
        assert!(overflow(&shown, 200.0, 0.0).is_empty());
        assert_eq!(overflow(&shown, 60.0, 0.0), ids("a b"));
        assert!(!fits([50.0, 50.0], 90.0, 0.0));
    }

    #[test]
    fn desired_has_dividers() {
        let mut l = Layout::default();
        l.place(ItemId("s".into()), Section::Shown, None);
        l.place(ItemId("h".into()), Section::Hidden, None);
        let d = desired_order(&l, &ids("s h"));
        assert_eq!(
            d.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
            vec![
                DIVIDER_ALWAYS,
                "h",
                DIVIDER_HIDDEN,
                CONTROL,
                "s",
                DIVIDER_FOCUS
            ]
        );
    }

    /// Runs the system planner the way the mover does: one drag, rescan, repeat.
    fn settle(mut bar: Vec<ItemId>, layout: &Layout, present: &[ItemId]) -> (Vec<ItemId>, usize) {
        for n in 0..20 {
            let moves = plan_system_moves(&bar, layout, present);
            let Some(m) = moves.first() else {
                return (bar, n);
            };
            apply_moves(&mut bar, std::slice::from_ref(m));
        }
        panic!("did not settle: {bar:?}");
    }

    #[test]
    fn system_hider_sections() {
        let layout = Layout {
            shown: ids("s1 s2"),
            hidden: ids("h1"),
            always_hidden: ids("a1"),
        };
        let present = ids("s1 s2 h1 a1");
        // Everything starts on the wrong side, our control parked in the
        // hidden group, and a fixed system item at the right.
        let start = ids(&format!("s2 {CONTROL} s1 {SYSTEM_HIDER} h1 a1 clock"));
        let (bar, n) = settle(start, &layout, &present);
        let hider = bar.iter().position(|i| i.0 == SYSTEM_HIDER).unwrap();
        let mut left: Vec<_> = bar[..hider].iter().map(|i| i.0.as_str()).collect();
        left.sort();
        let right: Vec<_> = bar[hider + 1..].iter().map(|i| i.0.as_str()).collect();
        assert_eq!(left, vec!["a1", "h1"]);
        assert_eq!(right, vec![CONTROL, "s1", "s2", "clock"]);
        assert!(n <= 5, "{n} drags");
    }

    #[test]
    fn system_hider_leaves_hidden_order_to_macos() {
        let layout = Layout {
            shown: ids("s1"),
            hidden: ids("h1 h2"),
            always_hidden: vec![],
        };
        let bar = ids(&format!("h2 h1 {SYSTEM_HIDER} {CONTROL} s1"));
        assert!(plan_system_moves(&bar, &layout, &ids("s1 h1 h2")).is_empty());
    }

    #[test]
    fn system_hider_absent_plans_nothing() {
        let layout = Layout {
            shown: ids("s1"),
            hidden: ids("h1"),
            always_hidden: vec![],
        };
        assert!(plan_system_moves(&ids("h1 s1"), &layout, &ids("h1 s1")).is_empty());
    }

    #[test]
    fn system_hider_is_the_boundary() {
        let mk = |id: &str, x: f64| MenuItem {
            id: ItemId(id.into()),
            name: id.into(),
            subtitle: String::new(),
            bundle_id: String::new(),
            pid: 0,
            window_id: None,
            frame: crate::model::Rect::new(x, 0.0, 20.0, 24.0),
            kind: Default::default(),
            unmovable_reason: None,
        };
        // Parked dividers far off to the left must not matter.
        let items = vec![
            mk(DIVIDER_ALWAYS, -5000.0),
            mk(DIVIDER_HIDDEN, -3000.0),
            mk("a", 10.0),
            mk(SYSTEM_HIDER, 50.0),
            mk(CONTROL, 70.0),
            mk("b", 90.0),
        ];
        let got = observe_sections(&items);
        assert_eq!(
            got,
            vec![
                (ItemId("a".into()), Section::Hidden),
                (ItemId("b".into()), Section::Shown)
            ]
        );
    }

    #[test]
    fn first_scan_keeps_the_bar_as_it_is() {
        let mut cfg = Config::default();
        cfg.general.new_item_section = Section::Hidden;
        let fresh = adopt_new_items(&mut cfg, &[(ItemId("a".into()), Section::Shown)]);
        assert_eq!(fresh.len(), 1);
        assert_eq!(
            cfg.layout.section_of(&ItemId("a".into())),
            Some(Section::Shown)
        );
        // Later arrivals go where the setting says.
        adopt_new_items(&mut cfg, &[(ItemId("b".into()), Section::Shown)]);
        assert_eq!(
            cfg.layout.section_of(&ItemId("b".into())),
            Some(Section::Hidden)
        );
    }
}
