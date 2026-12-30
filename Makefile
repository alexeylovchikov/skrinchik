# Skrinchik: version, builds and releases.  Run "make" to see the commands.

VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
RPM_RELEASE := $(shell sed -n 's/^Release: *\([0-9]*\).*/\1/p' packaging/rpm/skrinchik.spec)
CARGO ?= $(shell command -v cargo 2>/dev/null || echo $(HOME)/.cargo/bin/cargo)

.DEFAULT_GOAL := help
.PHONY: help version bump-patch bump-minor bump-major set-version bump-release \
	build run test release changelog notices icon rpm-el10 rpm-el9 rpm-el8 deb appimage flatpak \
	macos windows dist release-all release-mac publish-mac list clean

help:
	@echo "Skrinchik $(VERSION) (RPM release $(RPM_RELEASE))"
	@echo ""
	@echo "Version:"
	@echo "  make version               show the version"
	@echo "  make bump-patch            $(VERSION) -> next patch version"
	@echo "  make bump-minor            next minor version"
	@echo "  make bump-major            next major version"
	@echo "  make set-version V=x.y.z   exact version"
	@echo "  make bump-release          same version, next release of the RPM and deb packages"
	@echo ""
	@echo "Program:"
	@echo "  make build | run | test | release"
	@echo ""
	@echo "Packages (into dist/):"
	@echo "  make rpm-el10              RHEL 10 package (built on this computer)"
	@echo "  make rpm-el9               RHEL 9 package (container)"
	@echo "  make rpm-el8               RHEL 8 package, also installs on 9 and 10 (container)"
	@echo "  make deb                   Debian 12+ / Ubuntu 22.04+ package (container)"
	@echo "  make appimage              AppImage for most Linux systems (container)"
	@echo "  make flatpak               Flatpak bundle (flatpak-builder, or a container)"
	@echo "  make dist                  rpm-el10 + rpm-el9 + deb + appimage (the Linux packages)"
	@echo "  make windows EXE=path      pack a skrinchik.exe built on Windows (MSI and zip)"
	@echo "  make macos                 macOS application in a .dmg, Apple silicon + Intel (on a Mac only)"
	@echo "  make list                  show what is in dist/"
	@echo ""
	@echo "Release:"
	@echo "  make release-mac           the whole release, on a Mac: version +1, changelog, tag, push,"
	@echo "                             the .dmg built here, the rest by GitHub, all published"
	@echo "                             (make release-mac BUMP=minor | major | x.y.z)"
	@echo "  make publish-mac           only its second half, for a tag already pushed"
	@echo "  make release-all           only version +1, changelog, commit and tag (BUMP=... too)"
	@echo "  make changelog             update CHANGELOG.md for the current version (Claude Code)"
	@echo "  make notices               THIRD-PARTY-NOTICES.md from the dependencies' own licence files"
	@echo "  make icon                  packaging/windows/skrinchik.ico from assets/icon/skrinchik.svg"

version:
	@echo $(VERSION)

bump-patch:
	@sh packaging/set-version.sh patch

bump-minor:
	@sh packaging/set-version.sh minor

bump-major:
	@sh packaging/set-version.sh major

set-version:
	@test -n "$(V)" || { echo "Usage: make set-version V=x.y.z"; exit 1; }
	@sh packaging/set-version.sh $(V)

bump-release:
	@sh packaging/set-version.sh release

build:
	$(CARGO) build

run:
	$(CARGO) run

test:
	$(CARGO) test

release:
	$(CARGO) build --release

# New version, changelog, commit and tag. Nothing is pushed.
release-all:
	@sh packaging/release.sh $(or $(BUMP),patch)
	@echo "Push with: git push --atomic origin main v<version>, then on a Mac: make publish-mac"

# On main only, once CI has passed there. The tag starts the builds for Windows and Linux on
# GitHub; the .dmg is built here and everything is published together.
release-mac:
	@[ "$$(git branch --show-current)" = main ] || { echo "Switch to main first" >&2; exit 1; }
	@sh packaging/publish-from-mac.sh --ready
	@git fetch -q origin main && [ "$$(git rev-parse HEAD)" = "$$(git rev-parse origin/main)" ] || { echo "main here and on GitHub differ: pull or push first" >&2; exit 1; }
	@passed=$$(gh api "repos/{owner}/{repo}/commits/$$(git rev-parse HEAD)/check-runs?per_page=100" --jq '[.check_runs[] | select(.name | test("^(Linux|Windows) — build and test$$")) | select(.conclusion == "success") | .name] | unique | length') && [ "$$passed" = 2 ] || { echo "CI has not passed on main yet for Linux and Windows: gh run list --workflow ci.yml" >&2; exit 1; }
	@sh packaging/release.sh $(or $(BUMP),patch)
	@git push --atomic origin main "v$$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
	@sh packaging/publish-from-mac.sh

publish-mac:
	@sh packaging/publish-from-mac.sh

changelog:
	@sh packaging/release.sh --changelog-only

# The licences of what is built into the program (after dependencies change).
notices:
	python3 packaging/third-party-notices.py

icon:
	sh packaging/windows/make-icon.sh

rpm-el10:
	sh packaging/build-rpm.sh --local

rpm-el9:
	sh packaging/build-rpm.sh --el9

rpm-el8:
	sh packaging/build-rpm.sh

deb:
	sh packaging/build-deb.sh

appimage:
	sh packaging/build-appimage.sh

flatpak:
	sh packaging/build-flatpak.sh

# The Linux packages. The Windows ones need a program compiled on Windows (make windows) and
# the macOS one a Mac (make macos); the Release workflow on GitHub builds all but that one.
dist: rpm-el10 rpm-el9 deb appimage
	@$(MAKE) --no-print-directory list

# Not part of dist: it needs a Mac.
macos:
	sh packaging/build-macos.sh
	sh packaging/check-macos.sh dist/skrinchik-$(VERSION)-macos-universal.dmg

windows:
	@test -n "$(EXE)" || { echo "Usage: make windows EXE=path/to/skrinchik.exe"; exit 1; }
	sh packaging/build-windows.sh $(EXE)

list:
	@ls -l dist

clean:
	$(CARGO) clean
