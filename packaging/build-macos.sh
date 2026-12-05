#!/bin/sh
# Builds the macOS application: dist/skrinchik-<version>-macos-universal.dmg
# One program for both kinds of Mac (Apple silicon and Intel), macOS 11 and newer.
# Runs on a Mac only (Xcode command line tools, CMake and rustup); the Release workflow has a
# job for it on a macOS runner, switched off for now.
# NOT TRIED YET: the program is neither used nor tested on macOS, and this script has never
# been run. Expect to mend it the first time.
# The application is signed "ad hoc" (no Apple developer certificate, not notarised): the first
# start has to be allowed in System Settings → Privacy & Security → Open Anyway.
set -e
cd "$(dirname "$0")/.."
if [ "$(uname -s)" != "Darwin" ]; then
  echo "The macOS application can only be built on a Mac (it needs lipo, codesign and hdiutil)." >&2
  exit 1
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
export PATH="$HOME/.cargo/bin:$PATH"
# The oldest macOS the program starts on (11 is the first one for Apple silicon).
export MACOSX_DEPLOYMENT_TARGET=11.0
out="${CARGO_TARGET_DIR:-$PWD/target}"

rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --target aarch64-apple-darwin
cargo build --release --locked --target x86_64-apple-darwin

stage="$out/macos"
app="$stage/Skrinchik.app"
rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist
lipo -create -output "$app/Contents/MacOS/skrinchik" \
  "$out/aarch64-apple-darwin/release/skrinchik" "$out/x86_64-apple-darwin/release/skrinchik"
chmod 755 "$app/Contents/MacOS/skrinchik"
sed -e "s/@VERSION@/$version/g" -e "s/@MACOS@/$MACOSX_DEPLOYMENT_TARGET/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"
# The icon in the sizes macOS asks for, from the 256-pixel picture of the window icon
# (so nothing larger than 256: Finder scales it up where it needs more).
icons="$out/macos-icons/Skrinchik.iconset"
rm -rf "$icons"
mkdir -p "$icons"
for size in 16 32 128 256; do
  sips -z "$size" "$size" assets/icon/skrinchik-256.png --out "$icons/icon_${size}x${size}.png" >/dev/null
done
sips -z 32 32 assets/icon/skrinchik-256.png --out "$icons/icon_16x16@2x.png" >/dev/null
sips -z 64 64 assets/icon/skrinchik-256.png --out "$icons/icon_32x32@2x.png" >/dev/null
sips -z 256 256 assets/icon/skrinchik-256.png --out "$icons/icon_128x128@2x.png" >/dev/null
iconutil -c icns -o "$app/Contents/Resources/Skrinchik.icns" "$icons"
cp -f LICENSE THIRD-PARTY-NOTICES.md "$app/Contents/Resources/"
# Without any signature macOS calls a program for Apple silicon damaged.
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

# The window a .dmg opens: the application and the folder to drag it into.
ln -s /Applications "$stage/Applications"
dmg="dist/skrinchik-$version-macos-universal.dmg"
rm -f "$dmg"
n=0
# hdiutil now and then answers "Resource busy" while the system still indexes the folder.
until hdiutil create -quiet -volname "Skrinchik $version" -srcfolder "$stage" -format UDZO -ov "$dmg"; do
  n=$((n + 1))
  [ "$n" -lt 4 ] || exit 1
  sleep 5
done
lipo -archs "$app/Contents/MacOS/skrinchik"
ls -l "$dmg"
