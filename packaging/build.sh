#!/bin/sh
# SPDX-License-Identifier: LicenseRef-MOL-1.0
#
# Builds starsync_<version>_<arch>.deb from the release programs and the
# app.
#
#   cargo build --release && android/build.sh OUT && packaging/build.sh OUT
#
# OUT holds starsync_<version>.apk (from android/build.sh) and gets the
# package.
set -eu
out=$(mkdir -p "$1" && cd "$1" && pwd)
cd "$(dirname "$0")/.."
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
arch=$(dpkg --print-architecture)
apk=$out/starsync_$version.apk
[ -f "$apk" ] || { echo "packaging: $apk is missing, run android/build.sh first" >&2; exit 1; }
[ -f THIRD-PARTY-LICENSES ] || { echo "packaging: THIRD-PARTY-LICENSES is missing (cargo about generate about.hbs)" >&2; exit 1; }
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
chmod 755 "$stage"
doc=$stage/usr/share/doc/starsync
for bin in starsync starsyncd starsyncctl; do
	install -Dm755 "target/release/$bin" "$stage/usr/bin/$bin"
	install -Dm644 "packaging/man/$bin.1" "$stage/usr/share/man/man1/$bin.1"
	gzip -9n "$stage/usr/share/man/man1/$bin.1"
done
install -Dm644 "$apk" "$stage/usr/share/starsync/starsync.apk"
# Started with the session through XDG autostart, which Orbit runs; a
# systemd unit for graphical-session.target would never start there.
install -Dm644 packaging/pinkstaros-starsync-service.desktop "$stage/etc/xdg/autostart/pinkstaros-starsync-service.desktop"
install -Dm644 packaging/pinkstaros-starsync.desktop "$stage/usr/share/applications/pinkstaros-starsync.desktop"
install -Dm644 packaging/pinkstaros-starsync.svg "$stage/usr/share/icons/hicolor/scalable/apps/pinkstaros-starsync.svg"
install -Dm644 README.md "$doc/README.md"
install -Dm644 THIRD-PARTY-LICENSES "$doc/THIRD-PARTY-LICENSES"
gzip -9n "$doc/THIRD-PARTY-LICENSES"
cat >"$doc/copyright" <<COPYRIGHT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: StarSync
Source: https://github.com/MadeByMoritz/StarSync

Files: *
Copyright: 2026 Moritz Eckhard Nickel
License: MOL-1.0
 Moritz Open License 1.0. The full text is in
 https://github.com/MadeByMoritz/MOL and in the file LICENSE of the source.
Comment: The programs contain libraries under their own licences; these
 and their notices are in THIRD-PARTY-LICENSES.gz next to this file. The
 app in /usr/share/starsync/starsync.apk contains no code of others.
COPYRIGHT
date=$(date -R -u -d "@${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}")
printf 'starsync (%s) stable; urgency=medium\n\n  * Release %s, see https://github.com/MadeByMoritz/StarSync/releases\n\n -- MadeByMoritz <MadeByMoritz@users.noreply.github.com>  %s\n' \
	"$version" "$version" "$date" | gzip -9n >"$doc/changelog.gz"
mkdir "$stage/DEBIAN"
echo /etc/xdg/autostart/pinkstaros-starsync-service.desktop >"$stage/DEBIAN/conffiles"
size=$(du -sk --exclude=DEBIAN "$stage" | cut -f1)
cat >"$stage/DEBIAN/control" <<CONTROL
Package: starsync
Version: $version
Architecture: $arch
Maintainer: MadeByMoritz <MadeByMoritz@users.noreply.github.com>
Section: utils
Priority: optional
Installed-Size: $size
Depends: libc6 (>= 2.41), libgcc-s1, libxkbcommon0, adb, ffmpeg, pipewire-bin
Recommends: android-sdk-platform-tools-common, xdg-utils
Homepage: https://github.com/MadeByMoritz/StarSync
Description: Android phones on the PinkStarOS desktop
 StarSync connects an Android phone over USB: its notifications appear on
 the desktop, the clipboard is shared, files and links go both ways, the
 phone can be made to ring, and its screen can be shown and used in a
 window, with sound.
 .
 The phone needs USB debugging switched on. The app that belongs to
 StarSync comes with this package and is put on the phone from the
 desktop; showing the screen works without it.
CONTROL
find "$stage" -exec touch -h -d "$date" {} +
dpkg-deb --root-owner-group -Zxz --build "$stage" "$out/starsync_${version}_${arch}.deb" >/dev/null
echo "$out/starsync_${version}_${arch}.deb"
