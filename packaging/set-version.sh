#!/bin/sh
# Changes the program version where it is written: Cargo.toml and Cargo.lock. The version
# details of skrinchik.exe and the installer take it from Cargo.toml when they are built.
#   sh packaging/set-version.sh patch|minor|major   0.2.0 -> 0.2.1 | 0.3.0 | 1.0.0
#   sh packaging/set-version.sh 1.4.2               an exact version
set -e
cd "$(dirname "$0")/.."
cur=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
ma=$(echo "$cur" | cut -d. -f1)
mi=$(echo "$cur" | cut -d. -f2)
pa=$(echo "$cur" | cut -d. -f3)
case "$1" in
  major) new="$((ma + 1)).0.0" ;;
  minor) new="$ma.$((mi + 1)).0" ;;
  patch) new="$ma.$mi.$((pa + 1))" ;;
  *)
    if echo "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
      new="$1"
    else
      echo "Usage: $0 patch|minor|major|<x.y.z>" >&2
      exit 1
    fi
    ;;
esac
sed -i "0,/^version = \".*\"/s//version = \"$new\"/" Cargo.toml
sed -i "/^name = \"skrinchik\"\$/{n;s/^version = \".*\"/version = \"$new\"/}" Cargo.lock
echo "Version $cur -> $new"
