# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Skrinchik is a screenshot editor with screen recording, written in Rust 2024 on eframe/egui 0.38
(glow renderer). One binary, no workspace. Linux is the main platform; Windows is built and
tested by CI; macOS too. What is still to do is in
`ROADMAP.md`, what was released in `CHANGELOG.md`.

## Commands

```bash
cargo build                      # dev profile is opt-level 1, dependencies opt-level 3
cargo run -- path/to/picture.png # a picture or an .mp4 recording made by Skrinchik
cargo test --offline             # all unit tests (they live in `#[cfg(test)] mod tests` of each module)
cargo test --offline instance::tests::a_file_left_by_a_window_that_is_gone_is_no_window   # one test
cargo test --offline instance    # one module
cargo clippy --offline --all-targets -- -D clippy::correctness -D clippy::suspicious -W clippy::perf -A clippy::style -A clippy::complexity
```

- The first build compiles Tesseract and Leptonica from source (CMake + C++17), cached in
  `~/.tesseract-rs`. `.cargo/config.toml` sets `TESSERACT_RS_SKIP_TESSDATA=1`.
- About 160 compiler warnings (mostly egui `Id::new` deprecations and a few dead functions) are
  pre-existing; compare counts before and after a change instead of chasing them. `rustfmt` is
  not installed here.
- Two OCR tests need models: `SKRINCHIK_TEST_TESSDATA=<dir with eng/rus.traineddata>`, else
  they are skipped. Ignored tests (`--ignored`) are file-level checks driven by
  `SKRINCHIK_TEST_*` variables (e.g. `trim::tests::cuts_a_file`, `record::tests::a_recording_is_written`).
- The Linux machine has no Windows target: Windows code (`#[cfg(windows)]`, the Windows part of `background.rs`,
  `cover.rs`, `picker.rs` paths, `update.rs` MSI, `wincap.rs`) is only compiled by the `windows` CI job, or on a
  Windows machine (MSVC toolchain; plain `cargo test`, since `--offline` needs the crates fetched there once).
- A plain `cargo run` is a real start: on a desktop with a tray the first one turns Start at
  Login on, writes `~/.config/autostart/skrinchik.desktop` pointing at `target/debug` and
  leaves a `--background` process with a tray icon. Set `SKRINCHIK_CONFIG_DIR` and
  `SKRINCHIK_DATA_DIR` to scratch folders (the autostart entry then goes into the first),
  and try the tray under `dbus-run-session`.
- `make` lists packaging and release targets (`make dist`, `make rpm-el10`, `make release-all`).

## Running the window without a desktop

A `--screenshot out.png [file]` run opens the window, takes a picture of it at frame ~120 and
exits. It is what CI's Screenshots job and manual UI checks use:

