#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Builds Stowaway.app and stowawayctl into ./dist for local use.
# Releases are built by scripts/release/package-macos.sh instead.
set -eu
cd "$(dirname "$0")/.."
cargo build --release
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP=dist/Stowaway.app
mkdir -p dist
scripts/release/make-app.sh target/release "$APP" "$VERSION"
cp target/release/stowawayctl dist/stowawayctl
# Ad-hoc signature so Accessibility permission sticks between launches of
# the same build. Every rebuild needs the permission granted again; a
# Developer ID signature (as releases have) keeps it across versions.
codesign --force --sign - "$APP" >/dev/null
echo "built $APP and dist/stowawayctl"
