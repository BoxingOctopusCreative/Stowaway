# Stowaway

A menu bar manager for macOS, written in Rust. It hides, groups and arranges
menu bar items, and you can drive it with hotkeys, triggers, a CLI and URLs.
[SPEC.md](SPEC.md) lists every behaviour and its status.

## Build

```sh
./scripts/bundle.sh          # → dist/Stowaway.app and dist/stowawayctl
open dist/Stowaway.app
```

Grant **Accessibility** when asked (System Settings › Privacy & Security ›
Accessibility). Stowaway needs it to see, click and move menu bar items.

## Use

- **Click** the « item to show hidden items. **⌥-click** shows Always Hidden
  items too. **Right-click** opens the menu: move items between sections,
  arrange the bar, profiles, focus mode, the tray and settings.
- **⌘-drag** items to the left of the faint dividers to hide them:
  `[always hidden] | [hidden] | « [shown]`.
- **macOS 27 and later** has its own button for hidden menu bar items, and
  ignores the divider trick. When that button is on the bar, Stowaway uses it:
  items left of it are hidden, Stowaway clicks it to show them, and moving an
  item ⌘-drags it across it. The dividers are put away, Always Hidden behaves
  like Hidden, and focus mode is off. On first launch Stowaway ⌘-drags its own
  icon out of macOS's hidden group, which moves the pointer for a moment.
- Default hotkeys: ⌃⌥⌘B toggles hidden items, ⌃⌥⇧⌘B shows everything,
  ⌃⌥⌘Space opens Quick Search.

## Settings

Choose **Settings…** from the « menu, press ⌘, while Stowaway is active, or run
`stowawayctl settings`. The window has seven pages:

- **General:** how hidden items are revealed and when they hide again.
- **Menu Bar Items:** drag items between Shown, Hidden and Always Hidden,
  and manage spacers and item groups.
- **Hotkeys:** a shortcut recorder for every action, plus per-item "show
  and click" shortcuts.
- **Triggers:** a condition and action editor.
- **Profiles:** save, apply, rename, add a shortcut, tie to displays, or
  apply at launch.
- **Appearance:** tint, gradient, border, pill shape, shadow, item spacing.
- **Advanced:** permissions, export and import, the log, reset.

The window, the tray, Quick Search and the menu bar tint are drawn with
[Slint](https://slint.dev). The status items and their menus stay native,
since hiding works by resizing real status items.

Changes save as you make them and are checked first. Invalid combinations,
such as two actions on one shortcut, are refused with the reason shown.
Everything is stored in `~/Library/Application Support/Stowaway/config.json`.
[examples/config.json](examples/config.json) shows the format.

## CLI and URLs

`stowawayctl` is an optional command-line tool for scripting the running
app. It ships inside the app rather than on the disk image. To use it from
Terminal, link it into your PATH:

```sh
ln -s /Applications/Stowaway.app/Contents/MacOS/stowawayctl /usr/local/bin/stowawayctl
```

```sh
stowawayctl list                         # item ids
stowawayctl details                      # JSON with name, app, section
stowawayctl activate com.apple.controlcenter/com.apple.menuextra.battery
stowawayctl move <id> hidden
stowawayctl profile Work
stowawayctl export backup.stowawayconfig
open "stowaway://show?item=<id>&click=right"
```

## Layout

| Crate | What it is |
|---|---|
| `crates/stowaway-core` | Platform-independent logic: config, layout planning, reveal state, triggers, profiles, search, hotkey parsing, automation protocol. Fully unit-tested (`cargo test`). |
| `crates/stowaway-app` | The macOS app: status items, Accessibility scanning, the ⌘-drag mover, Carbon hotkeys and the control socket. Its windows are Slint components in `ui/`: settings, tray, Quick Search and the tint. |
| `crates/stowawayctl` | Command-line client. |

The app icon (`assets/AppIcon.icns`) and the DMG window's background are
drawn in code by `scripts/icon/make-icon.swift` and
`scripts/icon/make-dmg-background.swift`. After changing either, run
`scripts/icon/make-icon.sh` to regenerate everything in `assets/`.

## Releases and CI

Every pull request merged into `main` is released. Label the pull request to
pick the version bump: `release:major`, `release:minor`, `release:patch` (the
default when there's no label) or `release:none` to merge without releasing.
The "Check release label" check says what merging will release. A release
can also be started by hand from the Release workflow.

- **`test.yml`** runs on pull requests (and before every release): `cargo fmt
  --check`, Clippy with warnings as errors and the tests on macOS, ShellCheck
  and the version helpers, and an unsigned universal DMG build.
- **`release.yml`** works out the next version from the latest `v*` tag, runs
  the tests, builds Apple silicon and Intel binaries and joins them, then
  signs the app with the Developer ID certificate, notarizes and staples the
  DMG, and publishes a GitHub release tagged `vX.Y.Z`. The version isn't
  committed: the tag is the record.

Releases need these repository secrets: `APPLE_CERTIFICATE` (base64 of the
Developer ID Application .p12), `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_API_KEY`, `APPLE_API_ISSUER` and `APPLE_API_KEY_CONTENTS` (an App
Store Connect API key and its .p8).

`scripts/release/setup-signing-secrets.sh` sets all five from your Mac: it
exports the Developer ID identity from your keychain with a random password,
checks it signs, and, given the API key's `.p8` (`--p8 AuthKey_….p8 --issuer
<issuer ID>`), checks the key with Apple's notary service before uploading it.

To build a release DMG locally, signed with an identity from your keychain
(the DMG is laid out by [dmgbuild](https://github.com/dmgbuild/dmgbuild)):

```sh
pip install -r scripts/release/requirements.txt
scripts/release/build-universal.sh build/bin
APPLE_SIGNING_IDENTITY="Developer ID Application: …" \
  scripts/release/package-macos.sh build/bin dist 1.2.3
```

Without `APPLE_SIGNING_IDENTITY` it signs ad hoc, which is fine to try
locally but can't be notarized.

## Licences

Stowaway is licensed under the [Mozilla Public License 2.0](LICENSE).

Stowaway uses Slint 1.19 under its Royalty-free Licence 2.0, which asks
desktop apps to credit Slint. The settings window's Advanced page does so.
`Stowaway --snapshot-settings <dir>` and `--snapshot-panels <dir>` save PNGs
of every window, for checking the UI without screen recording.
