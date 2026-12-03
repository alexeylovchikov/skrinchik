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
- **Text extraction:** read the text in a picture (or in its cropped part) with the built-in
  Tesseract engine, in one language or several at once. Models for 123 languages are
  downloaded from inside the app, only the ones you ask for.
- **Code snippets:** render a piece of code as an image, with syntax highlighting for C, C++,
  Rust, Python, JavaScript, TypeScript, Go, Java, Shell and JSON, and five colour themes.
- **Export:** save as PNG, JPEG or WebP, or copy to the clipboard.

## Build and run

You need:

- a Rust toolchain, version 1.95 or newer (what egui 0.38 asks for);
- [CMake](https://cmake.org/) and a C++17 compiler (GCC, Clang or MSVC): the text recognition
  engine, Tesseract, and the Leptonica library it uses are compiled from source and linked
  into the program;
- network access for the first build, which downloads those two sources.

```bash
cargo run --release
```

The first build takes several minutes longer than the following ones, because it compiles
Tesseract. The compiled libraries are kept in a per-user folder and reused: `~/.tesseract-rs`
on Linux, `~/Library/Application Support/tesseract-rs` on macOS, `%APPDATA%\tesseract-rs` on
Windows (set `TESSERACT_RS_CACHE_DIR` to choose another one). No language models are
downloaded during the build.

Open an image straight away by passing its path:

```bash
cargo run --release -- path/to/picture.png
```

Run the tests:

```bash
cargo test
```

## Text extraction

The scan button under the picture reads its text. The engine is part of the program; what it
needs in addition is a model for every language it should read. Open **Recognition Languages**
from the app menu (or from the result dialog) to download, tick or delete models. The first
time you extract text with no model on the computer, that window opens by itself.

- Models come from the [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast)
  collection of the Tesseract project, between 0.4 and 12 MB each. A download is checked
  against a checksum before it is used.
- They are kept per user: in `~/.local/share/skrinchik/tessdata` on Linux (or under
  `$XDG_DATA_HOME`), `~/Library/Application Support/Skrinchik/tessdata` on macOS and
  `%LOCALAPPDATA%\Skrinchik\tessdata` on Windows. Set `SKRINCHIK_DATA_DIR` to keep them
  somewhere else.
- The ticked languages are remembered between runs. Tick only the languages a picture is
  written in: every extra one makes reading slower and a little less exact.

## Platform support

The app is built with [egui](https://github.com/emilk/egui) / eframe and is meant to run on
Linux, Windows and macOS.

- **Linux:** developed and tested here. Screenshots go through the desktop
  portal, falling back to `gnome-screenshot`, `spectacle`, `grim` or `scrot` if one is installed.
- **Windows:** built and tested automatically, including text recognition; the window itself
  has not been tried by hand yet. Screen capture uses `xcap`. On Windows older than
  Windows 10 version 1903 the recognition engine cannot open the models from a user folder
  with letters outside the system's own code page in its name; point `SKRINCHIK_DATA_DIR`
  at a folder with a plain path there.
- **macOS:** the code paths exist (screen capture uses `xcap`), but the build has not been
  tested yet.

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
- [Tesseract OCR](https://github.com/tesseract-ocr/tesseract) (Apache License 2.0) and
  [Leptonica](https://github.com/DanBloomberg/leptonica) (BSD 2-Clause), compiled into the
  program through the [`tesseract-rs`](https://github.com/cafercangundogdu/tesseract-rs) crate.
  The language models are not part of the program; they are downloaded on request from
  [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast) (Apache License 2.0).
