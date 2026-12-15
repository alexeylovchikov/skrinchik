#!/bin/sh
# Builds dist/skrinchik-<version>-x86_64.flatpak: a Flatpak bundle on the freedesktop runtime
# from Flathub, installed with `flatpak install --user ./<file>`.
#   sh packaging/build-flatpak.sh                  the bundle
#   sh packaging/build-flatpak.sh --sources-only   only packaging/flatpak/cargo-sources.json
#   sh packaging/build-flatpak.sh --check          installs the built bundle and looks inside
#
# The crates are written into packaging/flatpak/cargo-sources.json from Cargo.lock by
# flatpak-cargo-generator (fetched once at a fixed commit, with Python's aiohttp and tomlkit in
# a virtual environment under target/tools), so that the build itself downloads nothing.
# flatpak-builder is used where it is installed; otherwise the build runs in Flathub's own
# build image with podman or docker (privileged, because flatpak-builder starts sandboxes of
# its own). Needs the network: the runtime, the SDK and the Rust extension come from Flathub.
set -e
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
id=io.github.alexeylovchikov.Skrinchik
manifest=packaging/flatpak/$id.yml
sources=packaging/flatpak/cargo-sources.json
bundle=dist/skrinchik-$version-x86_64.flatpak
flathub=https://dl.flathub.org/repo/flathub.flatpakrepo
image=ghcr.io/flathub-infra/flatpak-github-actions:freedesktop-26.08
# flatpak/flatpak-builder-tools, the commit flatpak-cargo-generator.py is taken from
generator_commit=9d86d336a39b9af38b86f114b6ce5820fe260f91
work=target/flatpak

cargo_sources() {
  if [ -f "$sources" ] && [ "$sources" -nt Cargo.lock ]; then
    return
  fi
  tools=target/tools/flatpak-cargo-generator
  mkdir -p "$tools"
  if [ ! -f "$tools/flatpak-cargo-generator.py" ]; then
    curl -sSfL -o "$tools/flatpak-cargo-generator.py" \
      "https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$generator_commit/cargo/flatpak-cargo-generator.py"
  fi
  if [ ! -x "$tools/venv/bin/python" ]; then
    python3 -m venv "$tools/venv"
    "$tools/venv/bin/pip" install -q aiohttp tomlkit
  fi
  "$tools/venv/bin/python" "$tools/flatpak-cargo-generator.py" Cargo.lock -o "$sources"
  echo "build-flatpak: wrote $sources"
}

# Runs this script with the same arguments in Flathub's build image.
in_container() {
  engine=$(command -v podman || command -v docker || true)
  if [ -z "$engine" ]; then
    echo "build-flatpak: flatpak-builder, or podman or docker, is needed" >&2
    exit 1
  fi
  mkdir -p dist "$work/flatpak-home"
  # The runtime and the SDK the image downloads are kept under target/ for the next build.
  "$engine" run --rm --privileged --security-opt label=disable \
    -v "$PWD:/src" -v "$PWD/$work/flatpak-home:/root/.local/share/flatpak" \
    -w /src -e SKRINCHIK_IN_CONTAINER=1 \
    "$image" sh packaging/build-flatpak.sh "$@"
}

check() {
  flatpak remote-add --user --if-not-exists flathub "$flathub"
  flatpak install --user -y --noninteractive flathub org.freedesktop.Platform//26.08
  flatpak install --user -y --noninteractive --reinstall --bundle "$bundle"
  flatpak info --user "$id"
  flatpak info --user --show-permissions "$id"
  # Every library the program is linked with is in the runtime, and so are the two it loads
  # when it records: PipeWire for the pictures, PulseAudio for the sound.
  flatpak run --user --command=sh "$id" -c '
    set -e
    ldd /app/bin/skrinchik | tee /tmp/libraries.txt
    if grep -q "not found" /tmp/libraries.txt; then exit 1; fi
    for lib in libpipewire-0.3.so.0 libpulse.so.0; do
      ldconfig -p | grep -q "$lib" || { echo "$lib is not in the runtime" >&2; exit 1; }
    done
    ls -l /app/share/applications /app/share/metainfo /app/share/icons/hicolor/*/apps /app/share/licenses/skrinchik'
  # Flathub's own checks of the manifest and of what was built, for the record: some of
  # them are about publishing on Flathub, which this bundle is not.
  if command -v flatpak-builder-lint >/dev/null; then
    flatpak-builder-lint manifest "$manifest" || true
    flatpak-builder-lint repo "$work/repo" || true
  fi
}

case "$1" in
  --sources-only)
    cargo_sources
    exit 0
    ;;
  --check)
    if [ -z "$SKRINCHIK_IN_CONTAINER" ] && ! command -v flatpak >/dev/null; then
      in_container --check
    else
      check
    fi
    exit 0
    ;;
esac

if [ -z "$SKRINCHIK_IN_CONTAINER" ]; then
  cargo_sources
  if ! command -v flatpak-builder >/dev/null; then
    in_container
    ls -l "$bundle"
    exit 0
  fi
fi
if [ ! -f "$sources" ]; then
  echo "build-flatpak: $sources is missing; run sh packaging/build-flatpak.sh --sources-only" >&2
  exit 1
fi

mkdir -p dist "$work"
flatpak remote-add --user --if-not-exists flathub "$flathub"
# rofiles-fuse needs FUSE, which a container does not have.
flatpak-builder --user --install-deps-from=flathub --force-clean --disable-rofiles-fuse \
  --state-dir="$work/state" --repo="$work/repo" --default-branch=stable \
  "$work/build" "$manifest"
rm -f "$bundle"
flatpak build-bundle --runtime-repo="$flathub" "$work/repo" "$bundle" "$id" stable
ls -l "$bundle"
