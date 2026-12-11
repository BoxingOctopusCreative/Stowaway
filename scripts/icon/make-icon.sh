#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Regenerates the artwork in assets/: AppIcon.png and AppIcon.icns from
# scripts/icon/make-icon.swift, and the DMG window's background (1x and
# Retina) from scripts/icon/make-dmg-background.swift. The results are committed, so builds don't
# need to run this; run it after changing the drawing.
set -eu
cd "$(dirname "$0")/../.."

WORK=$(mktemp -d "${TMPDIR:-/tmp}/stowaway-icon.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

mkdir -p assets
swift scripts/icon/make-icon.swift assets/AppIcon.png
SET="$WORK/AppIcon.iconset"
mkdir "$SET"
for size in 16 32 128 256 512; do
	sips -z "$size" "$size" assets/AppIcon.png --out "$SET/icon_${size}x${size}.png" >/dev/null
	double=$((size * 2))
	sips -z "$double" "$double" assets/AppIcon.png --out "$SET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o assets/AppIcon.icns
swift scripts/icon/make-dmg-background.swift assets/dmg-background.png 1
swift scripts/icon/make-dmg-background.swift assets/dmg-background@2x.png 2
echo "wrote the icon and DMG background in assets/"
