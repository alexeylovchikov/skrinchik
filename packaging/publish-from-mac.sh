#!/bin/sh
# The second half of a release, on a Mac: builds the .dmg here, takes the packages for Windows
# and Linux from the Release workflow of the tag, and publishes them all together as the GitHub
# release. Nothing is published when any of them is missing.
#   sh packaging/publish-from-mac.sh           the version of Cargo.toml; its tag must be pushed
#   sh packaging/publish-from-mac.sh --ready   only looks whether this Mac has what it takes
# Can be run again after a failure: a release that is already there is left alone.
set -e
cd "$(dirname "$0")/.."

die() {
  echo "publish: $*" >&2
  exit 1
}

[ "$(uname -s)" = "Darwin" ] || die "the .dmg can only be built on a Mac"
command -v gh >/dev/null 2>&1 || die "the GitHub command line tool (gh) is not installed"
gh auth status >/dev/null 2>&1 || die "gh is not signed in (gh auth login)"
sh packaging/build-macos.sh --ready
[ "$1" != "--ready" ] || exit 0

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
tag="v$version"
dmg="dist/skrinchik-$version-macos-universal.dmg"

# What is built must be exactly what the tag says, here and on GitHub.
[ -z "$(git status --porcelain)" ] || die "there are uncommitted changes"
commit=$(git rev-parse -q --verify "refs/tags/$tag^{commit}") || die "there is no tag $tag"
[ "$(git rev-parse HEAD)" = "$commit" ] || die "the open commit is not the one of $tag (git switch --detach $tag)"
# An annotated tag has a second line, "^{}", with the commit it stands on.
pushed=$(git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}" | sort -k2 | tail -n 1 | cut -f1)
[ "$pushed" = "$commit" ] || die "$tag is not on GitHub or is another commit there (git push origin $tag)"
releases=$(gh api --paginate "repos/{owner}/{repo}/releases" --jq '.[].tag_name') || die "could not read the releases on GitHub"
! echo "$releases" | grep -qxF "$tag" || die "the release $tag is already there"

sh packaging/build-macos.sh
sh packaging/check-macos.sh "$dmg"

# The workflow started by the tag; it appears a few seconds after the push.
n=0
run=""
while [ -z "$run" ]; do
  run=$(gh run list --workflow release.yml --event push --branch "$tag" --commit "$commit" --limit 1 --json databaseId --jq '.[0].databaseId // empty')
  n=$((n + 1))
  [ -n "$run" ] || [ "$n" -lt 12 ] || die "the Release workflow of $tag did not start"
  [ -n "$run" ] || sleep 5
done
echo "Waiting for the packages for Windows and Linux (run $run)..."
gh run watch "$run" --exit-status --interval 30 >/dev/null \
  || die "the build on GitHub did not succeed or could not be followed: gh run view $run. Once it has succeeded: make publish-mac"

work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
mkdir "$work/dist"
# Only the packages: the Windows program on its own (windows-exe) is not a file of the release.
gh run download "$run" --pattern "package-*" --dir "$work/raw"
for kind in "*.msi" "*-windows-x64.zip" "*.deb" "*.AppImage" "*.flatpak" "*.el9.x86_64.rpm" "*.el10.x86_64.rpm"; do
  found=$(find "$work/raw" -type f -name "$kind")
  [ -n "$found" ] || die "the build on GitHub has no $kind"
  [ "$(echo "$found" | wc -l)" -eq 1 ] || die "the build on GitHub has more than one $kind"
  case "$(basename "$found")" in *"$version"*) ;; *) die "$(basename "$found") is not of version $version" ;; esac
  cp "$found" "$work/dist/"
done
cp "$dmg" "$work/dist/"
( cd "$work/dist" && shasum -a 256 -- * > ../SHA256SUMS.txt && mv ../SHA256SUMS.txt . && cat SHA256SUMS.txt )
sh packaging/release-notes.sh "$version" "$work/dist" > "$work/notes.md"
gh release create "$tag" "$work"/dist/* --title "Skrinchik $version" --notes-file "$work/notes.md" --verify-tag
