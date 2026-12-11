#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Assembles Stowaway.app from built binaries. Used by scripts/bundle.sh for
# local builds and by scripts/release/package-macos.sh for releases.
#
#   make-app.sh <dir with Stowaway and stowawayctl> <dest .app> <version>
#
# The app is left unsigned; the caller signs it.
set -eu

BIN_DIR=${1:?directory holding the Stowaway and stowawayctl binaries}
APP=${2:?path of the .app to create}
VERSION=${3:?version, such as 1.2.3}

for b in Stowaway stowawayctl; do
	if [ ! -f "$BIN_DIR/$b" ]; then
		echo "Missing binary: $BIN_DIR/$b" >&2
		exit 1
	fi
done

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$BIN_DIR/Stowaway" "$APP/Contents/MacOS/Stowaway"
# The CLI ships inside the app too, so it is signed and notarized with it.
cp "$BIN_DIR/stowawayctl" "$APP/Contents/MacOS/stowawayctl"
chmod +x "$APP/Contents/MacOS/Stowaway" "$APP/Contents/MacOS/stowawayctl"

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$APP/Contents/Resources"
cp "$ROOT/assets/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"

cat >"$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>dev.stowaway.Stowaway</string>
  <key>CFBundleName</key><string>Stowaway</string>
  <key>CFBundleDisplayName</key><string>Stowaway</string>
  <key>CFBundleExecutable</key><string>Stowaway</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key>
  <string>Stowaway runs the AppleScript conditions you add to triggers.</string>
  <key>CFBundleURLTypes</key>
  <array><dict>
    <key>CFBundleURLName</key><string>Stowaway Automation</string>
    <key>CFBundleURLSchemes</key><array><string>stowaway</string></array>
  </dict></array>
</dict>
</plist>
PLIST
