#!/bin/sh
# Builds dist/skrinchik-<version>-x86_64.AppImage: one file that runs on most Linux systems.
# The program is compiled on RHEL 8 (UBI container, glibc 2.28) so it also starts on older systems.
# Needs podman or docker, and the network: the first build compiles the text recognition engine
# (Tesseract) from source, and appimagetool is fetched once and brings the AppImage's start-up
# part from its own project every time.
set -e
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

if [ -z "$SKRINCHIK_IN_CONTAINER" ]; then
  engine=$(command -v podman || command -v docker || true)
  if [ -z "$engine" ]; then
    echo "build-appimage: podman or docker is needed" >&2
    exit 1
  fi
  "$engine" build -q -t skrinchik-rpm-build packaging/rpm
  mkdir -p dist target/cargo-registry-el8
  # The same build of the program and of Tesseract as for the RHEL 8 package (target/el8).
  "$engine" run --rm --security-opt label=disable \
    -v "$PWD:/src" \
    -v "$PWD/target/cargo-registry-el8:/root/.cargo/registry" \
    -w /src -e SKRINCHIK_IN_CONTAINER=1 -e CARGO_TARGET_DIR=/src/target/el8 \
    -e TESSERACT_RS_CACHE_DIR=/src/target/el8/tesseract-rs \
    skrinchik-rpm-build sh packaging/build-appimage.sh
  ls -l dist/*.AppImage
  exit 0
fi

export PATH="$HOME/.cargo/bin:$PATH"
# RHEL 8: its own compiler is too old for Tesseract, the newer one is installed beside it.
if [ -d /opt/rh/gcc-toolset-14/root/usr/bin ]; then
  export PATH="/opt/rh/gcc-toolset-14/root/usr/bin:$PATH"
fi
out="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --release --locked

app="$out/appimage/Skrinchik.AppDir"
rm -rf "$app"
mkdir -p "$app/usr/bin" "$app/usr/share/applications" "$app/usr/share/icons/hicolor/256x256/apps" "$app/usr/share/licenses/skrinchik" dist
cp -f "$out/release/skrinchik" "$app/usr/bin/skrinchik"
cp -f packaging/linux/skrinchik.desktop "$app/skrinchik.desktop"
cp -f packaging/linux/skrinchik.desktop "$app/usr/share/applications/skrinchik.desktop"
cp -f assets/icon/skrinchik-256.png "$app/skrinchik.png"
cp -f assets/icon/skrinchik-256.png "$app/usr/share/icons/hicolor/256x256/apps/skrinchik.png"
ln -sf skrinchik.png "$app/.DirIcon"
cp -f LICENSE THIRD-PARTY-NOTICES.md "$app/usr/share/licenses/skrinchik/"
cat > "$app/AppRun" <<'RUN'
#!/bin/sh
here="$(dirname "$(readlink -f "$0")")"
exec "$here/usr/bin/skrinchik" "$@"
RUN
chmod +x "$app/AppRun"

tool="$PWD/target/tools/appimagetool-x86_64.AppImage"
if [ ! -x "$tool" ]; then
  mkdir -p "$PWD/target/tools"
  curl -sSfL -o "$tool" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$tool"
fi
file="dist/skrinchik-$version-x86_64.AppImage"
rm -f "$file"
ARCH=x86_64 "$tool" --appimage-extract-and-run --no-appstream "$app" "$file"
chmod +x "$file"
ls -l "$file"
