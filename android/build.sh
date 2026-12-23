#!/bin/sh
# SPDX-License-Identifier: LicenseRef-MOL-1.0
#
# Builds the app of StarSync with the tools of the Android SDK alone: no
# Gradle and no library ends up in the package.
#
#   android/build.sh OUT
#
# ANDROID_SDK_ROOT names the SDK (build-tools 35.0.0, platform android-35).
# STARSYNC_KEYSTORE and STARSYNC_KEYSTORE_PASS name the key the package is
# signed with; without them a key for trying out is made next to OUT, and a
# package signed with it cannot replace a released one.
set -eu
out=$(mkdir -p "$1" && cd "$1" && pwd)
cd "$(dirname "$0")"
sdk=${ANDROID_SDK_ROOT:?ANDROID_SDK_ROOT is not set}
bt=$sdk/build-tools/35.0.0
platform=$sdk/platforms/android-35/android.jar
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' ../Cargo.toml)
code=$(echo "$version" | awk -F. '{ print $1 * 10000 + $2 * 100 + $3 }')
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

sed "s/@VERSION_CODE@/$code/; s/@VERSION@/$version/" AndroidManifest.xml >"$work/AndroidManifest.xml"
"$bt/aapt2" compile --dir res -o "$work/res.zip"
"$bt/aapt2" link -o "$work/base.apk" -I "$platform" --manifest "$work/AndroidManifest.xml" --java "$work/gen" "$work/res.zip"
mkdir "$work/classes"
find src "$work/gen" -name '*.java' >"$work/sources"
javac -nowarn -Xlint:-options -source 11 -target 11 -classpath "$platform" -d "$work/classes" @"$work/sources"
find "$work/classes" -name '*.class' >"$work/class-list"
"$bt/d8" --release --min-api 29 --lib "$platform" --output "$work" @"$work/class-list"
(cd "$work" && jar uf base.apk classes.dex)
"$bt/zipalign" -f 4 "$work/base.apk" "$work/aligned.apk"

ks=${STARSYNC_KEYSTORE:-}
pass=${STARSYNC_KEYSTORE_PASS:-}
if [ -z "$ks" ]; then
	ks=$out/try-out.jks
	pass=starsync
	[ -f "$ks" ] || keytool -genkeypair -keystore "$ks" -storepass "$pass" -alias starsync -keyalg EC -groupname secp256r1 \
		-validity 3650 -dname "CN=StarSync try-out" >/dev/null 2>&1
fi
apk=$out/starsync_$version.apk
"$bt/apksigner" sign --ks "$ks" --ks-pass "pass:$pass" --ks-key-alias starsync --out "$apk" "$work/aligned.apk"
rm -f "$apk.idsig"
"$bt/apksigner" verify "$apk"
echo "$apk"
