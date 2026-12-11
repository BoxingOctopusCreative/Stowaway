# Stowaway — behavioural specification

Stowaway is an original macOS menu bar manager written in Rust. This document
describes the **observable behaviour** it implements. It was written from the
user-facing surface of a commercial menu bar manager: its UI strings, its
scripting dictionary, its URL schemes and its Info.plist. It does not describe
how that product is built. No code, artwork, names or internal design were
carried over, and the licensing, trial, payment and self-update mechanisms are
out of scope.

Status legend: ✅ implemented · 🟡 partial · ⛔ not implemented (yet)

## 1. Menu bar sections

| # | Behaviour | Status |
|---|---|---|
| 1.1 | Every third-party and system menu bar item belongs to one of three sections: **Shown**, **Hidden**, **Always Hidden**. | ✅ |
| 1.2 | Hidden items are revealed by clicking the app's own menu bar item, by hotkey, by hovering or clicking empty menu bar space, or by scrolling on the menu bar. Always Hidden items are revealed with ⌥-click or a separate hotkey. | ✅ (swipe gestures ⛔) |
| 1.3 | Revealed items re-hide after a configurable **autohide delay**. Re-hiding pauses while a revealed item's menu is open. | ✅ |
| 1.4 | **Show behaviour** when revealing: hidden items appear *at the end*, *at the start*, or *in their original position*. | 🟡 (divider model always reveals in place) |
| 1.5 | Optionally **hide Shown items** to make room while Hidden items are revealed. | ⛔ (the config flag exists but isn't wired up; the tray covers the same need) |
| 1.6 | Optionally **hide the frontmost app's menus** when the reveal would not fit. | ⛔ |
| 1.7 | A **new-item marker** sets the section new, unknown items go to. | ✅ |
| 1.8 | **Spacers**: blank items of configurable width in any section. | ✅ |
| 1.9 | **Item groups**: one custom item that reveals a set of chosen items when activated. | 🟡 (model + reveal; no custom icon editor) |
| 1.10 | **Automatic overflow**: when Shown items do not fit beside the frontmost app's menus, hide Shown items from the left until they fit, and bring them back when space returns. The saved layout is never changed by this. | 🟡 (logic tested; acts through the ⌘-drag mover, not checked on a real bar) |
| 1.11 | **Show All**: reveal every section, Always Hidden included, when there is room. | ✅ |
| 1.12 | **Focus mode**: hide everything except Control Center, Siri and the clock until it is switched off. Leaving focus mode returns to the saved layout. | ✅ |
| 1.13 | Items are moved between sections by ⌘-dragging them. The app can also do this itself through synthetic ⌘-drag events ("Sort My Bar"). | 🟡 (move planning tested; the drag itself not checked on a real bar) |
| 1.14 | Items the system marks as immovable are flagged with a reason. | ✅ |

## 2. Floating bar ("Tray")

| # | Behaviour | Status |
|---|---|---|
| 2.1 | Optionally show hidden items in a floating panel under the menu bar instead of in place. | ✅ (app-icon images) |
| 2.2 | Turn the floating bar on automatically when items do not fit. | ✅ (flag + overflow check) |
| 2.3 | Clicking an entry in the floating bar shows and clicks the real item. | ✅ |
| 2.4 | The floating bar hides when the pointer leaves it, after a delay. | ✅ |

## 3. Search and keyboard

| # | Behaviour | Status |
|---|---|---|
| 3.1 | **Quick Search**: a hotkey opens a search field that fuzzy-matches item names and owning apps. Enter shows and clicks the top result. | ✅ |
| 3.2 | **Keyboard navigate**: move between menu bar items with the arrow keys. | ⛔ |
| 3.3 | **Hotkeys** to toggle Hidden, toggle Always Hidden, Show All, Search, Focus, switch profile, and per-item "show and click". | ✅ |

## 4. Triggers ("show for update")

A trigger has a set of conditions combined with **all** or **any**, and an
action: show items for N seconds, or apply a profile while the trigger holds.

| Condition | Status |
|---|---|
| Battery above / below a percentage; on AC or battery power | ✅ |
| Connected Wi-Fi network name | ✅ (reads the SSID through `ipconfig`; macOS may need Location access) |
| An app is frontmost / an app is running | ✅ |
| A script exits 0, or its output matches a string | ✅ |
| Time-of-day window and weekdays | ✅ |
| Attached display set (an external display connected) | ✅ |
| A menu bar item's image changes | 🟡 (hash compare hook; needs Screen Recording capture) |
| Location | ⛔ |

Triggers are polled at a configurable interval. Imported triggers stay disabled
until the user turns them on. Several overlapping reveal "owners" (trigger,
hotkey, hover and so on) are reference-counted, so releasing one owner does not
hide an item that another owner still shows.

## 5. Profiles (presets)

| # | Behaviour | Status |
|---|---|---|
| 5.1 | Save the current section layout as a named profile, apply it, delete it. | ✅ |
| 5.2 | Switch profiles by hotkey, by trigger (temporary override that ends when the trigger ends), by the displays attached, and on launch. | ✅ |
| 5.3 | A failed apply restores the previous selection and reports an error. | ✅ |
| 5.4 | Import and export profiles and the whole configuration. | ✅ (`.stowawayconfig` JSON) |

## 6. Appearance

| # | Behaviour | Status |
|---|---|---|
| 6.1 | Tint the menu bar: solid colour, gradient (stops plus angle), or none. | ✅ |
| 6.2 | Border colour and width, shadow, rounded "pill" shape with margins. | ✅ |
| 6.3 | Styling turns off while the system menu bar auto-hides. | ✅ |
| 6.4 | System-wide menu bar item spacing (default / custom points). Takes effect after logging out. | ✅ (via `defaults -currentHost`) |
| 6.5 | Glass and material effects | ⛔ |

## 7. Automation

| Surface | Status |
|---|---|
| URL scheme: `stowaway://toggle`, `show?item=ID&click=left`, `activate?item=ID`, `search`, `profile?name=X`, `showall`, `focus` | ✅ |
| CLI `stowawayctl`: `list`, `details` (JSON with id, name, subtitle, bundle id, section), `show`, `activate`, `toggle`, `search`, `profile`, `export`, `import` over a local Unix socket | ✅ |
| AppleScript dictionary, Shortcuts/App Intents | ⛔ (the CLI covers the same commands) |

## 8. General

| # | Behaviour | Status |
|---|---|---|
| 8.1 | Runs as an agent app with no Dock icon. | ✅ |
| 8.2 | Optionally hide its own menu bar item; it is then reached by hotkey or URL. | ✅ |
| 8.3 | Hide all items on inactive menu bars (multi-display). | ⛔ |
| 8.4 | Permission onboarding for Accessibility and Screen Recording. | 🟡 (shows the system Accessibility prompt; no walkthrough) |
| 8.5 | Diagnostics log | ✅ (`~/Library/Logs/Stowaway.log`) |
| 8.6 | Reset all preferences | ✅ (Settings › Advanced, or `stowawayctl reset`) |
| 8.7 | A settings window for every option: drag-and-drop layout, shortcut recorder, trigger and profile editors, appearance with a live preview, and export/import. Changes are validated before they're saved. | ✅ |

## 9. Platform notes and what has been verified

- **macOS 26 and later.** Status items are no longer windows of their own
  apps. A system agent draws all of them, so Stowaway reads item positions
  from each app's Accessibility "extras" menu bar. **Without Accessibility
  access it can't see any items.** On macOS 15 and earlier it also matches
  per-item status windows.
- **macOS 27: the system hides items itself.** MenuBarAgent lays out every
  status item, ignores the length an item asks for (a 5002 pt divider moved
  nothing), and adds its own "Show Hidden Menu Bar Items" button. Items left
  of it sit stacked behind it until it is clicked, then line up where the app
  menus were. When that button is present Stowaway treats it as the boundary
  between Shown and Hidden: revealing clicks it, moving ⌘-drags across it
  (opening it first so hidden items can be grabbed), the dividers are hidden,
  Always Hidden folds into Hidden, focus mode and automatic overflow are off.
  The button has no Accessibility action, so it is clicked with a posted
  event. System items are named by the identifier of the item inside each
  agent group (`com.apple.menuextra.clock`), not by position.
- **UI.** Every window is a Slint component (winit backend, OpenGL renderer).
  Window levels, Spaces and click-through are set on the NSWindow winit
  creates. Status items and their menus are AppKit: Slint's tray icon can't
  be resized to hide items, read its frame or keep its position.
- **Verified here (macOS 27.0.1):** the core test suite (35 tests), every
  settings page, the tray and Quick Search rendered with sample data (dark
  mode), config round trips through the socket while the settings window is
  open, an invalid config rejected with its reason, the app
  launching as an agent, the control socket and every CLI command that needs
  no permission (ping, toggle, focus, profiles, export, import, quit), the
  `stowaway://` URL scheme, and error reporting for unknown items.
- **Verified with Accessibility (macOS 27.0.1):** item discovery and naming,
  ⌘-dragging items across macOS's button by posted events, and that divider
  width has no effect there. Screen Recording was not granted, so nothing was
  checked by eye; positions come from Accessibility.
- **Don't run two menu bar managers at once.** They fight over item
  positions.

## 10. Not in scope

These are separate utilities bundled with the original product: weather,
calendar, music control, clipboard history, keep-awake, colour picker, a notch
shelf with AirDrop, and the licensing, trial and update channels.
