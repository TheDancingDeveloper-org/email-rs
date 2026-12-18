#!/usr/bin/env bash
# Sign a Windows binary or MSI with signtool, from Git Bash on the runner.
#
# Usage: scripts/sign-windows.sh <file>
#
# Azure Trusted Signing is used when its inputs are set, otherwise a PFX with
# signtool. With neither configured the file stays unsigned with a notice,
# unless REQUIRE_CODE_SIGNING=true, which fails closed. Inputs come from the
# environment: AZURE_CLIENT_SECRET, TRUSTED_SIGNING_ENDPOINT/_ACCOUNT/_PROFILE,
# WINDOWS_SIGNING_PFX_BASE64, WINDOWS_SIGNING_PFX_PASSWORD.
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 <file>" >&2
  exit 2
fi
file="$1"
test -f "$file" || { echo "missing $file" >&2; exit 1; }

native_path() {
  if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s\n' "$1"; fi
}

ts=http://timestamp.acs.microsoft.com
winfile="$(native_path "$file")"
tmp="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"

if [ -n "${AZURE_CLIENT_SECRET:-}" ] && [ -n "${TRUSTED_SIGNING_ACCOUNT:-}" ]; then
  meta="$tmp/trusted-signing.json"
  printf '{"Endpoint":"%s","CodeSigningAccountName":"%s","CertificateProfileName":"%s"}\n' \
    "${TRUSTED_SIGNING_ENDPOINT:-}" "$TRUSTED_SIGNING_ACCOUNT" "${TRUSTED_SIGNING_PROFILE:-}" > "$meta"
  MSYS_NO_PATHCONV=1 signtool sign /v /fd SHA256 /tr "$ts" /td SHA256 \
    /dlib Azure.CodeSigning.Dlib.dll /dmdf "$(native_path "$meta")" "$winfile"
  rm -f "$meta"
elif [ -n "${WINDOWS_SIGNING_PFX_BASE64:-}" ]; then
  pfx="$tmp/signing.pfx"
  trap 'rm -f "$pfx"' EXIT
  printf '%s' "$WINDOWS_SIGNING_PFX_BASE64" | base64 -d > "$pfx"
  MSYS_NO_PATHCONV=1 signtool sign /fd SHA256 /tr "$ts" /td SHA256 \
    /f "$(native_path "$pfx")" /p "${WINDOWS_SIGNING_PFX_PASSWORD:-}" "$winfile"
elif [ "${REQUIRE_CODE_SIGNING:-}" = true ]; then
  echo "::error::REQUIRE_CODE_SIGNING=true but no Windows signing secrets are configured" >&2
  exit 1
else
  echo "::notice::No Windows signing secrets configured; $file is unsigned."
  exit 0
fi

MSYS_NO_PATHCONV=1 signtool verify /pa "$winfile"
