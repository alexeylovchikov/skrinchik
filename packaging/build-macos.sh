#!/bin/sh
# Builds the macOS application: dist/skrinchik-<version>-macos-universal.dmg
# One program for both kinds of Mac (Apple silicon and Intel), macOS 12.3 and newer.
#   sh packaging/build-macos.sh           the .dmg
#   sh packaging/build-macos.sh --ready   only looks whether the tools are there
# Runs on a Mac only (Xcode command line tools, CMake and rustup with both targets). It
# downloads no tools: it says which one is missing.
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
# A Rust of its own for these builds, where the one of the system (Homebrew) has no Intel part:
# rustup installed with RUSTUP_HOME and CARGO_HOME in one of these folders.
if ! command -v rustup >/dev/null 2>&1; then
  for own in "$SKRINCHIK_RUST" "$HOME/.cache/skrinchik-rust" "$HOME/.cache/refbraid-rust"; do
    if [ -n "$own" ] && [ -x "$own/cargo/bin/rustup" ]; then
      export RUSTUP_HOME="$own/rustup" PATH="$own/cargo/bin:$PATH"
      break
    fi
  done
fi
command -v rustup >/dev/null 2>&1 || { echo "rustup is needed to build for Apple silicon and Intel: https://rustup.rs" >&2; exit 1; }
command -v cmake >/dev/null 2>&1 || { echo "CMake is needed to build Tesseract (brew install cmake)" >&2; exit 1; }
targets=$(rustup target list --installed)
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  echo "$targets" | grep -qx "$target" || { echo "Rust has no $target yet: rustup target add $target" >&2; exit 1; }
done
[ "$1" != "--ready" ] || exit 0
# The oldest macOS the program starts on: the first one with ScreenCaptureKit, which the
# library that takes the screenshots is linked with.
export MACOSX_DEPLOYMENT_TARGET=12.3
out="${CARGO_TARGET_DIR:-$PWD/target}"
# The home folder of whoever builds stays out of the program. Tesseract writes the paths of its
# sources into itself, so it is compiled apart from the one for everyday builds, which has them.
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$HOME=/build"
export CFLAGS="${CFLAGS:+$CFLAGS }-ffile-prefix-map=$HOME=/build"
export CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }-ffile-prefix-map=$HOME=/build"
export TESSERACT_RS_CACHE_DIR="$out/macos-tesseract"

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
