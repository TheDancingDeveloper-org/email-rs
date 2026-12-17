#!/usr/bin/env bash
# Write update-manifest.json (schema 1) and its update-manifest.json.sha256
# sidecar for the desktop assets in <asset-dir>. The in-app update check
# (crates/email-desktop-fluent/src/update_check.rs) reads this format; see
# docs/packaging-and-updates.md. release.yml signs the manifest with cosign
# afterwards, producing update-manifest.json.sigstore.json.
#
# Usage: scripts/generate-update-manifest.sh <asset-dir> <tag> <repo>
#   e.g. scripts/generate-update-manifest.sh release-artifacts v0.9.0 owner/email-rs
set -euo pipefail

[ "$#" -eq 3 ] || { echo "usage: $0 <asset-dir> <tag> <owner/repo>" >&2; exit 2; }
dir="$1"
tag="$2"
repo="$3"
version="${tag#v}"

case "$tag" in
  v[0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "tag must look like vX.Y.Z[-pre]: $tag" >&2; exit 1 ;;
esac
case "$repo" in
  */*) ;;
  *) echo "repo must be owner/name: $repo" >&2; exit 1 ;;
esac
[ -d "$dir" ] || { echo "no such directory: $dir" >&2; exit 1; }

base="https://github.com/${repo}/releases/download/${tag}"
manifest="$dir/update-manifest.json"
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT

count=0
{
  printf '{\n  "schema": 1,\n  "version": "%s",\n  "tag": "%s",\n' "$version" "$tag"
  printf '  "release_url": "https://github.com/%s/releases/tag/%s",\n' "$repo" "$tag"
  printf '  "signature_bundle": "update-manifest.json.sigstore.json",\n  "assets": ['
  sep=''
  while IFS= read -r -d '' asset; do
    name="$(basename "$asset")"
    case "$name" in
      *[!A-Za-z0-9._+-]*) echo "refusing asset name with unsafe characters: $name" >&2; exit 1 ;;
    esac
    sum="$(sha256sum -- "$asset" | cut -d' ' -f1)"
    printf '%s\n    {"name": "%s", "url": "%s/%s", "sha256": "%s"}' "$sep" "$name" "$base" "$name" "$sum"
    sep=','
    count=$((count + 1))
  done < <(find "$dir" -maxdepth 1 -type f \( -name 'email-desktop-fluent*.deb' -o -name 'email-desktop-fluent*.AppImage' \
    -o -name 'email-desktop-fluent*.AppDir.tar.gz' -o -name 'email-desktop-fluent-*.tar.gz' -o -name 'email-desktop-fluent-*.zip' \
    -o -name 'email-rs-*-installer.msi' \) -print0 | LC_ALL=C sort -z)
  printf '\n  ]\n}\n'
} > "$tmp"

[ "$count" -gt 0 ] || { echo "no desktop assets found in $dir" >&2; exit 1; }
mv "$tmp" "$manifest"
(cd "$dir" && sha256sum update-manifest.json > update-manifest.json.sha256)
echo "$manifest ($count assets)"
