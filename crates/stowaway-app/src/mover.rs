//! Moving and clicking menu bar items with synthetic mouse events.
//!
//! macOS lets the user rearrange menu bar items by ⌘-dragging them. The mover
//! does the same with posted events, then scans again to check the result.

use crate::ffi::{self, CGPoint};
use crate::scan::{self, AppNames, OwnWindows};
use anyhow::{bail, Result};
use std::thread::sleep;
use std::time::Duration;
use stowaway_core::automation::Click;
use stowaway_core::config::Layout;
use stowaway_core::layout::{plan_moves, plan_system_moves, Move};
use stowaway_core::model::Rect;
use stowaway_core::model::{ItemId, MenuItem};

fn pt(x: f64, y: f64) -> CGPoint {
    CGPoint { x, y }
}

/// ⌘-drags `item` to `to`, then puts the pointer back where it was.
pub fn cmd_drag(item: &MenuItem, to: CGPoint) {
    let home = ffi::cursor_location();
    let from = pt(item.frame.mid_x(), item.frame.mid_y());
    let cmd = ffi::kCGEventFlagMaskCommand;
    ffi::post_mouse(ffi::kCGEventMouseMoved, from, 0);
    sleep(Duration::from_millis(30));
    ffi::post_mouse(ffi::kCGEventLeftMouseDown, from, cmd);
    sleep(Duration::from_millis(60));
    const STEPS: i32 = 10;
    for i in 1..=STEPS {
        let t = i as f64 / STEPS as f64;
        let p = pt(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        ffi::post_mouse(ffi::kCGEventLeftMouseDragged, p, cmd);
        sleep(Duration::from_millis(15));
    }
    sleep(Duration::from_millis(40));
    ffi::post_mouse(ffi::kCGEventLeftMouseUp, to, cmd);
    sleep(Duration::from_millis(120));
    unsafe { ffi::CGWarpMouseCursorPosition(home) };
}

/// A plain left click at a point, then the pointer goes back.
pub fn click_at(r: Rect) {
    let home = ffi::cursor_location();
    let at = pt(r.mid_x(), r.mid_y());
    ffi::post_mouse(ffi::kCGEventMouseMoved, at, 0);
    sleep(Duration::from_millis(20));
    ffi::post_mouse(ffi::kCGEventLeftMouseDown, at, 0);
    sleep(Duration::from_millis(40));
    ffi::post_mouse(ffi::kCGEventLeftMouseUp, at, 0);
    sleep(Duration::from_millis(40));
    unsafe { ffi::CGWarpMouseCursorPosition(home) };
}

/// Opens or closes macOS's hidden items (macOS 27) and waits for it to
/// happen. Returns false when there is no such button or it didn't respond.
pub fn set_system_hider(open: bool) -> bool {
    let Some((frame, now)) = scan::system_hider() else {
        return false;
    };
    if now == open {
        return true;
    }
    click_at(frame);
    for _ in 0..15 {
        sleep(Duration::from_millis(100));
        if scan::system_hider().is_some_and(|(_, o)| o == open) {
            return true;
        }
    }
    false
}

/// What the bar should end up as.
#[derive(Clone)]
pub enum Target {
    /// Stowaway's dividers: the full left-to-right order.
    Order(Vec<ItemId>),
    /// macOS's own hidden-items button: the layout and the items taking part.
    System(Layout, Vec<ItemId>),
}

/// Clicks an item. A plain left click goes through Accessibility when it can,
/// which doesn't move the pointer; anything else is a posted click.
pub fn click(item: &MenuItem, kind: Click) {
    if kind == Click::None {
        return;
    }
    if kind == Click::Left && scan::ax_press(item) {
        return;
    }
    let home = ffi::cursor_location();
    let at = pt(item.frame.mid_x(), item.frame.mid_y());
    let (down, up, flags) = match kind {
        Click::Left => (ffi::kCGEventLeftMouseDown, ffi::kCGEventLeftMouseUp, 0),
        Click::Right => (ffi::kCGEventRightMouseDown, ffi::kCGEventRightMouseUp, 0),
        Click::OptionLeft => (
            ffi::kCGEventLeftMouseDown,
            ffi::kCGEventLeftMouseUp,
            ffi::kCGEventFlagMaskAlternate,
        ),
        Click::OptionRight => (
            ffi::kCGEventRightMouseDown,
            ffi::kCGEventRightMouseUp,
            ffi::kCGEventFlagMaskAlternate,
        ),
        Click::None => unreachable!(),
    };
    ffi::post_mouse(ffi::kCGEventMouseMoved, at, 0);
    sleep(Duration::from_millis(20));
    ffi::post_mouse(down, at, flags);
    sleep(Duration::from_millis(40));
    ffi::post_mouse(up, at, flags);
    sleep(Duration::from_millis(40));
    unsafe { ffi::CGWarpMouseCursorPosition(home) };
}

/// Rearranges the menu bar until it matches `desired`, one drag at a time,
/// scanning again after each drag. Runs off the main thread, because some
/// of the items being dragged are our own and need our main thread free.
pub fn arrange(target: &Target, own: &OwnWindows) -> Result<usize> {
    let mut names = AppNames::default();
    let mut done = 0;
    let budget = match target {
        Target::Order(d) => d.len(),
        Target::System(_, p) => p.len() + 1,
    } * 2
        + 4;
    for _ in 0..budget {
        // Let the main thread refresh our own items' frames after the last drag.
        sleep(Duration::from_millis(300));
        let scanned = scan::scan(own, &mut names);
        if let Target::System(..) = target {
            // Hidden items only have a real place on the bar while showing.
            if scanned.hider_open == Some(false) {
                if !set_system_hider(true) {
                    bail!("macOS's button for hidden menu bar items didn't open");
                }
                continue;
            }
        }
        let items = scanned.items;
        let current: Vec<ItemId> = items.iter().map(|i| i.id.clone()).collect();
        let moves = match target {
            Target::Order(desired) => plan_moves(&current, desired),
            Target::System(layout, present) => plan_system_moves(&current, layout, present),
        };
        let Some(mv) = moves.first() else {
            return Ok(done);
        };
        let (item_id, anchor_id, right) = match mv {
            Move::LeftOf { item, anchor } => (item, anchor, false),
            Move::RightOf { item, anchor } => (item, anchor, true),
        };
        let find = |id: &ItemId| items.iter().find(|i| &i.id == id);
        let (Some(item), Some(anchor)) = (find(item_id), find(anchor_id)) else {
            bail!("{item_id} or {anchor_id} disappeared while arranging");
        };
        if let Some(why) = &item.unmovable_reason {
            bail!("{} can't be moved: {why}", item.name);
        }
        if item.frame.x < 0.0 || anchor.frame.x < 0.0 {
            bail!(
                "{} is off screen; reveal all sections before arranging",
                item.name
            );
        }
        let to = if right {
            pt(anchor.frame.max_x() - 2.0, anchor.frame.mid_y())
        } else {
            pt(anchor.frame.x + 2.0, anchor.frame.mid_y())
        };
        cmd_drag(item, to);
        done += 1;
    }
    bail!("the menu bar did not settle after {done} moves; some items may not allow ⌘-dragging")
}