- `SKRINCHIK_STATE=<comma list>` puts the window in a demo state (`apply_demo_state` in
  `app.rs`: `prefs`, `history`, `video-notes`, `record-going`, …; CI's `ci.yml` lists them).
- `SKRINCHIK_POINTER="press x,y; move x,y; release; key ctrl+Z; type text; scroll dy; wait"`
  scripts input, one step a frame (930×700 window coordinates).
- `SKRINCHIK_LANG=ru|en|kk`, `SKRINCHIK_FAKE_CAPTURE=1` (pretend screenshot/recording, with a tone for its sound, no
  portal), `SKRINCHIK_SAVE_AS=<path>` (answers save dialogs), `SKRINCHIK_DATA_DIR` and
  `SKRINCHIK_CONFIG_DIR` (scratch folders; without `SKRINCHIK_DATA_DIR` a `--screenshot` run
  keeps no history and does not listen for other instances, so it never touches the user's data).
- Locally there is no Xvfb: run a private compositor
  `mutter --headless --wayland --no-x11 --virtual-monitor 1400x900 --wayland-display wayland-skr-test`
  and start the program with `env -u DISPLAY WAYLAND_DISPLAY=wayland-skr-test …`. Stop mutter by
  its pid, never `pkill -f`.

## Architecture

**`app.rs` (`App`, ~7.5k lines) is the whole editor.** `impl eframe::App` has `logic()` (runs
every frame, also while the window is hidden during a capture: capture results, recording
events, requests from other instances) and `ui()` (draws the side panel, canvas, popovers,
dialogs, and the views of the other modules). Other modules expose a `State` plus `ui()`/`poll()`
returning an `Event` enum that `App` matches on (`video_view`, `record_view`, `update_view`,
`preferences::Told`); there are no callbacks into `App`.

**One render path (`render.rs`).** The document is `Vec<Shape>` (pen, arrow, rect, censor,
heal, text, number, image, …) in sheet pixels, plus a crop `Frame` and background `Settings`.
`render::render` / `compose` draw it with tiny-skia, and the same function produces both the
on-screen texture and the saved file, so preview and export never differ. Undo keeps whole
`Snapshot`s (pictures are `Arc<Picture>`, shared).

**History (`history.rs`).** Every screenshot, paste or opened file becomes a project folder
under `data_dir()/history/<unix secs>-<pid>-<n>/` with `project.json`, PNGs and `thumb.png`,
saved shortly after each change by a background `Saver`. A recording is a project of
kind `"recording"` pointing at its `.mp4`.

**Screen recording and the recording editor are built on Linux, Windows and macOS.** On other
systems `record_none.rs` and `video_none.rs` are compiled in place of `record_view` /
`video_view` (`#[path]` in `main.rs`) and must keep the same public names and signatures; any
method added to the real views needs a stub there. Pipeline: `record.rs` takes pictures
(`screen.rs`: `Raw`, `Pointer`, `What`) from the system's source — on Linux the xdg portal
via `ashpd` → `pipewire.rs`, loaded with `libloading` at run time; on Windows `wincap.rs`
(Windows.Graphics.Capture through the `windows` crate, the pointer read with
`GetCursorInfo`), after the user picked a screen or a window in `record_view`'s own list; on macOS
`maccap.rs` (ScreenCaptureKit), with the same list (`main.rs` names either `system_screens`) —
→ OpenH264 (`codec.rs`; downloaded from Cisco on request, checksum-checked, never shipped)
→ `mp4.rs` (fragmented while recording,
rewritten plain at the end, pointer path stored in the file). Sound:
`winsound.rs` (WASAPI), `macsound.rs` (ScreenCaptureKit for the computer, audio queues for
the microphone and for playing) and `linsound.rs` (the PulseAudio library, loaded with `libloading`,
which reaches PipeWire's PulseAudio side as well; `main.rs` names one of them `system_sound`)
read the sound of the computer and the microphone into the
lines of `sound.rs`, whose `Mixer` follows the clock of the pictures and packs 20 ms pieces
with Opus (libopus built in through `opusic-sys`) into a second track of the file, and
`trim.rs` copies its packets when a recording is saved.
Reading back: `movie.rs` (only
files written by `mp4.rs`), `player.rs` (decode thread; with sound also a thread that makes
the `Wave` for the time line and one that plays it through `system_sound::Speaker`,
started anew from where the pictures are when it strays more than 80 ms). Editing: `video_view.rs` (time line
with `Span` zoom, notes lanes, parts), `cuts.rs` (kept parts + undo), `notes.rs` (shapes with a
time range, in rows), `follow.rs` (`Scene`: pointer highlight and zoom per time), `trim.rs`
(lossless cut, re-encodes only up to the next key frame; the sound of a part at another pace is
remade by `stretch.rs`, WSOLA that keeps the tone, also used by the player), `export.rs` (GIF, smaller copy,
frame to editor), `overlay.rs` (notes and censor `veil.rs` squares laid on YUV pictures as
they are encoded; order: light → notes → zoom).

**Platform split for screenshots.** `capture.rs` per platform; on Linux the system portal
picks the area, on Windows `picker.rs` shows the frozen desktop full-screen and `cover.rs`
places the window over all monitors; macOS uses the same picker over the one monitor that was
captured (its desktop is measured in points, `Capture::scale` pixels each). `background.rs` is the tray process (`--background`),
which starts `--capture` processes: on Windows with the Print Screen key and the Run registry
key; on Linux `background_linux.rs` (StatusNotifierItem through `ksni`, a desktop entry in
`~/.config/autostart`, one process by a lock in the data folder, settings re-read when
`settings.txt` changes); on macOS `background_macos.rs` (a menu bar item, a launch agent in
`~/Library/LaunchAgents`, a shortcut of the user's choice (`shortcut.rs`) through Carbon, the same lock; opening the app again
reaches this process, which starts the window).

**Files from Finder.** macOS tells a program of files once it runs, never by its arguments:
`open_with.rs` teaches winit's delegate `application:openURLs:`, and `App::take_opened` opens
them. The background process has the same bundle, so on macOS it is started only once the
window's program has launched: started earlier, it made the system lose the files now and then.
Opened from Finder or the Dock while it runs, the background process is also made an ordinary
program by the system, with a second icon in the Dock: `leave_the_dock` takes that back.

**Names of keys.** Texts name keys with Ctrl; on macOS `i18n::tr`, and `i18n::keys` for keys that
are not part of a translated text, show them with ⌘ and ⇧.

**Window frame.** On Linux and Windows the program draws its own buttons and resize edges; on
macOS the frame is the system's under a clear title bar, `cover::dress` places its three buttons
in the header, and `BUTTONS_LEFT` / `BUTTONS_RIGHT` in `app.rs` keep the room for either.

**One window (`instance.rs`).** A started program hands `--capture`, a file path or "show" to
the open window over 127.0.0.1 (port + secret in `data_dir()/instance`) and exits; setting
`one_window`, `--new-window` forces a new window (used by the restart after an update).

**Settings and data.** `models.rs` holds `data_dir()` (honours `SKRINCHIK_DATA_DIR`) and
`read_setting`/`write_setting` (a `key = value` `settings.txt` in the config dir, honours
`SKRINCHIK_CONFIG_DIR`). `preferences.rs` is the Preferences window. OCR: `ocr.rs` (Tesseract
linked in), `models.rs`/`catalog.rs` (tessdata_fast models downloaded at run time).

**Translations.** Every UI string is written in English as `tr("…")` / `trf("… {}", &[..])`
and must have exactly one line `[en, ru, kk]` in `i18n_text.rs`; tests fail on a missing or
left-over line, or on a letter the bundled fonts cannot draw.

## Conventions

- Comments, doc comments and test names are plain English prose without jargon, in the style
  of the surrounding code (test names are sentences: `a_censor_block_hides_the_picture_under_it_…`).
- Commit messages: `[feat]`, `[fix]`, `[chore]` or `[docs]`, then one long English sentence
  describing the change from the user's side.
- `README.md` describes user-visible behaviour in detail; update it with the feature.
  `CHANGELOG.md` is written only at release time, following this repo's
  `.claude/skills/changelog/SKILL.md` (not a global `changelog` skill of another project).
- Release: `make release-mac` (`BUMP=minor|major|x.y.z`) on a Mac, on `main` after CI has
  passed there: `packaging/release.sh` (version, changelog section, commit `[chore] Release
  version X and update the changelog.`, annotated tag `vX`), a push, then
  `packaging/publish-from-mac.sh`. The `.dmg` is always built on the Mac, never on GitHub
  (`build-macos.sh`, `check-macos.sh`); the pushed tag runs `.github/workflows/release.yml`, which
  builds the Windows and Linux packages and publishes nothing. After a failure past the push:
  `make publish-mac`. A tag pushed without it gives no release.
