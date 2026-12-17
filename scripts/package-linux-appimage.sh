#!/usr/bin/env bash
# Stage an AppDir for email-desktop-fluent and, when appimagetool is present
# (or APPIMAGETOOL points at it), turn it into an AppImage. The tool is never
# installed system-wide: CI downloads a pinned, checksummed copy into
# $RUNNER_TEMP and passes it in. Without it, a reproducible AppDir tarball is
# produced instead so the job still has a portable artifact.
#
# Usage: scripts/package-linux-appimage.sh <binary> <version> <out-dir> [arch]
set -euo pipefail

usage() {
  echo "usage: $0 <binary> <version> <out-dir> [arch]" >&2
  exit 2
}

[ "$#" -ge 3 ] || usage
binary="$1"
version="${2#v}"
out_dir="$3"
arch="${4:-x86_64}"

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
assets="${script_dir}/../packaging/linux"

[ -x "$binary" ] || { echo "binary not found or not executable: $binary" >&2; exit 1; }
case "$version" in
  [0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "version must look like X.Y.Z[-pre]: $version" >&2; exit 1 ;;
esac

work="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/email-rs-appimage.XXXXXX")"
trap 'rm -rf "$work"' EXIT
appdir="$work/email-desktop-fluent.AppDir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications" "$appdir/usr/share/icons/hicolor/scalable/apps"

install -m 0755 "$binary" "$appdir/usr/bin/email-desktop-fluent"
install -m 0644 "$assets/email-desktop-fluent.desktop" "$appdir/usr/share/applications/email-desktop-fluent.desktop"
install -m 0644 "$assets/email-desktop-fluent.svg" "$appdir/usr/share/icons/hicolor/scalable/apps/email-desktop-fluent.svg"
# appimagetool wants the desktop entry and icon at the AppDir root.
cp "$assets/email-desktop-fluent.desktop" "$appdir/email-desktop-fluent.desktop"
cp "$assets/email-desktop-fluent.svg" "$appdir/email-desktop-fluent.svg"
ln -s email-desktop-fluent.svg "$appdir/.DirIcon"
cat > "$appdir/AppRun" << 'EOF'
#!/bin/sh
here="$(dirname "$(readlink -f "$0")")"
exec "$here/usr/bin/email-desktop-fluent" "$@"
EOF
chmod 0755 "$appdir/AppRun"

mkdir -p "$out_dir"
out_abs="$(cd "$out_dir" && pwd)"
tool="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
if [ -n "$tool" ] && [ -x "$tool" ]; then
  image="$out_abs/email-desktop-fluent-${version}-${arch}.AppImage"
  # --appimage-extract-and-run: no FUSE needed on the runner.
  ARCH="$arch" VERSION="$version" "$tool" --appimage-extract-and-run --no-appstream "$appdir" "$image"
  chmod 0755 "$image"
  echo "$image"
else
  echo "::notice::appimagetool not available; producing an AppDir tarball instead" >&2
  tarball="$out_abs/email-desktop-fluent-${version}-${arch}.AppDir.tar.gz"
  tar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@"${SOURCE_DATE_EPOCH:-0}" \
    -C "$work" -cf - email-desktop-fluent.AppDir | gzip -9n > "$tarball"
  echo "$tarball"
fi
