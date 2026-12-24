#!/usr/bin/env bash
# Install pinned WiX 5.0.2 and the UI extension into <dest-dir>.
#
# Usage: scripts/install-wix.sh <dest-dir>
#
# Packages come from the nuget.org flat container, are checked against pinned
# SHA-512 digests and `dotnet nuget verify --all`, and are installed under
# <dest-dir> only. The global NuGet and WiX caches are never touched.
# When GITHUB_PATH / GITHUB_ENV are set, <dest-dir>/tool is appended to PATH
# and WIX_EXT_DIR=<dest-dir>/ext is exported for later steps.
set -euo pipefail

WIX_VERSION=5.0.2
WIX_SHA512=cfe7eed5d79371a57e4d10a8e3ee87ac9e3c49d9e3fb27908e3312b53237196ecdc4510f6a49d809dc6b7f4a84be0757ae361d8cb9e464a0ac352a934cea3638
WIXEXT_SHA512=5da662e69dfa6e9bdece714bef201a55085fd7dfd660c31b90aa35a9223574396617b7efcc7ff6e5d953a44bd10ba9503ba0e43ae746fed35cf516575e83c9f8
FLAT_BASE=https://api.nuget.org/v3-flatcontainer

if [ "$#" -ne 1 ] || [ -z "$1" ]; then
  echo "usage: $0 <dest-dir>" >&2
  exit 2
fi

mkdir -p "$1"
dest="$(cd "$1" && pwd)"
verified="$dest/verified"
tool="$dest/tool"
ext="$dest/ext"
mkdir -p "$verified" "$tool" "$ext" "$dest/nuget-packages" "$dest/dotnet-home" "$dest/http-cache"

native_path() {
  if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s\n' "$1"; fi
}

# Keep every cache under <dest-dir>; native dotnet.exe needs Windows paths.
NUGET_PACKAGES="$(native_path "$dest/nuget-packages")"
DOTNET_CLI_HOME="$(native_path "$dest/dotnet-home")"
NUGET_HTTP_CACHE_PATH="$(native_path "$dest/http-cache")"
export NUGET_PACKAGES DOTNET_CLI_HOME NUGET_HTTP_CACHE_PATH
export DOTNET_NOLOGO=1
export DOTNET_SKIP_FIRST_TIME_EXPERIENCE=1
export DOTNET_CLI_TELEMETRY_OPTOUT=1

fetch_verified() {
  local id="$1" sha512="$2" file actual
  file="$verified/$id.$WIX_VERSION.nupkg"
  curl -fsSL --proto '=https' --retry 3 -o "$file" \
    "$FLAT_BASE/$id/$WIX_VERSION/$id.$WIX_VERSION.nupkg"
  actual="$(sha512sum "$file" | cut -d' ' -f1)"
  if [ "$actual" != "$sha512" ]; then
    echo "SHA-512 mismatch for $id $WIX_VERSION: got $actual" >&2
    exit 1
  fi
}

fetch_verified wix "$WIX_SHA512"
fetch_verified wixtoolset.ui.wixext "$WIXEXT_SHA512"

for pkg in "$verified"/*.nupkg; do
  dotnet nuget verify --all "$(native_path "$pkg")"
done

# Local-only feed: no nuget.org, no user-level config.
cat > "$dest/nuget.config" <<CFG
<?xml version="1.0" encoding="utf-8"?>
<configuration>
  <packageSources>
    <clear />
    <add key="verified" value="$(native_path "$verified")" />
  </packageSources>
</configuration>
CFG

dotnet tool install wix --version "$WIX_VERSION" \
  --tool-path "$(native_path "$tool")" \
  --configfile "$(native_path "$dest/nuget.config")"

# Unpack the UI extension DLL.
ext_pkg="$verified/wixtoolset.ui.wixext.$WIX_VERSION.nupkg"
member=wixext5/WixToolset.UI.wixext.dll
if command -v unzip >/dev/null 2>&1; then
  unzip -o -j "$ext_pkg" "$member" -d "$ext"
else
  # Windows' own tar reads zip files. Git Bash's GNU tar comes first on PATH and
  # does not; Git for Windows 2.56 also stopped shipping unzip.
  "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -xf "$(native_path "$ext_pkg")" -C "$(native_path "$ext")" "$member"
  mv "$ext/$member" "$ext/WixToolset.UI.wixext.dll"
  rmdir "$ext/wixext5"
fi
test -s "$ext/WixToolset.UI.wixext.dll"

if [ -n "${GITHUB_PATH:-}" ]; then
  native_path "$tool" >> "$GITHUB_PATH"
fi
if [ -n "${GITHUB_ENV:-}" ]; then
  echo "WIX_EXT_DIR=$(native_path "$ext")" >> "$GITHUB_ENV"
fi
echo "WiX $WIX_VERSION installed under $dest"
