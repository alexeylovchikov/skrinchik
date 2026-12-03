<img src="assets/icon/skrinchik.svg" width="96" alt="Skrinchik icon">

# Skrinchik

A cross-platform desktop app that makes screenshots presentable: put a picture on a
background, add padding, rounded corners and a shadow, annotate it, and export the result.

![Skrinchik window with a gradient background](docs/screenshot.png)

## Features

- **Sources:** open a file, paste from the clipboard, drag and drop, or take a screenshot.
- **Backgrounds:** none, solid colour, gradient (linear, radial, conic) or image, with presets.
- **Framing:** padding, corner radius, shadow, rotation, auto balance and fixed aspect ratios
  (1:1, 16:9, 4:3, 3:2, 21:9 and more).
- **Annotations:** pen, highlighter, text, line, arrow, rectangle, oval, censor and numbered
  markers, with undo and redo.
- **Crop and zoom.**
- **Code snippets:** render a piece of code as an image, with syntax highlighting for C, C++,
  Rust, Python, JavaScript, TypeScript, Go, Java, Shell and JSON, and five colour themes.
- **Export:** save as PNG, JPEG or WebP, or copy to the clipboard.

## Build and run

You need a Rust toolchain that supports edition 2024 (Rust 1.85 or newer).

```bash
cargo run --release
```

Open an image straight away by passing its path:

```bash
cargo run --release -- path/to/picture.png
```

Run the tests:

```bash
cargo test
```

## Platform support

The app is built with [egui](https://github.com/emilk/egui) / eframe and is meant to run on
Linux, Windows and macOS.

- **Linux:** developed and tested here. Screenshots go through the desktop
  portal, falling back to `gnome-screenshot`, `spectacle`, `grim` or `scrot` if one is installed.
- **Windows and macOS:** the code paths exist (screen capture uses `xcap`), but these builds
  have not been tested yet.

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

The full list is in the app menu under keyboard shortcuts.

## Acknowledgements

Skrinchik is inspired by [Gradia](https://github.com/AlexanderVanhee/Gradia) by Alexander
Vanhee, a screenshot beautifier for the GNOME desktop written in Python and GTK, licensed
under GPL-3.0. Skrinchik follows Gradia's feature set and window layout and reimplements them
in Rust so the app can run on other platforms. It is not affiliated with or endorsed by the
Gradia project.

Bundled and third-party pieces:

- [Inter](https://github.com/rsms/inter) font, SIL Open Font License 1.1
  (see `assets/fonts/LICENSE.txt`).
- DejaVu Sans Mono font.
- [Phosphor Icons](https://phosphoricons.com/) through the `egui-phosphor` crate.
