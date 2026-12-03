#!/bin/sh
# Writes the head of the description of a GitHub release: which file is for what.
#   sh packaging/release-notes.sh <folder with the packages>
set -e
dist="$1"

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
echo
echo "\`SHA256SUMS.txt\` holds the checksums of these files."
echo
echo "The files are not signed, so Windows SmartScreen may warn before the first start:"
echo "choose *More info → Run anyway*. Language models for text recognition are not in the"
echo "packages; the program downloads the ones you ask for."
