#!/bin/sh
# Looks at a built .dmg: it opens, the program is for Apple silicon and Intel, the signature
# holds, the version is the one of Cargo.toml, the program asks for no newer macOS than
# Info.plist says and for no library that is not part of macOS, and it starts and draws its
# window (the Intel half too, where Rosetta is installed).
#   sh packaging/check-macos.sh <file.dmg>
set -e
cd "$(dirname "$0")/.."

die() {
  echo "check: $*" >&2
  exit 1
}

dmg="$1"
[ -f "$dmg" ] || die "there is no file \"$dmg\""
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
work=$(mktemp -d)
mkdir "$work/dmg" "$work/home" "$work/data" "$work/config"
# The .dmg is let go first: its folder must be empty before the temporary one is removed.
trap 'hdiutil detach -quiet "$work/dmg" 2>/dev/null || hdiutil detach -quiet -force "$work/dmg" 2>/dev/null; rmdir "$work/dmg" && rm -rf "${work:?}"' EXIT
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/dmg" "$dmg"
app="$work/dmg/Skrinchik.app"
exe="$app/Contents/MacOS/skrinchik"

codesign --verify --deep --strict "$app"
plutil -lint -s "$app/Contents/Info.plist"
inside=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
[ "$inside" = "$version" ] || die "the application says $inside, Cargo.toml says $version"
sips -g pixelWidth "$app/Contents/Resources/Skrinchik.icns" >/dev/null
oldest=$(plutil -extract LSMinimumSystemVersion raw "$app/Contents/Info.plist")
for arch in arm64 x86_64; do
  lipo "$exe" -verify_arch "$arch" || die "no $arch in the program"
  vtool -arch "$arch" -show-build "$exe" > "$work/build.txt"
  grep -q "minos $oldest\$" "$work/build.txt" || die "the $arch program is not built for macOS $oldest"
  otool -arch "$arch" -L "$exe" | tail -n +2 > "$work/libraries.txt"
  if grep -vE '^[[:space:]]+(/System/Library/|/usr/lib/)' "$work/libraries.txt"; then
    die "the $arch program needs a library that is not part of macOS"
  fi
done

# The program from the .dmg started for a picture of its own window, with folders of its own,
# so the settings and the history of this computer are neither read nor changed.
start() { # <arm64 or x86_64>
  picture="$work/$1.png"
  HOME="$work/home" SKRINCHIK_DATA_DIR="$work/data" SKRINCHIK_CONFIG_DIR="$work/config" \
    SKRINCHIK_LANG=en SKRINCHIK_STATE=welcome arch "-$1" "$exe" --screenshot "$picture" &
  pid=$!
  n=0
  while kill -0 "$pid" 2>/dev/null; do
    n=$((n + 1))
    if [ "$n" -gt 90 ]; then
      kill "$pid" 2>/dev/null || true
      die "the $1 program did not end by itself"
    fi
    sleep 1
  done
  wait "$pid" || die "the $1 program ended with an error"
  [ -s "$picture" ] || die "the $1 program drew no window"
  echo "The $1 program starts and draws its window."
}
ran=""
for arch in arm64 x86_64; do
  if arch "-$arch" /usr/bin/true 2>/dev/null; then
    start "$arch"
    ran=yes
  else
    echo "The $arch program was not started: this Mac cannot run it."
  fi
done
[ -n "$ran" ] || die "the program could not be started at all"
echo "$dmg is fine: version $version, Apple silicon and Intel, macOS $oldest and newer."
