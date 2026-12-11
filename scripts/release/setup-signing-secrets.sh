#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Sets the GitHub Actions secrets the release job signs and notarizes with.
#
#   setup-signing-secrets.sh [--repo OWNER/NAME] [--identity SHA-1]
#                            [--p8 AuthKey_XXXXXXXXXX.p8 --issuer ISSUER-ID]
#
# Certificate: finds the Developer ID Application identity in your keychain
# (or the one --identity names), exports it with a random password, checks
# the export imports and signs the way CI will, then sets APPLE_CERTIFICATE
# and APPLE_CERTIFICATE_PASSWORD. macOS asks you to allow the export.
#
# API key (with --p8): App Store Connect can't create keys from a script, so
# download the .p8 from Users and Access → Integrations → App Store Connect
# API first. This reads the key ID from its file name, checks the key against
# Apple's notary service, then sets APPLE_API_KEY, APPLE_API_ISSUER and
# APPLE_API_KEY_CONTENTS. --cert-only or --api-only does just one half.
#
# Nothing secret is printed or passed on a command line, and the .p12 only
# exists in a private temporary folder until the script ends.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
REPO=""
IDENTITY_SHA=""
P8=""
ISSUER=""
DO_CERT=true
DO_API=true

usage() {
  sed -n '6,9p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --repo) REPO="${2:?}"; shift 2 ;;
    --identity) IDENTITY_SHA="${2:?}"; shift 2 ;;
    --p8) P8="${2:?}"; shift 2 ;;
    --issuer) ISSUER="${2:?}"; shift 2 ;;
    --cert-only) DO_API=false; shift ;;
    --api-only) DO_CERT=false; shift ;;
    -h | --help) usage ;;
    *) echo "unknown option: $1" >&2; usage ;;
  esac
done

if [[ -z "${REPO}" ]]; then
  REPO="$(cd "${ROOT}" && gh repo view --json nameWithOwner --jq .nameWithOwner)"
fi
gh auth status >/dev/null 2>&1 || { echo "Sign in to GitHub first: gh auth login" >&2; exit 1; }
echo "Setting signing secrets on ${REPO}"

WORK="$(umask 077 && mktemp -d "${TMPDIR:-/tmp}/stowaway-secrets.XXXXXX")"
TEST_KEYCHAIN=""
cleanup() {
  if [[ -n "${TEST_KEYCHAIN}" ]]; then
    security delete-keychain "${TEST_KEYCHAIN}" >/dev/null 2>&1 || true
  fi
  rm -rf "${WORK}"
}
trap cleanup EXIT

# Writes stdin to a secret without it ever being an argument.
set_secret() {
  gh secret set "$1" --repo "${REPO}" --app actions >/dev/null
  echo "  set $1"
}

if [[ "${DO_CERT}" == true ]]; then
  echo
  echo "Certificate"
  identities="$(security find-identity -v -p codesigning | awk '/Developer ID Application/ { print }')"
  if [[ -n "${IDENTITY_SHA}" ]]; then
    line="$(grep -i "${IDENTITY_SHA}" <<<"${identities}" || true)"
  else
    count="$(grep -c . <<<"${identities}" || true)"
    if [[ "${count}" -gt 1 ]]; then
      echo "More than one Developer ID Application identity; pick one with --identity <SHA-1>:" >&2
      echo "${identities}" >&2
      exit 1
    fi
    line="${identities}"
  fi
  if [[ -z "${line}" ]]; then
    echo "No Developer ID Application identity found in your keychain." >&2
    echo "Create one at developer.apple.com → Certificates, IDs & Profiles." >&2
    exit 1
  fi
  sha="$(awk '{ print $2 }' <<<"${line}")"
  name="$(sed -E 's/^[^"]*"(.*)"$/\1/' <<<"${line}")"
  echo "  using ${name}"

  P12="${WORK}/identity.p12"
  P12_PASSWORD="$(openssl rand -base64 30)"
  echo "  exporting it; allow the export if macOS asks"
  P12_PASSWORD="${P12_PASSWORD}" swift "${ROOT}/scripts/release/export-identity.swift" "${sha}" "${P12}"

  # Import it into a throwaway keychain the way the release job does, and
  # sign a file with it, so a bad export fails here and not in CI.
  TEST_KEYCHAIN="${WORK}/check.keychain-db"
  kc_password="$(openssl rand -base64 24)"
  security create-keychain -p "${kc_password}" "${TEST_KEYCHAIN}"
  security unlock-keychain -p "${kc_password}" "${TEST_KEYCHAIN}"
  security import "${P12}" -k "${TEST_KEYCHAIN}" -P "${P12_PASSWORD}" \
    -A -t cert -f pkcs12 -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple:,codesign: \
    -s -k "${kc_password}" "${TEST_KEYCHAIN}" >/dev/null
  if ! security find-identity -v -p codesigning "${TEST_KEYCHAIN}" | grep -q "${sha}"; then
    echo "The exported .p12 doesn't contain a usable signing identity." >&2
    exit 1
  fi
  cp /usr/bin/true "${WORK}/probe"
  codesign --force --sign "${sha}" --keychain "${TEST_KEYCHAIN}" "${WORK}/probe"
  codesign --verify "${WORK}/probe"
  echo "  the export imports and signs"

  base64 -i "${P12}" | set_secret APPLE_CERTIFICATE
  printf '%s' "${P12_PASSWORD}" | set_secret APPLE_CERTIFICATE_PASSWORD
fi

if [[ "${DO_API}" == true ]]; then
  echo
  echo "App Store Connect API key"
  if [[ -z "${P8}" ]]; then
    echo "  skipped: pass --p8 <AuthKey_XXXXXXXXXX.p8> (and --issuer) to set it"
  else
    [[ -f "${P8}" ]] || { echo "No such file: ${P8}" >&2; exit 1; }
    key_id="$(basename "${P8}" | sed -nE 's/^AuthKey_([A-Z0-9]+)\.p8$/\1/p')"
    if [[ -z "${key_id}" ]]; then
      echo "Can't read the key ID from ${P8}; keep Apple's AuthKey_<ID>.p8 name." >&2
      exit 1
    fi
    if [[ -z "${ISSUER}" ]]; then
      read -r -p "  Issuer ID (top of the App Store Connect API keys page): " ISSUER
    fi
    [[ -n "${ISSUER}" ]] || { echo "An issuer ID is needed." >&2; exit 1; }
    echo "  checking key ${key_id} with Apple's notary service"
    if ! xcrun notarytool history --key "${P8}" --key-id "${key_id}" --issuer "${ISSUER}" >/dev/null; then
      echo "Apple didn't accept that key, key ID and issuer." >&2
      exit 1
    fi
    echo "  Apple accepted it"
    printf '%s' "${key_id}" | set_secret APPLE_API_KEY
    printf '%s' "${ISSUER}" | set_secret APPLE_API_ISSUER
    set_secret APPLE_API_KEY_CONTENTS <"${P8}"
  fi
fi

echo
echo "Done. Secrets on ${REPO}:"
gh secret list --repo "${REPO}" --app actions
