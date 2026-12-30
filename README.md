<div align="center">

<img src="assets/icon/skrinchik.svg" width="128" height="128" alt="The Skrinchik icon">

# Skrinchik

**A screenshot beautifier**: put a picture on a background, add padding, rounded corners
and a shadow, annotate it and export the result.<br>
A native program written in Rust, for Linux and Windows.

[![CI](https://github.com/alexeylovchikov/skrinchik/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/alexeylovchikov/skrinchik/actions/workflows/ci.yml)
![Platforms: Linux, Windows](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20Windows-informational)
![Written in Rust](https://img.shields.io/badge/written%20in-Rust-orange)
![Status: alpha](https://img.shields.io/badge/status-alpha-yellow)
[![Licence: GPL-3.0-or-later](https://img.shields.io/badge/licence-GPL--3.0--or--later-blue)](LICENSE)
[![Support on Ko-fi](https://img.shields.io/badge/Ko--fi-support-ff5e5b?logo=ko-fi&logoColor=white)](https://ko-fi.com/alexeylovchikov)

</div>

Skrinchik takes a screenshot or any other picture and makes it presentable: a solid,
gradient or image background behind it, padding around it, rounded corners and a shadow.
You can draw on it, crop it, read the text in it, and save or copy the result. It also
records the screen and works on its recordings itself: cut them,
draw over them, show a part larger around the mouse pointer, and make a GIF of them. It is
written in Rust with [egui](https://github.com/emilk/egui).

The name is the Russian diminutive of "screenshot".

![The main window with a gradient background](docs/screenshot.png)

| Annotations | Crop | Code snippet |
|---|---|---|
| ![A pen stroke, an arrow, a rectangle and a numbered marker on a picture](docs/annotations.png) | ![The crop frame pulled past the picture onto a clear sheet, with its size](docs/crop.png) | ![The code snippet window with a C example](docs/snippet.png) |

| A recording of the screen | What to record (Windows and macOS) | While the screen is recorded |
|---|---|---|
| ![A recording with an arrow, a rectangle and a numbered mark drawn over it, and their strips on the time line above the green strip of the recording](docs/recording-editor.png) | ![The screens to choose from, each as a small picture of what is on it, with a tab for the open windows beside](docs/recording-choose.png) | ![The time and the size of a recording that goes on, with the Stop button](docs/recording-going.png) |

## What it does

- **Sources** — open a file, paste from the clipboard, drag and drop, or take a screenshot.
- **A screenshot with a delay** — the small arrow beside the screenshot button opens a menu:
  after 3, 5 or 10 seconds, to have time to open a menu or to point at something in another
  window.
  The window counts the seconds down and gets out of the picture by itself; Esc or Cancel
  calls the screenshot off.
- **Screen recording** — **Record the Screen…** in the same menu records a screen or
  a window into an MP4 file (H.264, up to 30 pictures a second, with the sound of the computer and the microphone, unless they are turned off in Preferences), which is
  kept in the history as a screenshot is. On Linux the system asks what to share, on Windows and macOS
  the program shows the screens, with a small picture of each, and the open windows, with their icons, to choose from; the window then gets out of the way and, when
  it is opened again, shows the time and a Stop button. Stopping the sharing in the system's
  panel (Linux), or closing the window that is recorded (Windows, macOS), ends the recording too. A recording cut short by a crash still plays up to its last
  two seconds. When it is stopped, the recording is opened in the program itself at once,
  and so does opening or dropping the file of a recording: play and stop with Space, go along the time line with the mouse, a
  picture at a time with ← and →, five seconds with Shift. The recording is shown where a
  screenshot would be, and under it lies its time line with the recording as a green strip.
  Drag the ends of the strip to cut the start and the end off (or press I and O at the
  picture to start and to end with). To take a piece out of the middle, cut the strip in
  two before and after it with the scissors (or S) where the recording stands, click on
  the piece and press Delete; Ctrl+Z goes back on any of it. Playing passes over what is
  cut out. The two magnifying glasses in the bottom row (or Ctrl and the wheel over the
  time line) draw the time line longer, as far as a mark for every single picture, and
  shorter again; a line that is longer than its place has a bar under it and is moved with
  that or with the wheel. The tools of a screenshot draw over a recording too: stop it where a note is to
  appear and draw on the picture — the pencil, texts, lines, arrows, frames, ovals, the
  highlighter, censor blocks that pixelate what the recording shows under them, and the
  numbered marks. Every shape that is drawn is a note with a blue strip
  of its own on the time line, three seconds long at first: drag the strip or its ends to
  say when it is seen, cut it in two with the scissors, click on it and press Delete to take
  it out. Notes that are seen at the same time lie in rows one above the other, and a strip
  is dragged up or down to another row. While a note is on the screen its shape is moved and
  changed as on a screenshot, and the shape that is clicked on has its strip marked; the bin
  at the right of the bottom row takes all notes away at once. **Save**, the blue button at
  the bottom of the side panel as for a screenshot,
  asks where to and writes what is left, with the notes drawn into the pictures, to a new
  file; the recording itself stays as it is, and stays open to be worked on further. **Crop**, beside the scissors, sets the frame that
  is kept of the pictures, and the button next to it plays a part faster or slower, from half
  to four times its pace. The button with the pointer shines a light on the mouse pointer in
  a part, or shows the picture larger around it. **Export**, beside Save, makes a GIF of what is left, or a
  smaller copy of it, or hands the picture on the screen to the editor as a screenshot. See
  [Screen recording](#screen-recording).
- **Backgrounds** — none, a solid colour, a gradient (linear, radial or conic) or an image,
  with presets for gradients and images.
- **Framing** — padding, corner radius, shadow, rotation, auto balance and fixed aspect
  ratios (1:1, 16:9, 4:3, 3:2, 21:9 and more).
- **Annotations** — pen, highlighter, text, line, arrow, rectangle, oval, censor and numbered
  markers, with undo and redo.
- **Bent arrows** — a selected arrow can be bent into a smooth curve. A faint round handle
  sits in the middle of a straight arrow; dragging it bends the arrow and leaves a bright
  handle where it was let go, with new faint handles halfway to each end. The bright handles
  pull the curve, as the points off the outline of a letter do: the curve does not run
  through them but towards them, and stays smooth however many there are. Dragging a faint
  handle adds one more bright handle there; a double-click on a bright handle takes it away.
  The head always points the way the curve runs into it. Each drag is one step that Undo
  takes back. A bent arrow moves, turns and is copied with its curve, and is kept bent in the
  history. Lines stay straight.
- **Censor strength** — with the censor tool the size slider sets how large the squares are;
  the squares show while the block is being drawn, as they come out.
  It acts on the blocks drawn next and on the block just drawn, so the strength can be set
  by eye; with the Select tool it acts on the selected block.
- **Text in a box** — a text has a frame with handles, shown when it is selected and while it
  is being written. A side makes the box wider or higher and a corner both; the lines are
  broken to fit the width, between words where they can be, and the letters keep their size.
  The box never gets lower than its lines. "Fit Box to Text" in the right-click menu lets the
  box follow the text again.
- **Look of a text** — the colour, the background, the outline and the font under the tools
  are those of the Text tool and of the text being written, which stays open while they are
  set, and the slider sets how large the letters are. With the Select tool they are shown for
  the selected text, show what that text has and change that text alone, not what the Text
  tool writes next.
- **Look of a selected object** — whatever a tool has drawn, selected with the Select tool,
  has the options of its own tool under the tools: the colour of a stroke of the pen or the
  highlighter, a line, an arrow, a rectangle, an oval or a marker, the fill of a rectangle
  or an oval, the fill and the border of a marker, and on the slider how thick its line is,
  how large the marker is or how large the squares of a censor block are. They show what
  the object has and change that object alone, one step back for each change; what the
  tools draw next stays as it was.
- **Copying an object** — with an object selected, Ctrl+C copies that object alone and
  Ctrl+V lays a copy of it on the sheet, a step away from the first, as an object of the
  same kind that can be edited further; each further Ctrl+V lays one more. A picture of
  the object goes to the clipboard as well, for other programs. With nothing selected, or
  only the screenshot itself, Ctrl+C copies the whole picture as the Copy button does. Once
  something else has been copied, here or in another program, Ctrl+V pastes that instead.
- **Turning objects** — every object but a numbered marker can stand at any angle: a
  rectangle (a square turned by 45° is a diamond), an oval, a censor block, a picture, a
  text, a line, an arrow and a stroke. The round handle above the frame of the selected
  object turns it about its middle, in whole degrees, or in steps of 15° with Shift held; the
  angle is shown while it turns. The frame and its handles turn with the object, which is
  still moved, resized and cropped along its own sides. "Reset Rotation" in the right-click
  menu sets a shape, a picture or a text upright again; a line or a stroke keeps no angle
  and is simply turned back. For a text an exact angle can be typed in its edit window
  (double-click the text). A picture is cropped standing upright and goes back to its angle
  when the crop is confirmed.
- **Pictures as objects** — every picture lies on the sheet as an object, the screenshot
  itself included. A picture from a file (the picture button under the tools, or the `I`
  key) or from the clipboard (Ctrl+V) is laid over what is open. A picture can be moved,
  made wider or taller by its sides, resized by its corners (which keep the proportions
  unless Shift is held) and cropped: a double-click opens its crop frame. A crop only hides
  the rest of the picture, so the frame can be widened again later. The screenshot itself
  moves only once it is selected, so that a stray drag does not shift it.
- **Crop** — the frame is moved by its corners, by any of its sides or as a whole, and can
  be pulled past the picture, which makes the sheet larger. With Shift held the frame is a
  square, with Alt it grows and shrinks about its middle, both ways at once, and with both
  it is a square about its middle; the keys can be pressed and let go while the frame is
  pulled, and work the same for a picture laid on the sheet. **Trim**, the button at the
  right of the reset button, pulls the frame in to what lies on the sheet and leaves out the
  bare sheet around it.
- **The sheet** — where the sheet is larger than the picture it is white, clear
  (see-through, shown chequered) or any colour, chosen on the bar under the picture; each
  change is a step that Undo takes back. A line, an arrow, a stroke or a shape drawn partly
  beside the picture makes the sheet larger, so that it shows whole, and one Undo takes back
  both.
- **Colours** — besides the colours under the tools, "Another colour" opens a colour picker:
  a square of shades, a strip of hues and the colour as `#RRGGBB`, which can be typed or
  pasted, with a button that copies it.
- **Cut Out** — the scissors button under the tools (or the `X` key): drag a band across the
  picture, or down it, and it is taken out and the rest joined. With Shift held the band goes
  the other way than the button that is chosen, also in the middle of a drag. Six buttons choose how the
  two edges look: joined with no trace, straight with a gap, torn, cut in teeth, wavy or
  frayed, the last four with a gap as well. Teeth and waves fit into each other across the
  gap, the upper part throws a soft shadow into it, and the sheet shows through it: its
  colour, or nothing when the sheet is clear. The picture remembers where it was cut: a
  later band across an earlier gap cuts the paper alone, so where two gaps cross the sheet
  is bare and no shadow falls. A band that reaches the end of the sheet leaves its shaped
  edge there, with its shadow under it. Shapes drawn over the picture are pulled together
  with it.
- **Zoom** — a picture opens at its real size, pixel for pixel, and is made smaller only
  when it does not fit into the window.
- **Text extraction** — reads the text in a picture (or in its cropped part) with the built-in
  Tesseract engine, in one language or several at once. Models for 123 languages are
  downloaded from inside the program, only the ones you ask for.
- **Code snippets** — a piece of code rendered as a picture, with syntax colours for C, C++,
  Rust, Python, JavaScript, TypeScript, Go, Java, Shell and JSON, and five colour themes.
- **History** — every picture you take, paste or open is kept as a project and written
  again a moment after you change it, with what is drawn on it and its background. The side
  panel shows the last ten to go from one to another with a click (under the pointer a row
  has a bin, which asks before it deletes the project); the History window
  (Ctrl+H) has them all, sorted by how long ago they were made, and deletes one or all of
  them. The newest 200 are kept, in `history` in the program's data folder (next to the
  language models, see below). A recording of the screen is in the history too, marked with
  a small ▶, from the moment it is made or opened: its project keeps what was done to it —
  the parts, the notes, the frame, the paces, what is made of the pointer — and where its file lies, so that it opens
  again as it was left. Beside a recording the side panel has the same list, and what the
  file of the recording is (its name, its folder, the size of its pictures, its length and
  how large it is): a click goes on to another recording or back to a picture, and Ctrl+H
  opens the History window over the recording. The buttons at the top of the panel are there
  beside a recording too: opening a file, a screenshot (at once or after some seconds),
  another recording of the screen and the menu, where only what lays a picture on the sheet
  is grey; what is opened or taken takes the place of the recording, whose project is written
  first. A recording made here lies in the folder of its project, as the picture of a
  screenshot does (**Save** asks where what is made of it goes, and offers the folder for
  videos): it is deleted with its project, also when the project is among the oldest beyond
  those that are kept. A recording opened from a file of its own stays where that file is and
  is not copied; deleting it from the history leaves the file alone, and a file that was
  moved or deleted cannot be opened from the history.
- **Export** — save as PNG, JPEG or WebP, or copy to the clipboard.

## Requirements

- Linux (X11 or Wayland), 64-bit — the program is developed and tested here. Screenshots go
  through the desktop portal, falling back to `gnome-screenshot`, `spectacle`, `grim` or
  `scrot` if one is installed. Recording the screen needs the screen-sharing portal and
  PipeWire (GNOME, KDE and most Wayland desktops have both); the program loads PipeWire
  when a recording starts and runs without it otherwise. The program also runs in the
  background with an icon in the tray: a click on it takes a screenshot (on GNOME one click
  opens the menu, and a double click or the middle button takes a screenshot), and its menu has what the screenshot menu of the
  window has (**Take a Screenshot**, the same with a delay of 3, 5 or 10 seconds,
  **Record the Screen…**), then **Open Skrinchik** and **Quit**. While the screen is recorded
  the icon gets a red dot, the menu starts with **Stop Recording**, and a click on the icon
  stops the recording; the window then comes back with the recording open (on Wayland with
  the activation token the tray gives for the click, without which the window stays
  minimised). `--delay <seconds>` and `--record` start the same from the command line. The icon is shown through StatusNotifierItem, which KDE,
  Xfce, Cinnamon and most Wayland bars have; GNOME needs the AppIndicator extension, and
  without it Preferences says so. **Start at Login** in Preferences writes
  `~/.config/autostart/skrinchik.desktop`, which starts only the tray icon; it is on by
  default where the desktop shows a tray when the program first starts, and off elsewhere.
  Turning it off ends the background process and takes the file away. In the Flatpak the
  desktop's Background portal writes that entry instead (it may ask once whether Skrinchik may
  run in the background), and the tray icon works the same.
- Windows 10 / 11, 64-bit — the program is built and its tests, text recognition included,
  are run by CI, and it is used on Windows 11. A screenshot opens the program's own picker
  over all the monitors, frozen: drag out an area, or choose one screen or a window, then
  press the round button (or Enter); Esc cancels. The picker starts with the area taken last,
  for as long as the program runs in the tray, and a drag with the right mouse button draws a
  new area from where it is pressed, over the one there is. The program also runs in
  the background with an icon in the tray: a click on it takes a screenshot, and its menu
  (the right button) has what the screenshot menu of the window has (**Take a Screenshot**,
  the same with a delay of 3, 5 or 10 seconds, **Record the Screen…**), then
  **Open Skrinchik** and **Quit**. While the screen is recorded the icon gets a red dot, the
  menu starts with **Stop Recording**, and a click on the icon stops the recording; the
  window then comes back with the recording open. From the main menu the program
  can start with Windows (on by default), take over the Print Screen key from the Snipping
  Tool, and hide its tray icon. A screenshot opens in the window that is open (see
  [One window](#one-window)). On Windows older than
  Windows 10 version 1903 the recognition engine cannot open the models from a user folder
  with letters outside the system's own code page in its name; point `SKRINCHIK_DATA_DIR`
  at a folder with a plain path there.
- macOS 12.3 and newer, Apple silicon and Intel — new: the
  program is built and its tests, text recognition included, are run by CI, but nobody has
  used it on a Mac yet. A screenshot opens the same picker as on Windows, over the one screen
  the mouse pointer is on: drag out an area, or choose the screen or a window. macOS has to
  allow it first, in System Settings → Privacy & Security → Screen Recording. The program
  also runs in the background with an icon in the menu bar, whose menu has **Take a
  Screenshot**, the same with a delay of 3, 5 or 10 seconds, **Record the Screen…**, **Open
  Skrinchik** and **Quit**. While the screen is recorded the icon is red, and the menu starts
  with **Stop Recording**.
  In Preferences **Start at Login** (on by default) keeps a launch agent in
  `~/Library/LaunchAgents`, **System-Wide Shortcut** (off by default) makes ⇧⌘2 take a
  screenshot from any program (a click on the keys there lets you press others: ⌘ or ⌃ with one
  more of ⌘ ⌃ ⌥ ⇧, or an F key), and **Hide Menu Bar Icon** leaves the program running without
  the icon. The window has the system's own frame: its three buttons at the left of the header
  and round corners; the green button makes the window as large as the screen allows. The shortcuts have ⌘ in place of
  Ctrl, and the program shows them so; the history is on ⌘Y, as ⌘H hides any program there.

## Installing on Linux

Download the file for your system from the
[releases page](https://github.com/alexeylovchikov/skrinchik/releases) (all are for 64-bit
x86 processors):

- `skrinchik-<version>-<release>.el10.x86_64.rpm` — RHEL 10 and compatible systems;
  `…el9.x86_64.rpm` — RHEL 9 and compatible. Install with `sudo dnf install ./<file>`.
- `skrinchik_<version>-<release>_amd64.deb` — Debian 12 and newer, Ubuntu 22.04 and newer.
  Install with `sudo apt install ./<file>`.
- `skrinchik-<version>-x86_64.AppImage` — one file for most other systems (glibc 2.28 or
  newer). Make it executable (`chmod +x <file>`) and start it; nothing is installed.
- `skrinchik-<version>-x86_64.flatpak` — for any system with Flatpak. Install with
  `flatpak install --user ./<file>`, which also fetches the freedesktop runtime from Flathub
  (add Flathub first if it is not there:
  `flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo`),
  start it from the applications menu or with `flatpak run io.github.alexeylovchikov.Skrinchik`,
  and remove it with `flatpak uninstall io.github.alexeylovchikov.Skrinchik`. A newer version is
  installed the same way, from its file.

The RPM and deb packages put the program into the applications menu with its icon and add it
to "Open With" for pictures; remove them with `dnf remove skrinchik` or `apt remove skrinchik`.
`SHA256SUMS.txt` on the same page holds the checksums of the files (`sha256sum <file>` prints
the one to compare). Language models for text recognition are not in the packages: the
program downloads the ones you ask for (see [Text extraction](#text-extraction)).

The packages are new. Each is built on the oldest system it is for (RHEL 9, RHEL 10,
Ubuntu 22.04, and RHEL 8 for the AppImage) and checked there as far as installing it and
finding every library the program is linked with; none has been in daily use yet.

## Installing on Windows

Download one of the two files of the latest version from the
[releases page](https://github.com/alexeylovchikov/skrinchik/releases):

- `skrinchik-<version>-windows-x64.msi` is the installer. It puts the program into
  `C:\Program Files\Skrinchik` for all users (Windows asks for administrator rights) and adds
  it to the Start menu. It has no pages to click through. A newer version replaces the
  installed one; to remove the program use Settings → Apps. Silent install:
  `msiexec /i skrinchik-<version>-windows-x64.msi /qn`.
- `skrinchik-<version>-windows-x64.zip` is the program without installing: unpack it anywhere
  and start `skrinchik.exe`. No administrator rights are needed.

The files are not signed, so Windows SmartScreen may warn before the first start: choose
*More info → Run anyway*. `SHA256SUMS.txt` on the same page holds the checksums of the files
(`Get-FileHash <file>` in PowerShell prints the one to compare). Nothing else has to be
installed. Language models for text recognition are not in the packages: the program
downloads the ones you ask for (see [Text extraction](#text-extraction)).

These packages are built and checked by a GitHub workflow, and the installer is used on
Windows 11, updates included.

## Installing on macOS

Download `skrinchik-<version>-macos-universal.dmg` from the
[releases page](https://github.com/alexeylovchikov/skrinchik/releases), open it and drag
Skrinchik into Applications. It is one file for Apple silicon and Intel.

Finder offers Skrinchik for PNG, JPEG, WebP, GIF, BMP and TIFF pictures under *Open With*, and
pictures can be dropped on its icon. It never makes itself the program that opens them by a
double click. Several pictures opened at once go to the same window one after another, and all
of them are in the history.

The application is not signed with an Apple certificate and not notarised, so macOS refuses
the first start. Allow it in System Settings → Privacy & Security → *Open Anyway*. For the
same reason macOS may ask for the Screen Recording permission again after an update. A newer
version is installed the same way, from its file.

## Build and run

You need:

- a Rust toolchain, version 1.95 or newer (what egui 0.38 asks for);
- [CMake](https://cmake.org/) and a C++17 compiler (GCC, Clang or MSVC): the text recognition
  engine, Tesseract, and the Leptonica library it uses are compiled from source and linked
  into the program;
- network access for the first build, which downloads those two sources.

```bash
cargo run --release                          # or: cargo run --release -- path/to/picture.png
cargo test
```

The first build takes several minutes longer than the following ones, because it compiles
Tesseract. The compiled libraries are kept in a per-user folder and reused: `~/.tesseract-rs`
on Linux, `~/Library/Application Support/tesseract-rs` on macOS, `%APPDATA%\tesseract-rs` on
Windows (set `TESSERACT_RS_CACHE_DIR` to choose another one). No language models are
downloaded during the build.

### Installing a build of your own on Linux

To get a program you built yourself into the applications menu with its icon (on Wayland this
is also what gives the window its icon; the packages do the same):

```bash
cargo build --release
install -Dm755 target/release/skrinchik ~/.local/bin/skrinchik
install -Dm644 packaging/linux/skrinchik.desktop ~/.local/share/applications/skrinchik.desktop
install -Dm644 assets/icon/skrinchik.svg ~/.local/share/icons/hicolor/scalable/apps/skrinchik.svg
```

`~/.local/bin` has to be on the `PATH`.

## Making a release

```bash
make release-mac                 # next patch version; BUMP=minor, major or x.y.z for another
```

A release is made on a Mac, because the macOS application is always built there. `make
release-mac` runs on `main`, once CI has passed there for Linux and Windows. It makes the new
version, pushes it with its tag, builds the `.dmg` and checks it (`packaging/check-macos.sh`:
both architectures, the signature, the version, the libraries, and the program started for a
picture of its window), waits for the other packages from GitHub, and publishes them all
together with `SHA256SUMS.txt` as one GitHub release, with the changelog section as its
description (`packaging/publish-from-mac.sh`). Nothing is published when a package is missing.
If it stops after the push, `make publish-mac` repeats what is left. It needs
[gh](https://cli.github.com) signed in, Claude Code, CMake and rustup with the targets
`aarch64-apple-darwin` and `x86_64-apple-darwin`; a rustup kept apart from another Rust is
looked for in `~/.cache/skrinchik-rust` (or in the folder `SKRINCHIK_RUST` names).

The first step is also there on its own: `make release-all` (`packaging/release.sh`) needs a
clean working tree. It raises the version
in `Cargo.toml` and `Cargo.lock` (the release number of the packages starts again at 1), has [Claude Code](https://claude.com/claude-code) write the
section of that version in [CHANGELOG.md](CHANGELOG.md) from the commits made since the last
release (the rules are in `.claude/skills/changelog/SKILL.md`), commits these and tags the
commit `v<version>`. It pushes nothing. To release the version that is already in
`Cargo.toml`, name it: `make release-all BUMP=0.1.0`. `make changelog` only updates the
changelog, and `make` lists the other commands. If the dependencies have changed, write the
list of their licences again before the release: `make notices`.

The pushed tag starts [`.github/workflows/release.yml`](.github/workflows/release.yml), which
builds the packages for Windows and Linux and keeps them with the run; it publishes nothing.
What it builds:

- the RPM packages for RHEL 9 and 10 (`packaging/build-rpm.sh`, described in
  `packaging/rpm/skrinchik.spec`), each in a container of that system;
- the Debian and Ubuntu package (`packaging/build-deb.sh`, described in
  `packaging/deb/control`), in an Ubuntu 22.04 container;
- the AppImage (`packaging/build-appimage.sh`), compiled in a RHEL 8 container so that it
  also starts on older systems;
- the Flatpak (`packaging/build-flatpak.sh`, described in
  `packaging/flatpak/io.github.alexeylovchikov.Skrinchik.yml`), built by flatpak-builder in
  Flathub's build image on the freedesktop 26.08 runtime;
- `skrinchik.exe`, compiled on Windows and packed into the installer and the zip
  (`packaging/build-windows.sh`, with [wixl](https://wiki.gnome.org/msitools) on Linux; the
  installer is described in `packaging/windows/skrinchik.wxs`).

The macOS application for Apple silicon and Intel in a `.dmg` (`packaging/build-macos.sh`,
with `packaging/macos/Info.plist`) is not among them. It is signed "ad hoc" only.

To get these packages without a release, start the workflow by hand: Actions →
Release → Run workflow. They are then kept with that run as the artifacts `package-…`.

The Linux packages can also be built on your own computer, into `dist/`: `make dist` builds
the RHEL 10 package right here (`make rpm-el10`, on RHEL 10) and the RHEL 9 package, the deb
and the AppImage in containers (`make rpm-el9`, `make deb`, `make appimage`), which needs
podman or docker. `make rpm-el8` builds one package for RHEL 8 that also installs on 9 and
10. `make flatpak` builds the Flatpak with flatpak-builder if it is installed, and in Flathub's
build image otherwise; it first writes `packaging/flatpak/cargo-sources.json` from
`Cargo.lock` (Python 3 with `venv`), so that the build itself downloads no crates.
The first build for each system downloads a Rust toolchain into its container image and
compiles Tesseract, so it takes a while; what was compiled is kept under `target/`. The RPM
and deb packages carry a release number after the version (`-1`), written in the spec:
`make bump-release` raises it to pack the same version again, and a new version starts it
again at 1. With a `skrinchik.exe` built on Windows at hand,
`make windows EXE=path/to/skrinchik.exe` packs it on Linux into `dist/`. `make macos` builds the
`.dmg` and checks it, on a Mac only.

## Text extraction

The scan button under the picture reads its text. The engine is part of the program; what it
needs in addition is a model for every language it should read. Open **Recognition Languages**
from the program menu (or from the result dialog) to download, tick or delete models. The
first time you extract text with no model on the computer, that window opens by itself.

- Models come from the [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast)
  collection of the Tesseract project, between 0.4 and 12 MB each. A download is checked
  against a checksum before it is used.
- They are kept per user: in `~/.local/share/skrinchik/tessdata` on Linux (or under
  `$XDG_DATA_HOME`), `~/Library/Application Support/Skrinchik/tessdata` on macOS and
  `%LOCALAPPDATA%\Skrinchik\tessdata` on Windows. Set `SKRINCHIK_DATA_DIR` to keep them
  somewhere else.
- The ticked languages are remembered between runs. Tick only the languages a picture is
  written in: every extra one makes reading slower and a little less exact.

## Screen recording

![A recording open in the window, with the list of Export over it: a frame to the editor, a GIF at four sizes, a smaller copy at three](docs/recording-export.png)

The screen is recorded as H.264 video in an MP4 file, which plays
everywhere. On Linux the pictures come from the system through the screen-sharing portal and
PipeWire, so it works on Wayland. Where the system can tell of the mouse pointer beside the
pictures (GNOME does; other desktops were not tried), Skrinchik draws the pointer into them itself and writes down
where it is in every picture, which is what the light on the pointer and the larger picture
around it are made from afterwards (see below); where it cannot, the system draws the
pointer into the pictures, and nothing more can be made of it. A screen larger than
3840×2160 is recorded at half its size.

On Windows the pictures come through Windows.Graphics.Capture, which takes Windows 10
version 1903 or later. **Record the Screen…** asks what to record, much as the system's own
dialog does on Linux, in two tabs: **Entire Screen**, which comes first, shows every screen
as a small picture of what is on it, with its number and size, the main screen chosen; and
**Application Window** lists the open windows with their icons and sizes (minimised ones and
the program's own are left out). A click chooses one, and **Record** starts the recording
(or a double click, or Enter). Under the lists the dialog says what sound goes into the
recording, which is set in Preferences. Skrinchik's window is in none of the pictures, also when it is opened again for
its Stop button while a whole screen is recorded. From Windows 10 version 2004 on the system
leaves the mouse pointer out of the pictures, and Skrinchik draws it itself and knows where
it is, as on GNOME; on an older Windows the system draws it. Windows 10 puts a yellow frame
around what is recorded; Windows 11 does not. A window that is closed ends its recording; a
window that is minimised stands still in it until it is shown again. A recording is stopped
with a click on the tray icon, which has a red dot for as long as the screen is recorded, or
with **Stop Recording** in its menu; the time and **Stop** are also in Skrinchik's window,
which is opened again from the task bar (the only way when the tray icon is hidden in
Preferences).

On macOS the pictures come through ScreenCaptureKit, once Screen Recording is allowed in
System Settings. **Record the Screen…** asks what to record as on Windows, and the program's
window is in none of the pictures of a screen. Skrinchik draws the mouse pointer itself and
knows where it is, unless the system does not say what the pointer looks like. A window that
changes its size is fitted into the size it had when the recording began. A recording is
stopped with **Stop Recording** in the menu of the icon in the menu bar, which is red for as
long as the screen is recorded, with **Stop** in Skrinchik's window, or where the system
itself shows in the menu bar that the screen is being recorded. Recordings go to Movies when
they are not kept in the history.

**Sound**. The sound is set in **Preferences**, under **Screen Recording**, with
two switches that are both on unless turned off: **Sound of the Computer** and
**Microphone**. What is on goes into every recording beside the pictures, both mixed into
one sound. The sound of the computer is what plays through the device the system plays sound
through when the recording starts. When **Microphone** is on, the microphones of the
computer are listed under it: **Default Microphone**, which is the one the system listens with
when the recording starts, and each microphone by its name; a click chooses one, and the
choice is kept. A chosen microphone that is not there any more (unplugged, turned off) is
replaced by the default one. Under the list a wave shows what the chosen microphone hears
at that moment, to check it before recording: a bar for each thirtieth of a second, as tall
as the sound was loud, the newest at the right; if the microphone cannot be opened, the
reason is written there instead. Nothing of what it hears is kept, and it is listened to
only while Preferences are open and the switch is on. A device that is changed while the
screen is recorded is not followed. On Windows the sound is read through WASAPI; on macOS
the sound of the computer comes through ScreenCaptureKit, which takes macOS 13 or later, and
the system asks before the microphone is heard for the first time; on Linux
through the sound server of the desktop (PipeWire, or PulseAudio), by way of the PulseAudio
library, which the program loads when it needs it: without it, or without a sound server,
the list of microphones is empty and the screen is recorded without sound, as the window
then says. The screen-sharing dialog of Linux asks only what to share; the sound is always
as Preferences say.
If one of them cannot be opened, the screen is recorded without it, and the window says so
while the recording goes on and once more when it is saved. The sound is packed with Opus
(96 kbit/s, 48 kHz, stereo), whose library is built into the program: Opus is free of
patent fees, so nothing is downloaded for it. Web browsers and most players of today play
such a file; an old player may show the pictures without the sound.

In the editor a recording with sound has one more lane under its time line, with the wave
of the sound: a bar every few points, as tall as the sound there is loud. The wave is purple
where the sound is heard in what is saved, and grey where it is not: in what is cut out, and
in what is muted. A click on the wave sends the recording there, as on the times above, and
chooses the piece of the sound there.

The sound has pieces of its own, apart from the parts of the pictures: with a piece of the
sound chosen, the scissors (**S**) cut the sound in two where the recording stands, and
leave the pictures whole. A piece is muted with **M** (which also lets it be heard again)
or with the bin (**Delete**); **M** with no piece of the sound chosen mutes the one the
recording stands in. A muted piece lies darker in its lane, with its wave low and grey and a crossed-out
speaker on it. A cut between two pieces is dragged along the lane; the start and the end of
the sound stay with the recording. The button with the speaker in the row under the time
line (shown only for a recording with sound) opens a list: **Mute This Piece**, **Cut the
Sound in Two Here**, and **No Sound in the Whole Recording**, which saves the recording with
no sound track at all. Muting is tied to the times of the recording, not to its parts: when
the pictures are cut or played at another pace afterwards, the silence stays with the sound
it covered, also in a part at another pace. The sound fades out over a few thousandths of a
second before a muted piece and comes back the same way after it, so that no click is heard.
All of it is a step that **Undo** goes back on, and is kept with the recording in the history.

A voice can be said anew over a piece of the sound, when it was recorded badly or has to be
said otherwise: **Record a New Voice Over This Piece** in the list of the speaker, or **V**,
does it for the piece that is chosen, or else for the one the recording stands in (cut the
piece out with the scissors first). A count of three is shown over the picture while the
microphone is opened (the one chosen in Preferences for recordings, or the system's own);
then the piece plays from its start as it was recorded, at its own pace and with what is cut
out of it, so that what is said lies under the pictures it is said over, and its own sound is
not heard. What the microphone hears is taken until the piece ends, or until **Space** (or
the play button) stops it: the rest of the piece is silent then. **Esc** gives it up at any
moment, also during the count, and so does the button in place of Save. The new voice takes
the place of the sound of the piece, in the window and in what is saved: the piece lies brown
in its lane with the wave of the voice in orange and a microphone on it. Like muting, the voice
stays at the times it was said at: cut the pictures afterwards, or play its part at another
pace, and it goes with them (at 2× it is heard twice as fast, in its own tone); cut the piece
of the sound in two and both halves keep their part of it; mute a half and only the other
is heard. **Remove the New Voice** in the same list brings back the sound that was recorded,
and **Undo** and **Redo** go back and forth over a voice as over any other change. The voice
is kept in the recording's project in the history, packed with Opus. Only a recording that
has sound can have a voice said anew: one recorded without sound has no lane for it yet.

The sound plays along with the pictures, through the device the system plays sound through, and
passes over what is cut out as the pictures do, and is silent where it is muted. **Save** and a **smaller copy** keep the
sound of the parts that are left, each beside its pictures. The sound of a part played at
another pace is played at that pace too, in the window as in the saved file, and keeps its
tone: a voice at 2× speaks twice as fast but not higher, at 0.5× twice as slowly but not
lower. It is made anew from short pieces of the sound laid closer together or further apart
(the way known as WSOLA), so a voice keeps its tone but is not as clean as it was: at 4×
it is hurried, at 0.5× a long note may sound a little rough. A GIF has no sound.

**The video codec is not part of Skrinchik.** H.264 is covered by patents, and whoever hands out
an encoder answers for them. So the program has no encoder of its own: on the first recording
it asks to download the OpenH264 library from Cisco's server (about 0.6 MB, 0.5 MB on Windows and macOS), checks it
against the checksum Cisco published and keeps it in `codecs` in its data folder
(`~/.local/share/skrinchik`, `%LOCALAPPDATA%\Skrinchik` on Windows, `~/Library/Application Support/Skrinchik` on macOS). Cisco pays the patent fees for the library it hands out
itself, on the terms of its licence, which the program shows before the download and in
**Preferences → Screen Recording**; the same place turns the codec off (removes it) and on
again. Those terms cover personal use and other uses without remuneration: read them before
using recordings commercially.

OpenH264 Video Codec provided by Cisco Systems, Inc.

While it goes on, a recording is written in pieces that each play on their own, and is put
into the usual layout when it ends, so a file left by a crash or a power cut is not lost.

The program plays its own recordings, with the same library. It is not a player for other
video: a file is opened only if it is laid out as the recordings are, with one H.264 video
track, no sound or one Opus sound track, and the pictures stored in the order they are shown. A recording is shown
no larger than it was recorded, and a large one no larger than the window has room for; on
a computer too slow for it, it plays slower rather than in jumps.

Cutting parts off or out of a recording copies the pictures that are kept as they are, so
nothing is lost and it takes a moment. A picture can only be shown with the ones before it,
back to the last picture that is whole in itself (there is one about every two seconds), so
a part that is to start between two of those has its first pictures, up to the next whole
one, encoded anew — about two seconds of it at most; the rest is still a copy. Each part
starts and ends at the very pictures that were chosen. While the cut is tried out in the
window, a heavy recording may stand still for a moment where a piece is passed over; the
file that is saved plays through.

The time line shows the whole recording at first. Drawn longer — with the magnifying
glasses at the right of the bottom row, twice as long with each click, or with Ctrl and the
wheel (or two fingers moved apart) around the time under the pointer — it shows a part of
it, at most so much longer that every picture of the recording has a small mark of its own
on the line, twelve points from the next: an end of a part or of a note is then set to the
very picture. A bar under the line shows which part of it is in sight and moves it, and so
does the wheel over the line; a strip or the recording itself that is dragged to an end of
what is in sight moves the line on. While the recording plays, the line turns to the next
page when the recording leaves what is in sight, and it goes to where the recording is
sent with a key; moved away by hand, it stays where it was put. How long the line is drawn
is not kept with the recording.

A note drawn over a recording is one shape, seen from the start of its strip to the end of
it. Any number of notes may be seen at once: two strips in one row never overlap, so a note
that is to be seen together with another has its strip in another row (a new note takes the
lowest row that is free, and a strip dragged above the top row makes a new one). The rows
only keep the strips apart: what was drawn later lies over what was drawn before, as on a
screenshot, and Ctrl+] and Ctrl+[ change that. A numbered mark keeps its number, which is
its place among all the marks of the recording, also while the marks before it are not on
the screen. To change a note for a part of its time only, cut its strip in two there and
change one half. The notes are drawn into
the pictures only when the file is saved, and what is in the pictures cannot be taken off
them again, so the recording that was opened is the one to keep for another go; the saved
file, opened, has no notes to move. Under a note, and from its end up to the next picture
that is whole in itself, the pictures are encoded anew (a note of three seconds costs about
five seconds of that); the rest of the recording is still copied as it is. A censor block
(8) hides what is under it in every picture it is seen on, as it plays: each of its squares
is the mean colour of what the recording shows under it at that moment, and what was drawn
before the block is hidden too, as on a screenshot; it can be turned and resized like any
other note, and the size slider sets how large its squares are. Healing needs a still
picture under it and is left out over a recording, and so are inserted images and cutting a
band out; the highlighter lays its colour over the picture and does not darken it as on a
screenshot. While a recording is open, S, I and O are its own keys, so the Select and Oval
tools are taken with 0 and 6.

**Crop** sets one frame for the whole recording, with the frame a screenshot is cropped
with: drag its corners and sides, or draw a new one, and take it with Enter or **Confirm**
(Esc leaves the frame as it was). The frame keeps inside the picture, on even pixels, and is
no smaller than 32 by 32. The window then shows what is in the frame, the notes stay where
they were drawn, and Ctrl+Z goes back on the frame as on a cut. A recording saved with a
frame has every picture encoded anew.

The **pace** of a part is set with the button that shows it (1× as recorded): of the part
that is chosen, or else of the one the recording stands in, at 0.5×, 0.75×, 1×, 1.5×, 2× or
4×. Cut the recording in two with the scissors to give a stretch of it a pace of its own. The
window plays each part at its pace, and its strip shows the pace and how long the part takes
then; the times along the line and the clock stay those of the recording as it was made. A
note over a faster part is seen for as much less time. Saving gives the pictures other times
and changes nothing else in them, so they are still copied as they are: a part at 4× that
was recorded with thirty pictures a second has a hundred and twenty a second in the file,
and a player shows as many of them as it has time for.

The button with the **pointer** sets what is made of the mouse pointer in the part that is
chosen, or else in the one the recording stands in; its list stays open, for both things can
be set. **Highlight the Pointer** shines a soft yellow light on it. **Zoom** shows the
picture 1.5, 2 or 3 times larger around it: the picture gets larger over the first half
second of the part and smaller again over the last, and in between follows the pointer
without shaking with every move of the hand, never showing anything outside the frame that
is kept. Two parts in a row that are both shown larger stay large from one into the other.
Cut the recording in two with the scissors to do this to a stretch of it; the strip of a
part shows a sign for it. What is drawn over the recording is in the picture: it stays on
what it was drawn on, is larger where the picture is and moves with it, and what is drawn
while the picture is shown larger is as large as it looks then (so it is smaller, with
finer lines, once the picture is its own size again). The window shows all of it as it will be saved, and
**Save**, a GIF, a smaller copy and the frame for the editor come out the same; only the
pictures of such a part are encoded anew, and a picture that stands still while it gets
larger is written once for each thirtieth of a second of that. All of this needs a
recording that says where its pointer is: one made with this version or a later one, on a
system that tells of the pointer beside the pictures. In any other recording the button is
grey. Clicks are not shown: the system does not tell of them. A file made by **Save** has
the pointer and what was made of it in its pictures, and does not say where the pointer is.

**Export** makes other things of the recording as it is in the window, with what is cut out
left out, the notes drawn in, the pictures cut to the frame, the parts at their pace and the
pointer as it is shown,
whether or not that was saved; the recording stays open and is not changed. The same list
opens the file in another program and shows it in its folder. For a GIF or a smaller copy
it is asked where the file goes, as for **Save**, with a name beside the recording offered. A **GIF** is as large as the
recording or at three quarters, a half or a third of its size. It has at most ten pictures a
second, and a picture of it only when something on the screen changed, holding only what
changed; each picture has 256 colours of its own, chosen for what it holds, so smooth
gradients show bands. It plays over and over. A GIF packs without loss, so a busy recording
makes a large one: a smaller size is the way to a smaller file. A **smaller copy** is the
recording with its pictures made smaller, offered a name after it and its size; every picture is
encoded anew, which takes longer than saving does. **Frame to
the Editor** takes the picture on the screen, as large as it was recorded and with the notes
that are on it drawn in, and opens it as a screenshot; it takes the place of the recording in
the window, and the recording is one click away in the history, as it was left.

**Save** asks where to and under which name, offering the folder of the recording (the
folder for videos when the recording lies in the history) and the name of the recording
itself, which says when it was made (`Recording 2026-12-08-09-45-55`, as a screenshot is
`Screenshot 2026-12-08-10-07-30`), and writes what is left to that file; a recording nothing was done to is written as it is. The recording stays open as it is, with its steps back, so that
another file can be made of it after a change. What is done to a recording is not lost when
it is closed without saving: it is kept with the recording in the history (see History
above) and is there when the recording is opened again, from the history or from its file.
The times, the notes and the frame are those of this file: a file of the same name with
another length or other pictures is opened as it is.

## Keyboard shortcuts

| Action | Shortcut |
|---|---|
| Open image | Ctrl+O |
| Paste a picture: the first is opened, the next ones are laid over it | Ctrl+V |
| Paste a picture in place of the open one | Ctrl+Shift+V |
| Insert a picture as an object | I |
| Crop a picture on the sheet | double-click |
| Cut a band out | X |
| Take a screenshot | Ctrl+A |
| Screenshot picker: a new area over the one there is | drag with the right mouse button |
| Code snippet | Ctrl+P |
| History | Ctrl+H (⌘Y on macOS) |
| Save | Ctrl+S |
| Copy picture | Ctrl+C |
| Copy the selected object / lay a copy of it on the sheet | Ctrl+C / Ctrl+V |
| Undo / redo | Ctrl+Z / Ctrl+Shift+Z |
| Crop / reset crop | Ctrl+R / Ctrl+Shift+R |
| Crop frame: a square / about its middle | hold Shift / Alt |
| Cut Out: a band the other way | hold Shift |
| Zoom in / out / reset | Ctrl++ / Ctrl+− / Ctrl+0 |
| Quit | Ctrl+Q |

The full list is in the program: menu → Keyboard Shortcuts.

What changed from version to version is in the program too: menu → Changelog.

## Updates

Once a day, when it starts, the program asks GitHub whether a newer version is out, without
signing in and without sending anything about you; **Check for Updates** in Preferences turns
that off. When there is one, a notice says so and the line **Check for Updates…** of the menu
becomes **Update to …**: its window shows what is new. On Windows, when the program was
installed from the MSI, **Install** downloads the new installer, checks it against the
release's `SHA256SUMS.txt` and installs it: Windows asks to allow it, Skrinchik closes, and
starts again updated. On RHEL 9 and 10 and the systems built like them, when the program was
installed from the RPM, **Install** downloads the new RPM, checks it the same way and
installs it with `dnf` without questions; the system asks for your password, and
**Restart Skrinchik** starts the new version. Save or copy the open picture first.
Everywhere else the window leads to the release page.

## One window

When the program is started while a window of it is open — a screenshot from a keyboard
shortcut or the tray, a picture opened from the file manager, or the program started from
the menu — what it was started for goes to the open window, which comes to the front, and no
new window opens: earlier pictures stay one click away in the history. **Open in One Window**
in Preferences turns this off, and then every start opens a window of its own. While the open
window records the screen, counts down to a screenshot or writes a recording, a picture or a
screenshot opens in a new window as before; `--new-window` always starts one.

The open window listens on a port of this computer only (127.0.0.1) and writes it, with a
secret made up for it, into the file `instance` in the program's data folder, readable by the
user alone; a program started later reads it, says the secret and what it wants, and waits up
to three seconds for the window to take it on. Some desktops (GNOME on Wayland among them) do
not let a program bring its window to the front by itself: there the window may only blink in
the panel.

A window that was maximised when the program closed opens maximised next time, and one that
was not opens at its usual size. A window closed while minimised opens as it was before it was
minimised, never minimised: a program started that way would look as if it had not started.
Whether it was maximised is kept as `window_maximized` in `settings.txt`.

## Interface language

The interface is in English, Russian and Kazakh. At its first start the program takes the
language of the system when that is one of the three, and English otherwise; **Language** in
Preferences changes it at once, with no restart. `SKRINCHIK_LANG=ru` (or `en`, `kk`) sets the
language for one run. The changelog is written in English only.

The translations are in `src/i18n_text.rs`, a line for each text: the English one as it is
written in the code, then the Russian and the Kazakh one. The tests fail when a text shown
with `tr("…")` has no line there, when a line is left over, or when a translation has a
letter the program's fonts cannot draw.

## Origin

Skrinchik is inspired by [Gradia](https://github.com/AlexanderVanhee/Gradia) by Alexander
Vanhee, a screenshot beautifier for the GNOME desktop written in Python and GTK and released
under GPL-3.0. Skrinchik follows Gradia's feature set and window layout and implements them
anew in Rust, so that the program also runs outside GNOME; it is released under the same
licence. It uses none of Gradia's images, icons or fonts: the sample picture and the
background presets are drawn in code.

A large part of the code was written with AI coding assistants, under the author's direction
and review. The application icon was drafted by an AI assistant as well.

## Licence

Copyright (C) 2026 Alexey Lovchikov

Skrinchik is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3 of
the License, or (at your option) any later version. The full text is in [LICENSE](LICENSE).

Skrinchik is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
See the GNU General Public License for more details.

The program file also contains open-source libraries and fonts under their own licences:

- [Inter](https://github.com/rsms/inter) font, SIL Open Font License 1.1
  (see `assets/fonts/LICENSE.txt`).
- [DejaVu Sans Mono](https://dejavu-fonts.github.io) font, under the Bitstream Vera and Arev
  font licences (see `assets/fonts/LICENSE-DejaVu.txt`).
- [Phosphor Icons](https://phosphoricons.com/) through the `egui-phosphor` crate.
- [Tesseract OCR](https://github.com/tesseract-ocr/tesseract) (Apache License 2.0) and
  [Leptonica](https://github.com/DanBloomberg/leptonica) (BSD 2-Clause), compiled into the
  program through the [`tesseract-rs`](https://github.com/cafercangundogdu/tesseract-rs) crate.
  The language models are not part of the program; they are downloaded on request from
  [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast) (Apache License 2.0).
- The H.264 codec for screen recordings is not part of the program either: it is
  [OpenH264](https://www.openh264.org/), downloaded from Cisco on request under
  [Cisco's licence for it](assets/licenses/OpenH264-BINARY-LICENSE.txt). OpenH264 Video
  Codec provided by Cisco Systems, Inc.

The full list with the licence texts is in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md);
the Windows packages carry it and `LICENSE` next to the program.

## Trademarks

Gradia, GNOME, Tesseract, Windows, Linux, macOS and other names mentioned here or in the
program belong to their owners. They are used only to say what the program works with or was
inspired by. Skrinchik is not affiliated with, sponsored or endorsed by any of these
companies or projects.

## Support

If the program is useful to you, you can support its development on
[Ko-fi](https://ko-fi.com/alexeylovchikov).
