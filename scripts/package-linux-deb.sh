#!/usr/bin/env bash
# Build a Debian package for email-desktop-fluent without dpkg-deb or apt.
# A .deb is an `ar` archive of debian-binary, control.tar.gz and data.tar.gz,
# so binutils `ar`, GNU tar and gzip are all it needs; nothing on the runner
# is installed or changed.
#
# Usage: scripts/package-linux-deb.sh <binary> <version> <out-dir> [arch]
#   <version> may carry a leading "v" (the tag); it is stripped.
set -euo pipefail

usage() {
  echo "usage: $0 <binary> <version> <out-dir> [arch]" >&2
  exit 2
}

[ "$#" -ge 3 ] || usage
binary="$1"
version="${2#v}"
out_dir="$3"
arch="${4:-amd64}"

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
assets="${script_dir}/../packaging/linux"

[ -x "$binary" ] || { echo "binary not found or not executable: $binary" >&2; exit 1; }
case "$version" in
  [0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "version must look like X.Y.Z[-pre]: $version" >&2; exit 1 ;;
esac
for tool in ar tar gzip; do
  command -v "$tool" > /dev/null || { echo "missing tool: $tool" >&2; exit 1; }
done

work="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/email-rs-deb.XXXXXX")"
trap 'rm -rf "$work"' EXIT
root="$work/root"
ctrl="$work/control"
mkdir -p "$root/usr/bin" "$root/usr/share/applications" \
  "$root/usr/share/icons/hicolor/scalable/apps" "$root/usr/share/doc/email-desktop-fluent" "$ctrl"

install -m 0755 "$binary" "$root/usr/bin/email-desktop-fluent"
install -m 0644 "$assets/email-desktop-fluent.desktop" "$root/usr/share/applications/email-desktop-fluent.desktop"
install -m 0644 "$assets/email-desktop-fluent.svg" "$root/usr/share/icons/hicolor/scalable/apps/email-desktop-fluent.svg"
install -m 0644 "${script_dir}/../LICENSE" "$root/usr/share/doc/email-desktop-fluent/copyright"

installed_kb="$(du -sk "$root" | cut -f1)"
cat > "$ctrl/control" << EOF
Package: email-desktop-fluent
Version: ${version}
Architecture: ${arch}
Maintainer: email-rs maintainers <noreply@users.noreply.github.com>
Installed-Size: ${installed_kb}
Depends: libc6, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libfontconfig1, libfreetype6, libvulkan1 | mesa-vulkan-drivers
Section: mail
Priority: optional
Homepage: https://github.com/TheDancingDeveloper-org/email-rs
Description: Native Fluent desktop client for email-rs
 Fluent-style desktop mail and calendar client with an embedded email-rs server.
EOF
(cd "$root" && find . -type f ! -path ./DEBIAN -printf '%P\n' | LC_ALL=C sort | xargs md5sum) > "$ctrl/md5sums"

tar_opts=(--owner=0 --group=0 --numeric-owner --sort=name --mtime=@"${SOURCE_DATE_EPOCH:-0}")
tar "${tar_opts[@]}" -C "$ctrl" -cf - ./control ./md5sums | gzip -9n > "$work/control.tar.gz"
tar "${tar_opts[@]}" -C "$root" -cf - . | gzip -9n > "$work/data.tar.gz"
printf '2.0\n' > "$work/debian-binary"

mkdir -p "$out_dir"
deb="$(cd "$out_dir" && pwd)/email-desktop-fluent_${version}_${arch}.deb"
rm -f "$deb"
(cd "$work" && ar rcD "$deb" debian-binary control.tar.gz data.tar.gz)

# Self-check: member order and contents.
members="$(ar t "$deb" | tr '\n' ' ')"
[ "$members" = "debian-binary control.tar.gz data.tar.gz " ] || { echo "bad ar members: $members" >&2; exit 1; }
echo "$deb"
