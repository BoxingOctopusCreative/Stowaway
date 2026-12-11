#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Builds release binaries for Apple silicon and Intel and joins them into
# universal binaries.
#
#   build-universal.sh <output-dir>
#
# Writes <output-dir>/Stowaway and <output-dir>/stowawayctl. Needs the
# aarch64-apple-darwin and x86_64-apple-darwin Rust targets installed.
set -eu

OUT=${1:?output directory}
cd "$(dirname "$0")/../.."

for target in aarch64-apple-darwin x86_64-apple-darwin; do
	cargo build --release --locked --target "$target"
done

mkdir -p "$OUT"
for b in Stowaway stowawayctl; do
	lipo -create \
		"target/aarch64-apple-darwin/release/$b" \
		"target/x86_64-apple-darwin/release/$b" \
		-output "$OUT/$b"
	lipo -info "$OUT/$b"
done
