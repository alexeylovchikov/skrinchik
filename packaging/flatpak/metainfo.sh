#!/bin/sh
# Prints the metainfo of the Flatpak with a <releases> list made from the "## <version> — <date>"
# headings of CHANGELOG.md, newest first. Run from the top folder of the sources.
set -e
dir="$(dirname "$0")"
releases=$(awk '
  /^## [0-9]+\.[0-9]+\.[0-9]+ — [0-9]{4}-[0-9]{2}-[0-9]{2}/ {
    printf "    <release version=\"%s\" date=\"%s\">\n", $2, $4
    printf "      <url type=\"details\">https://github.com/alexeylovchikov/skrinchik/releases/tag/v%s</url>\n", $2
    printf "    </release>\n"
  }' CHANGELOG.md)
awk -v releases="$releases" '
  $1 == "RELEASES" { print "  <releases>"; if (releases != "") print releases; print "  </releases>"; next }
  { print }' "$dir/io.github.alexeylovchikov.Skrinchik.metainfo.xml"
