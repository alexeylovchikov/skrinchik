#!/bin/sh
# Packs a built skrinchik.exe into the two Windows 64-bit downloads:
#   dist/skrinchik-<version>-windows-x64.msi   (installer)
#   dist/skrinchik-<version>-windows-x64.zip   (the program without installing)
# Both carry LICENSE.txt and THIRD-PARTY-NOTICES.md next to the program.
#
#   sh packaging/build-windows.sh path/to/skrinchik.exe
#
# The program itself is compiled on Windows (`cargo build --release`; the Release workflow
# does it on a Windows runner): this script only packs it and runs on Linux. It needs wixl
# and msibuild (msitools) and zip; without them it runs itself in a container (podman or
# docker) made from packaging/windows/Containerfile.
set -e
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
name="skrinchik-$version-windows-x64"
stage=target/windows-package

# --staged: the files to pack are already in $stage (the call from outside the container).
if [ "$1" != "--staged" ]; then
  exe="$1"
  if [ ! -f "$exe" ]; then
    echo "usage: sh packaging/build-windows.sh path/to/skrinchik.exe" >&2
    exit 2
  fi
  rm -rf "$stage"
  mkdir -p "$stage"
  cp -f "$exe" "$stage/skrinchik.exe"
  cp -f LICENSE "$stage/LICENSE.txt"
  cp -f THIRD-PARTY-NOTICES.md "$stage/THIRD-PARTY-NOTICES.md"
  cp -f packaging/windows/skrinchik.wxs packaging/windows/skrinchik.ico "$stage/"
  if ! command -v wixl >/dev/null || ! command -v msibuild >/dev/null || ! command -v zip >/dev/null; then
    engine=$(command -v podman || command -v docker)
    "$engine" build -q -t skrinchik-win-pack packaging/windows
    exec "$engine" run --rm -v "$PWD:/src:z" -w /src skrinchik-win-pack sh packaging/build-windows.sh --staged
  fi
fi

mkdir -p dist
rm -f "dist/$name.msi" "dist/$name.zip"
( cd "$stage" && wixl --arch x64 -D VERSION="$version" -D EXE=skrinchik.exe -o "$OLDPWD/dist/$name.msi" skrinchik.wxs )
# wixl leaves the Version of skrinchik.exe empty, and Windows then takes it for a file without
# a version when updating; give it the one build.rs puts into the program (x.y.z.0), so a
# newer program replaces the older one by the usual rules.
msibuild "dist/$name.msi" -q "UPDATE \`File\` SET \`Version\` = '$version.0' WHERE \`File\` = 'SkrinchikExe'"
( cd "$stage" && zip -q -j "$OLDPWD/dist/$name.zip" skrinchik.exe LICENSE.txt THIRD-PARTY-NOTICES.md )
ls -l dist
