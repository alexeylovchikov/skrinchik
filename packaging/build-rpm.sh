#!/bin/sh
# Builds the RHEL package: dist/skrinchik-<version>-<release>.<el8|el9|el10>.x86_64.rpm
#   sh packaging/build-rpm.sh          RHEL 8 container (UBI 8): installs on RHEL 8, 9 and 10
#   sh packaging/build-rpm.sh --el9    RHEL 9 container (UBI 9): .el9 package for RHEL 9 (and 10)
#   sh packaging/build-rpm.sh --local  this computer (.el10 on RHEL 10)
# The container builds need podman or docker. Every build compiles the text recognition engine
# (Tesseract) from source the first time: CMake, make and a C++17 compiler, and the network.
set -e
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

el=el8
tag=skrinchik-rpm-build
if [ "$1" = "--el9" ]; then
  el=el9
  tag=skrinchik-rpm-build-el9
fi

if [ -z "$SKRINCHIK_IN_CONTAINER" ] && [ "$1" != "--local" ]; then
  engine=$(command -v podman || command -v docker || true)
  if [ -z "$engine" ]; then
    echo "build-rpm: podman or docker is needed for the $el package (--local builds on this computer)" >&2
    exit 1
  fi
  "$engine" build -q --build-arg BASE="registry.access.redhat.com/ubi${el#el}/ubi" -t "$tag" packaging/rpm
  mkdir -p dist "target/cargo-registry-$el"
  # Each system keeps its own build of the program and of Tesseract (which would otherwise go
  # to the home folder inside the container and be compiled again every time).
  "$engine" run --rm --security-opt label=disable \
    -v "$PWD:/src" \
    -v "$PWD/target/cargo-registry-$el:/root/.cargo/registry" \
    -w /src -e SKRINCHIK_IN_CONTAINER=1 -e CARGO_TARGET_DIR="/src/target/$el" \
    -e TESSERACT_RS_CACHE_DIR="/src/target/$el/tesseract-rs" \
    "$tag" sh packaging/build-rpm.sh
  ls -l dist/*.rpm
  exit 0
fi

export PATH="$HOME/.cargo/bin:$PATH"
# RHEL 8: its own compiler is too old for Tesseract, the newer one is installed beside it.
if [ -d /opt/rh/gcc-toolset-14/root/usr/bin ]; then
  export PATH="/opt/rh/gcc-toolset-14/root/usr/bin:$PATH"
fi
out="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --release --locked
stage="$out/rpm-stage"
rm -rf "$stage"
mkdir -p "$stage" dist
cp -f "$out/release/skrinchik" "$stage/"
cp -f packaging/linux/skrinchik.desktop assets/icon/skrinchik-256.png assets/icon/skrinchik.svg "$stage/"
cp -f LICENSE THIRD-PARTY-NOTICES.md "$stage/"
top="$out/rpmbuild"
rpmbuild -bb packaging/rpm/skrinchik.spec \
  --define "_topdir $top" \
  --define "app_version $version" \
  --define "src $stage"
cp -f "$(ls -t "$top"/RPMS/x86_64/skrinchik-"$version"-*.rpm | head -n 1)" dist/
