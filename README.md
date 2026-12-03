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
[![Support on Ko-fi](https://img.shields.io/badge/Ko--fi-support-ff5e5b?logo=ko-fi&logoColor=white)](https://ko-fi.com/alexeylovchikov)

</div>

Skrinchik takes a screenshot or any other picture and makes it presentable: a solid,
gradient or image background behind it, padding around it, rounded corners and a shadow.
You can draw on it, crop it, and save or copy the result. It is written in Rust with
[egui](https://github.com/emilk/egui).

The name is the Russian diminutive of "screenshot".

![The main window with a gradient background](docs/screenshot.png)

| Annotations | Crop | Code snippet |
|---|---|---|
| ![A pen stroke, an arrow, a rectangle and a numbered marker on a picture](docs/annotations.png) | ![The crop frame with its size](docs/crop.png) | ![The code snippet window with a C example](docs/snippet.png) |

## What it does

- **Sources** — open a file, paste from the clipboard, drag and drop, or take a screenshot.
- **Backgrounds** — none, a solid colour, a gradient (linear, radial or conic) or an image,
  with presets for gradients and images.
- **Framing** — padding, corner radius, shadow, rotation, auto balance and fixed aspect
  ratios (1:1, 16:9, 4:3, 3:2, 21:9 and more).
- **Annotations** — pen, highlighter, text, line, arrow, rectangle, oval, censor and numbered
  markers, with undo and redo.
- **Crop and zoom.**
- **Code snippets** — a piece of code rendered as a picture, with syntax colours for C, C++,
  Rust, Python, JavaScript, TypeScript, Go, Java, Shell and JSON, and five colour themes.
- **Text extraction** — reads the text of the picture with Tesseract OCR, if the `tesseract`
  command is installed on the computer.
- **Export** — save as PNG, JPEG or WebP, or copy to the clipboard.

## Requirements

- Linux (X11 or Wayland), 64-bit — the program is developed and tested here. Screenshots go
  through the desktop portal, falling back to `gnome-screenshot`, `spectacle`, `grim` or
  `scrot` if one is installed.
- Windows 10 / 11, 64-bit — the program is built and its tests are run by CI, but it has not
  been tried on a real Windows computer yet.
- macOS — not supported for now: the code is there, but it is neither built nor tested.

## Build and run

You need a Rust toolchain that supports edition 2024 (Rust 1.85 or newer).

```bash
cargo run --release                          # or: cargo run --release -- path/to/picture.png
cargo test
```

### Installing on Linux

To get the program into the applications menu with its icon (on Wayland this is also what
gives the window its icon):

```bash
cargo build --release
install -Dm755 target/release/skrinchik ~/.local/bin/skrinchik
install -Dm644 packaging/linux/skrinchik.desktop ~/.local/share/applications/skrinchik.desktop
install -Dm644 assets/icon/skrinchik.svg ~/.local/share/icons/hicolor/scalable/apps/skrinchik.svg
```

`~/.local/bin` has to be on the `PATH`.

## Keyboard shortcuts

| Action | Shortcut |
|---|---|
| Open image | Ctrl+O |
| Paste image | Ctrl+V |
| Take a screenshot | Ctrl+A |
| Code snippet | Ctrl+P |
| Save | Ctrl+S |
| Copy picture | Ctrl+C |
| Undo / redo | Ctrl+Z / Ctrl+Shift+Z |
| Crop / reset crop | Ctrl+R / Ctrl+Shift+R |
| Zoom in / out / reset | Ctrl++ / Ctrl+− / Ctrl+0 |
| Quit | Ctrl+Q |

The full list is in the program: menu → Keyboard Shortcuts.

## Origin

Skrinchik is inspired by [Gradia](https://github.com/AlexanderVanhee/Gradia) by Alexander
Vanhee, a screenshot beautifier for the GNOME desktop written in Python and GTK and released
under GPL-3.0. Skrinchik follows Gradia's feature set and window layout and implements them
anew in Rust, so that the program also runs outside GNOME. It uses none of Gradia's images,
icons or fonts: the sample picture and the background presets are drawn in code.

A large part of the code was written with AI coding assistants, under the author's direction
and review. The application icon was drafted by an AI assistant as well.

## Licence

A licence for Skrinchik has not been chosen yet. Until one is added to this repository, the
usual copyright rules apply.

The program file contains open-source libraries and fonts under their own licences:

- [Inter](https://github.com/rsms/inter) font, SIL Open Font License 1.1
  (see `assets/fonts/LICENSE.txt`).
- DejaVu Sans Mono font.
- [Phosphor Icons](https://phosphoricons.com/) through the `egui-phosphor` crate.

The software is provided "as is", without warranty of any kind.

## Trademarks

Gradia, GNOME, Tesseract, Windows, Linux, macOS and other names mentioned here or in the
program belong to their owners. They are used only to say what the program works with or was
inspired by. Skrinchik is not affiliated with, sponsored or endorsed by any of these
companies or projects.

## Support

If the program is useful to you, you can support its development on
[Ko-fi](https://ko-fi.com/alexeylovchikov).
