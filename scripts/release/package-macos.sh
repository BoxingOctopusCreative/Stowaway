#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Builds a signed, notarized Stowaway DMG from release binaries.
#
#   package-macos.sh <dir with Stowaway and stowawayctl> <output-dir> <version>
#
# Writes <output-dir>/Stowaway_<version>_macos_universal.dmg.
#
# Signing (adapted from Grimoire's release job): when APPLE_CERTIFICATE (a
# base64 .p12) and APPLE_CERTIFICATE_PASSWORD are set, they are imported into a
# throwaway keychain and the Developer ID Application identity inside is used.
# Otherwise APPLE_SIGNING_IDENTITY names one in the login keychain. With
# neither, the app is signed ad hoc, which is fine for a local try but can't
# be notarized. In CI a Developer ID identity and notarization are required,
# unless ALLOW_UNSIGNED=1 (the pull request check, which has no secrets).
#
# Notarization runs when APPLE_API_KEY, APPLE_API_ISSUER and
# APPLE_API_KEY_PATH (an App Store Connect .p8) are set.
set -euo pipefail

BIN_DIR="${1:?directory holding the Stowaway and stowawayctl binaries}"
OUT="${2:?output directory}"
VERSION="${3:?version, such as 1.2.3}"

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
ENTITLEMENTS="${ROOT}/scripts/release/Stowaway.entitlements"
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/stowaway-app.XXXXXX")"
KEYCHAIN_PATH=""
PREVIOUS_KEYCHAINS=""

cleanup() {
  if [[ -n "${KEYCHAIN_PATH}" ]]; then
    security delete-keychain "${KEYCHAIN_PATH}" >/dev/null 2>&1 || true
  fi
  if [[ -n "${PREVIOUS_KEYCHAINS}" ]]; then
    # shellcheck disable=SC2086
    security list-keychains -d user -s ${PREVIOUS_KEYCHAINS} >/dev/null 2>&1 || true
  fi
  rm -rf "${STAGE}"
}
trap cleanup EXIT

APP="${STAGE}/Stowaway.app"
"${ROOT}/scripts/release/make-app.sh" "${BIN_DIR}" "${APP}" "${VERSION}"

IDENTITY=""
if [[ -n "${APPLE_CERTIFICATE:-}" && -n "${APPLE_CERTIFICATE_PASSWORD:-}" ]]; then
  KEYCHAIN_PATH="${STAGE}/build.keychain-db"
  KEYCHAIN_PASSWORD="$(openssl rand -base64 32)"
  CERT_PATH="${STAGE}/certificate.p12"
  printf '%s' "${APPLE_CERTIFICATE}" | base64 -D >"${CERT_PATH}"
  PREVIOUS_KEYCHAINS="$(security list-keychains -d user | tr -d '"' | tr '\n' ' ')"
  security create-keychain -p "${KEYCHAIN_PASSWORD}" "${KEYCHAIN_PATH}"
  security set-keychain-settings -lut 21600 "${KEYCHAIN_PATH}"
  security unlock-keychain -p "${KEYCHAIN_PASSWORD}" "${KEYCHAIN_PATH}"
  security import "${CERT_PATH}" \
    -k "${KEYCHAIN_PATH}" \
    -P "${APPLE_CERTIFICATE_PASSWORD}" \
    -A -t cert -f pkcs12 \
    -T /usr/bin/codesign \
    -T /usr/bin/security
  rm -f "${CERT_PATH}"
  security set-key-partition-list \
    -S apple-tool:,apple:,codesign: \
    -s -k "${KEYCHAIN_PASSWORD}" \
    "${KEYCHAIN_PATH}" >/dev/null
  # shellcheck disable=SC2086
  security list-keychains -d user -s "${KEYCHAIN_PATH}" ${PREVIOUS_KEYCHAINS}
  IDENTITY="$(security find-identity -v -p codesigning "${KEYCHAIN_PATH}" | awk -F'"' '/Developer ID Application/{print $2; exit}')"
