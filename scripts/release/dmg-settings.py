# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# dmgbuild settings for Stowaway's disk image. package-macos.sh runs
#
#   dmgbuild -s dmg-settings.py -D app=<Stowaway.app> -D root=<repo> \
#     Stowaway <out.dmg>
#
# The icon positions must match the ones the background is drawn for, in
# scripts/icon/make-dmg-background.swift.
import os.path

app = defines["app"]  # noqa: F821 (dmgbuild provides `defines`)
root = defines["root"]  # noqa: F821

format = "UDZO"
filesystem = "HFS+"

# stowawayctl isn't on the image: it's inside the app, at
# Stowaway.app/Contents/MacOS/stowawayctl.
files = [app]
symlinks = {"Applications": "/Applications"}

# The volume's icon in Finder: the app's own icon.
icon = os.path.join(app, "Contents", "Resources", "AppIcon.icns")

# dmgbuild picks up dmg-background@2x.png next to it for Retina screens.
background = os.path.join(root, "assets", "dmg-background.png")

window_rect = ((200, 120), (660, 340))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False

arrange_by = None
icon_size = 112
text_size = 13
label_pos = "bottom"
icon_locations = {
    "Stowaway.app": (170, 185),
    "Applications": (490, 185),
}
