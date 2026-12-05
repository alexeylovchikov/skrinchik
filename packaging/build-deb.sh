#!/bin/sh
# Builds the Debian / Ubuntu package: dist/skrinchik_<version>-<release>_amd64.deb
# The program is compiled on Ubuntu 22.04 (container, glibc 2.35), so the package installs on
# Ubuntu 22.04 and newer and on Debian 12 and newer. Needs podman or docker. The first build
# compiles the text recognition engine (Tesseract) from source and needs the network.
set -e
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
release=$(sed -n 's/^Release: *\([0-9]*\).*/\1/p' packaging/rpm/skrinchik.spec)

if [ -z "$SKRINCHIK_IN_CONTAINER" ]; then
  engine=$(command -v podman || command -v docker || true)
  if [ -z "$engine" ]; then
    echo "build-deb: podman or docker is needed" >&2
    exit 1
  fi
  "$engine" build -q -t skrinchik-deb-build packaging/deb
  mkdir -p dist target/cargo-registry-deb
  # The build of the program and of Tesseract for this system is kept under target/deb.
  "$engine" run --rm --security-opt label=disable \
    -v "$PWD:/src" \
    -v "$PWD/target/cargo-registry-deb:/root/.cargo/registry" \
    -w /src -e SKRINCHIK_IN_CONTAINER=1 -e CARGO_TARGET_DIR=/src/target/deb \
    -e TESSERACT_RS_CACHE_DIR=/src/target/deb/tesseract-rs \
    skrinchik-deb-build sh packaging/build-deb.sh
  ls -l dist/*.deb
  exit 0
fi

export PATH="$HOME/.cargo/bin:$PATH"
out="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --release --locked

root="$out/deb-stage"
rm -rf "$root"
install -Dm755 "$out/release/skrinchik" "$root/usr/bin/skrinchik"
install -Dm644 packaging/linux/skrinchik.desktop "$root/usr/share/applications/skrinchik.desktop"
install -Dm644 assets/icon/skrinchik-256.png "$root/usr/share/icons/hicolor/256x256/apps/skrinchik.png"
install -Dm644 assets/icon/skrinchik.svg "$root/usr/share/icons/hicolor/scalable/apps/skrinchik.svg"
# Where Debian keeps the licence of a package.
install -Dm644 LICENSE "$root/usr/share/doc/skrinchik/copyright"
install -Dm644 THIRD-PARTY-NOTICES.md "$root/usr/share/doc/skrinchik/THIRD-PARTY-NOTICES.md"

size=$(du -sk "$root/usr" | cut -f1)
mkdir -p "$root/DEBIAN"
sed -e "s/@VERSION@/$version-$release/" -e "s/@SIZE@/$size/" packaging/deb/control > "$root/DEBIAN/control"

mkdir -p dist
deb="dist/skrinchik_${version}-${release}_amd64.deb"
# xz, not the zstd Ubuntu uses by default: older Debian cannot unpack that.
dpkg-deb --root-owner-group -Zxz --build "$root" "$deb"
dpkg-deb --info "$deb"
