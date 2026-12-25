#!/bin/sh
# Writes the description of a GitHub release: which file is for what, then the section of
# that version from the changelog.
#   sh packaging/release-notes.sh <version> <folder with the packages>
set -e
version="$1"
dist="$2"
here="$(dirname "$0")"

row() { # <pattern> <what it is for>
  for f in "$dist"/$1; do
    [ -f "$f" ] && echo "| \`$(basename "$f")\` | $2 |"
  done
  return 0
}

echo "## Downloads"
echo
echo "| File | For |"
echo "|---|---|"
row "*.msi" "Windows 10 and 11, 64-bit: the installer (for all users, asks for administrator rights)"
row "*.zip" "Windows 10 and 11, 64-bit: the program without installing, unpack and run"
row "*.dmg" "macOS 12.3 and newer, Apple silicon and Intel: the screenshot editor, without screen recording"
row "*.deb" "Debian 12 and newer, Ubuntu 22.04 and newer"
row "*.AppImage" "Any Linux, 64-bit: one file, make it executable and run"
row "*.flatpak" "Any Linux with Flatpak, 64-bit: \`flatpak install --user ./<file>\` (the runtime comes from Flathub)"
row "*.el10.x86_64.rpm" "RHEL 10 and compatible"
row "*.el9.x86_64.rpm" "RHEL 9 and compatible"
row "*.el8.x86_64.rpm" "RHEL 8 and compatible"
echo
echo "\`SHA256SUMS.txt\` holds the checksums of these files."
echo
echo "The Windows files are not signed, so Windows SmartScreen may warn before the first start:"
echo "choose *More info → Run anyway*. The macOS application is not notarised by Apple: when"
echo "the first start is refused, allow it in *System Settings → Privacy & Security → Open Anyway*."
echo "Language models for text recognition are not in the packages; the program downloads the ones"
echo "you ask for."
echo
echo "## What's new"
echo
notes=$(awk -v v="$version" '$1 == "##" { on = ($2 == v); next } on' "$here/../CHANGELOG.md")
if [ -n "$notes" ]; then
  echo "$notes"
else
  echo "See \`CHANGELOG.md\`."
fi
