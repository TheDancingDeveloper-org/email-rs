#!/usr/bin/env bash
# Build the Windows MSI for email-desktop-fluent with WiX v5.
#
# Usage: scripts/package-windows-msi.sh <tag> <staging-dir> <out-dir>
#
# <staging-dir> holds email-desktop-fluent.exe and static/. Output:
# <out-dir>/email-desktop-fluent-<tag>-windows-x86_64.msi
# Needs `wix` on PATH (scripts/install-wix.sh). WIX_EXT_DIR, when set, is the
# directory holding WixToolset.UI.wixext.dll.
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <tag> <staging-dir> <out-dir>" >&2
  exit 2
fi
tag="$1"
staging="$2"
out="$3"

# MSI ProductVersion is numeric x.y.z (0..255.0..255.0..65535).
version="${tag#v}"
version="${version%%[-+]*}"
if ! [[ "$version" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]]; then
  echo "tag '$tag' does not map to an MSI x.y.z version" >&2
  exit 1
fi
if [ "${BASH_REMATCH[1]}" -gt 255 ] || [ "${BASH_REMATCH[2]}" -gt 255 ] || [ "${BASH_REMATCH[3]}" -gt 65535 ]; then
  echo "version $version is out of MSI range (255.255.65535)" >&2
  exit 1
fi

# BUILD_NUMBER (the CI run number) becomes the 4th field, so every CI build of
# the same tag is distinguishable. The installer ignores it when deciding on
# an upgrade; installer.wxs sets AllowSameVersionUpgrades for that.
if [ -n "${BUILD_NUMBER:-}" ]; then
  if ! [[ "$BUILD_NUMBER" =~ ^[0-9]+$ ]] || [ "$BUILD_NUMBER" -gt 65535 ]; then
    echo "BUILD_NUMBER '$BUILD_NUMBER' must be an integer 0..65535" >&2
    exit 1
  fi
  version="$version.$BUILD_NUMBER"
fi

test -f "$staging/email-desktop-fluent.exe" || { echo "missing $staging/email-desktop-fluent.exe" >&2; exit 1; }
test -d "$staging/static" || { echo "missing $staging/static" >&2; exit 1; }

src="$(cd "$(dirname "$0")/.." && pwd)/.woodpecker/windows"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp "$src/installer.wxs" "$src/license.rtf" "$work/"
cp -R "$staging" "$work/staging"

if [ -n "${WIX_EXT_DIR:-}" ]; then
  ext_src="$WIX_EXT_DIR"
  if command -v cygpath >/dev/null 2>&1; then ext_src="$(cygpath -u "$WIX_EXT_DIR")"; fi
  mkdir -p "$work/ext"
  cp "$ext_src/WixToolset.UI.wixext.dll" "$work/ext/"
  ext=ext/WixToolset.UI.wixext.dll
else
  ext=WixToolset.UI.wixext
fi

# Relative paths only: Git Bash must not hand POSIX paths to native wix.exe.
(
  cd "$work"
  wix build installer.wxs -arch x64 -ext "$ext" \
    -d "AppVersion=$version" -d "StagingDir=staging" -o email-rs.msi
)

cp "$work/email-rs.msi" "$out/email-desktop-fluent-$tag-windows-x86_64.msi"
echo "built $out/email-desktop-fluent-$tag-windows-x86_64.msi"
