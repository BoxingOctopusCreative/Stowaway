#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Sets the workspace version in Cargo.toml, so the built app reports the
# release it belongs to. Releases don't commit this change: the tag is the
# record of the version.
#
#   set-version.sh 1.2.3
set -eu

VERSION=${1:?version, such as 1.2.3}
case $VERSION in
*[!0-9.]* | *..* | .* | *.)
	echo "version \"$VERSION\" is not MAJOR.MINOR.PATCH" >&2
	exit 2
	;;
esac

cd "$(dirname "$0")/../.."
# Only the first `version = ` line, which is [workspace.package]'s.
awk -v v="$VERSION" '!done && /^version = "/ { print "version = \"" v "\""; done = 1; next } { print }' \
	Cargo.toml >Cargo.toml.new
mv Cargo.toml.new Cargo.toml
got=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "$got" != "$VERSION" ]; then
	echo "Cargo.toml says $got, expected $VERSION" >&2
	exit 1
fi
