#!/bin/sh
# Changes the program version where it is written: Cargo.toml and Cargo.lock. The version
# details of skrinchik.exe, the installer and the packages take it from Cargo.toml when they
# are built. The release number of the RPM and deb packages starts again at 1.
#   sh packaging/set-version.sh patch|minor|major   0.2.0 -> 0.2.1 | 0.3.0 | 1.0.0
#   sh packaging/set-version.sh 1.4.2               an exact version
#   sh packaging/set-version.sh release             same version, next package release (-1 -> -2)
set -e
cd "$(dirname "$0")/.."
spec=packaging/rpm/skrinchik.spec
cur=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
# Changes a file in place; "sed -i" is not the same in GNU and in macOS.
edit() { # <file> <command that reads the file and prints the new text>
  file="$1"
  shift
  "$@" "$file" > "$file.new"
  cat "$file.new" > "$file"
  rm -f "$file.new"
}
ma=$(echo "$cur" | cut -d. -f1)
mi=$(echo "$cur" | cut -d. -f2)
pa=$(echo "$cur" | cut -d. -f3)
case "$1" in
  major) new="$((ma + 1)).0.0" ;;
  minor) new="$ma.$((mi + 1)).0" ;;
  patch) new="$ma.$mi.$((pa + 1))" ;;
  release)
    rel=$(sed -n 's/^Release: *\([0-9]*\).*/\1/p' "$spec")
    edit "$spec" sed "s/^Release:\( *\)[0-9]*/Release:\1$((rel + 1))/"
    echo "Version $cur, package release $rel -> $((rel + 1))"
    exit 0
    ;;
  *)
    if echo "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
      new="$1"
    else
      echo "Usage: $0 patch|minor|major|release|<x.y.z>" >&2
      exit 1
    fi
    ;;
esac
# The first "version" of Cargo.toml, and the one right after the program's name in Cargo.lock.
edit Cargo.toml awk -v v="$new" '!done && /^version = ".*"/ { $0 = "version = \"" v "\""; done = 1 } 1'
edit Cargo.lock awk -v v="$new" 'mine && /^version = ".*"/ { $0 = "version = \"" v "\"" } { mine = ($0 == "name = \"skrinchik\"") } 1'
edit "$spec" sed "s/^Release:\( *\)[0-9]*/Release:\11/"
echo "Version $cur -> $new (package release 1)"
