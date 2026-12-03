# Skrinchik: version, builds and releases.  Run "make" to see the commands.

VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
CARGO ?= $(shell command -v cargo 2>/dev/null || echo $(HOME)/.cargo/bin/cargo)

.DEFAULT_GOAL := help
.PHONY: help version bump-patch bump-minor bump-major set-version \
	build run test release changelog notices icon windows release-all list clean

help:
	@echo "Skrinchik $(VERSION)"
	@echo ""
	@echo "Version:"
	@echo "  make version               show the version"
	@echo "  make bump-patch            $(VERSION) -> next patch version"
	@echo "  make bump-minor            next minor version"
	@echo "  make bump-major            next major version"
	@echo "  make set-version V=x.y.z   exact version"
	@echo ""
	@echo "Program:"
	@echo "  make build | run | test | release"
	@echo ""
	@echo "Release:"
	@echo "  make release-all           version +1, changelog, commit, tag v<version>; the pushed tag"
	@echo "                             makes GitHub build and publish the packages"
	@echo "                             (make release-all BUMP=minor | major | x.y.z)"
	@echo "  make changelog             update CHANGELOG.md for the current version (Claude Code)"
	@echo "  make notices               THIRD-PARTY-NOTICES.md from the dependencies' own licence files"
	@echo "  make icon                  packaging/windows/skrinchik.ico from assets/icon/skrinchik.svg"
	@echo "  make windows EXE=path      pack a skrinchik.exe built on Windows into dist/ (MSI and zip)"
	@echo "  make list                  show what is in dist/"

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

build:
	$(CARGO) build

run:
	$(CARGO) run

test:
	$(CARGO) test

release:
	$(CARGO) build --release

# New version, changelog, commit and tag. Nothing is pushed: the script says how.
release-all:
	@sh packaging/release.sh $(or $(BUMP),patch)

changelog:
	@sh packaging/release.sh --changelog-only

# The licences of what is built into the program (after dependencies change).
notices:
	python3 packaging/third-party-notices.py

icon:
	sh packaging/windows/make-icon.sh

windows:
	@test -n "$(EXE)" || { echo "Usage: make windows EXE=path/to/skrinchik.exe"; exit 1; }
	sh packaging/build-windows.sh $(EXE)

list:
	@ls -l dist

clean:
	$(CARGO) clean
