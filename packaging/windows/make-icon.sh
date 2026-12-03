#!/bin/sh
# Writes packaging/windows/skrinchik.ico, the icon of skrinchik.exe and of the installer, from
# assets/icon/skrinchik.svg. Run it again when the drawing changes and commit the result.
# Needs rsvg-convert (librsvg) and icotool (icoutils); without them it runs itself in a
# container (podman or docker).
set -e
cd "$(dirname "$0")/../.."
if ! command -v rsvg-convert >/dev/null || ! command -v icotool >/dev/null; then
  engine=$(command -v podman || command -v docker)
  exec "$engine" run --rm -v "$PWD:/src:z" -w /src docker.io/library/debian:bookworm-slim sh -c \
    'apt-get update -qq && apt-get install -y -qq --no-install-recommends librsvg2-bin icoutils >/dev/null && sh packaging/windows/make-icon.sh'
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for size in 16 20 24 32 40 48 64 128 256; do
  rsvg-convert -w "$size" -h "$size" -o "$tmp/$size.png" assets/icon/skrinchik.svg
done
# The 256 px picture is stored as PNG inside the file, the smaller ones as plain bitmaps.
icotool -c -o packaging/windows/skrinchik.ico --raw="$tmp/256.png" \
  "$tmp/16.png" "$tmp/20.png" "$tmp/24.png" "$tmp/32.png" "$tmp/40.png" "$tmp/48.png" "$tmp/64.png" "$tmp/128.png"
icotool -l packaging/windows/skrinchik.ico