elif [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  IDENTITY="${APPLE_SIGNING_IDENTITY}"
fi

STRICT=false
if [[ "${CI:-}" == "true" && "${ALLOW_UNSIGNED:-}" != "1" ]]; then
  STRICT=true
fi

if [[ "${STRICT}" == "true" && -z "${IDENTITY}" ]]; then
  echo "Could not find a Developer ID Application identity in APPLE_CERTIFICATE." >&2
  exit 1
fi

# timestamp.apple.com often accepts the request and then sends nothing.
# codesign gives up after about 15 seconds: "A timestamp was expected but was not found."
sign_with_timestamp() {
  local target="$1"
  shift
  local attempt err="${STAGE}/codesign.err"
  for attempt in 1 2 3 4 5; do
    if codesign "$@" "${target}" 2>"${err}"; then
      rm -f "${err}"
      return 0
    fi
    echo "codesign failed for ${target} (attempt ${attempt} of 5):" >&2
    cat "${err}" >&2
    if [[ "${attempt}" -eq 5 ]]; then
      echo "Could not get a secure timestamp from timestamp.apple.com." >&2
      echo "Notarization needs that host reachable on port 80." >&2
      rm -f "${err}"
      return 1
    fi
    sleep $((attempt * 3))
  done
}

if [[ -n "${IDENTITY}" ]]; then
  echo "Signing with ${IDENTITY}"
  # Inside out: the bundled CLI, then the app with its entitlements.
  sign_with_timestamp "${APP}/Contents/MacOS/stowawayctl" \
    --force --options runtime --timestamp --sign "${IDENTITY}"
  sign_with_timestamp "${APP}" \
    --force --options runtime --timestamp \
    --entitlements "${ENTITLEMENTS}" \
    --sign "${IDENTITY}"
else
  echo "No signing identity; signing ad hoc. This build can't be notarized."
  codesign --force --sign - "${APP}/Contents/MacOS/stowawayctl"
  codesign --force --sign - --entitlements "${ENTITLEMENTS}" "${APP}"
fi
codesign --verify --strict --verbose=2 "${APP}"

# The disk image: the app and a link to Applications, in a
# window with a background and fixed icon positions. dmgbuild writes the
# window layout itself rather than scripting Finder, so this works on a
# headless runner. DMGBUILD names it, or it is found on PATH
# (pip install -r scripts/release/requirements.txt).
DMGBUILD="${DMGBUILD:-$(command -v dmgbuild || true)}"
if [[ -z "${DMGBUILD}" ]]; then
  echo "dmgbuild not found: pip install -r scripts/release/requirements.txt" >&2
  exit 1
fi
mkdir -p "${OUT}"
DMG="${OUT}/Stowaway_${VERSION}_macos_universal.dmg"
rm -f "${DMG}"
"${DMGBUILD}" -s "${ROOT}/scripts/release/dmg-settings.py" \
  -D app="${APP}" -D root="${ROOT}" \
  Stowaway "${DMG}"

if [[ -n "${IDENTITY}" ]]; then
  sign_with_timestamp "${DMG}" --force --timestamp --sign "${IDENTITY}"
fi

if [[ -n "${IDENTITY}" && -n "${APPLE_API_KEY:-}" && -n "${APPLE_API_ISSUER:-}" && -n "${APPLE_API_KEY_PATH:-}" ]]; then
  echo "Notarizing ${DMG}"
  xcrun notarytool submit "${DMG}" \
    --key "${APPLE_API_KEY_PATH}" \
    --key-id "${APPLE_API_KEY}" \
    --issuer "${APPLE_API_ISSUER}" \
    --wait
  xcrun stapler staple "${DMG}"
  xcrun stapler validate "${DMG}"
elif [[ "${STRICT}" == "true" ]]; then
  echo "App Store Connect API key not set; can't notarize." >&2
  exit 1
fi

echo "Wrote ${DMG}"
