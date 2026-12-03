---
name: changelog
description: Update the Skrinchik changelog (CHANGELOG.md, in English) from the git commits made since the last commit already covered, in the section of the current version from Cargo.toml. Use when asked to update or put together the changelog or "what's new", on the /changelog command, and from make release-all.
---

# The Skrinchik changelog

`CHANGELOG.md` in the repository root says what has changed **for the person using the
program**, in plain words. It is not a list of commits. The section of a version becomes the
"What's new" part of that version's release page on GitHub (`packaging/release-notes.sh`).

## Format

```markdown
# Changelog

<!-- last-commit: <full hash of the last commit covered> -->

## 0.1.1 — 2026-12-20

### New
- ...

### Fixed
- ...

## 0.1.0 — 2026-12-05
...
```

- Sections go by version, newest first. The heading is `## <version> — <YYYY-MM-DD>`; the
  date is the day of the release (today). The dash is an em dash, `—`.
- A section has only two groups, in this order: `### New`, then `### Fixed`. Leave out a group
  that would be empty.
- There is one `<!-- last-commit: ... -->` line, right after `# Changelog`: the commit up to
  which the changelog is written. Before the first release the file has no such line and no
  sections yet.
- Keep to this markup: `#`, `##`, `###`, items starting with `- `, `**bold**`, `` `code` ``,
  empty lines. No tables, links, nested lists or HTML entities (`&lt;`).

## Steps

1. The version is the one in `Cargo.toml` (`version = "…"` under `[package]`), unless another
   one was given.
2. Read the `last-commit` mark in `CHANGELOG.md` and list the commits made since:
   ```bash
   git log <last-commit>..HEAD --no-merges --reverse --format='%H|%ad|%s' --date=short
   ```
   When there is no mark yet (the first release), list all commits: the same command with
   `HEAD` in place of `<last-commit>..HEAD`. The first section then describes the program as
   a whole, feature by feature, not the order it was written in.
3. Drop what the person using the program does not see (see below).
4. When a commit message does not make clear what changed, look at `git show --stat <hash>`
   and, if needed, at the diff, to find out what the person sees. Do not make up anything
   that is not in the code.
5. Several commits about the same thing become one item.
6. When the section `## <version>` is already there, add to it (leave its date as it is).
   Otherwise put the new section first, right after the `last-commit` line.
7. When nothing visible has changed at all, still make the section, with one item under
   `### Fixed`: `- Internal improvements with no visible changes.`
8. Set `last-commit` to the full hash of the last commit looked at (`HEAD`), even when that
   commit itself did not make it into the changelog. Add the line when it is not there yet.
9. **Do not commit.** With `make release-all` the commit and the tag are made by
   `packaging/release.sh`. When run by hand, show the resulting section and the list of
   commits left out, each with its reason in one line.

## What stays out

- Commits marked `[chore]`, `[docs]`, `[refactor]`, `[test]`, `[ci]`: version changes, the
  README, this skill.
- Building and packaging: the Makefile, the scripts in `packaging/`, the workflows, the
  Containerfile, dependencies. What a person installing the program sees does belong in the
  changelog: a new kind of package, what the installer does, a new system it runs on.
- Things that exist only for development: the `--screenshot` mode, the variables
  `SKRINCHIK_STATE`, `SKRINCHIK_TEST_TESSDATA` and the like, tests.
- A `[feat]` or `[fix]` that is internal through and through (changes nothing the person
  sees or does) is left out too.

## How to write

- In the words of the person using the program: "Added the … window", "The crop frame now
  shows …", "Fixed: … did not …".
- Names of windows, menus, buttons and settings are written exactly as in the interface:
  **Recognition Languages**, **Keyboard Shortcuts**. Take them from the code (`src/`).
- A big new feature is in bold: `**Text extraction**`. Keyboard shortcuts are in code:
  `` `Ctrl+Shift+R` ``.
- When a change is for one system only, say so: "Windows: …", "Linux: …".
- No commit hashes, no names of source files, no internal names of types and functions.
- One item is one change, in one or two sentences.
