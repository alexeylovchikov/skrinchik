# Changelog

<!-- last-commit: 0cdb7decc9a6c33f41f47e45c7c96a42d064b592 -->

## 0.2.0 — 2026-12-04

### New
- **Preferences** window (`Ctrl+,`, also in the app menu). **Save Folder** sets where the save dialog opens for a screenshot, and **Image Format** (PNG, JPEG or WebP) sets the format offered first when saving.
- Windows: **the program's own screen picker**. **Take a Screenshot** shows the desktop frozen over all the monitors: drag out an area in **Selection**, or pick one in **Screen** or **Window**, then press the round button or Enter; Esc cancels. **Show Pointer** (`P`) puts the mouse pointer into the picture.
- Windows: **Skrinchik runs in the background** with an icon in the tray. A click on the icon takes a screenshot, and its menu has **Take a Screenshot**, **Open Skrinchik** and **Quit**. Every screenshot opens in a window of its own.
- Windows: new switches in **Preferences**: **Start with Windows** (on by default), **Use Print Screen Key** (Print Screen opens Skrinchik instead of the Snipping Tool) and **Hide Tray Icon**.
- Windows: the program's own window is left out of the screenshot, and the picker opens on the monitor the window is on, or on the one with the mouse pointer when there is no window.
- Linux: **Screenshot Shortcut** in **Preferences** opens **Shortcut Setup**, which explains how to give Skrinchik a keyboard shortcut in GNOME or KDE Plasma and has the command ready to copy.

### Fixed
- `Ctrl+V` pasted nothing when the clipboard held a picture and no text.

## 0.1.0 — 2026-12-03

### New
- **Skrinchik**, the first release: a desktop program that puts a screenshot on a background, annotates it and saves the result.
- Pictures come in from **Open Image…** (`Ctrl+O`), **Paste Image** (`Ctrl+V`), **Take a Screenshot** (`Ctrl+A`) or by dropping a file on the window. A built-in sample picture lets you try the program without one.
- **Backgrounds**: **None**, **Solid**, **Gradient** (**Linear**, **Radial** or **Conic**, with presets and a button to swap the colours) or **Image**, with built-in presets or a picture of your own.
- **Image Options**: **Padding**, **Corner Radius**, **Aspect Ratio**, **Shadow**, **Auto Balance** (evens out the plain margins around the screenshot) and **Rotation**.
- **Annotation Tools**: **Select**, **Pen**, **Highlighter**, **Line**, **Arrow**, **Rectangle**, **Oval**, **Text**, **Number** and **Censor**, with colours, fill, border and outline. Hold Shift for straight lines and squares; the keys 0–9 and S P T L A R O H C N pick a tool.
- A right-click on an annotation with the **Select** tool opens a menu with **Edit Text**, **Duplicate** (`Ctrl+D`), **Bring to Front** (`Ctrl+]`), **Send to Back** (`Ctrl+[`) and **Delete**. **Clear all annotations** removes them all.
- **Crop**: `Ctrl+R` opens the crop frame, **Confirm** applies it, `Ctrl+Shift+R` resets it.
- Undo and redo (`Ctrl+Z` / `Ctrl+Shift+Z`) and zoom (`Ctrl++` / `Ctrl+−` / `Ctrl+0`).
- Save the result as PNG, JPEG or WebP (`Ctrl+S`), copy it to the clipboard (`Ctrl+C`) or open it in your default app (`Ctrl+M`). The **Current File** panel shows the name, the location and the output size.
- **Code Snippet** (`Ctrl+P`): turns code into a picture, with a **Language** (C, C++, Rust, Python, JavaScript, TypeScript, Go, Java, Shell, JSON or Plain Text), a **Style** (Classic Dark, Midnight, Solarized Dark, Solarized Light, Paper Light), **Window Frame** and **Line Numbers**.
- **Text extraction**: **Extract text** reads the text in the picture and shows it in a window with **Copy Text**. Recognition is built into the program and works without an internet connection once a language is downloaded.
- **Recognition Languages** window, opened from the app menu or with **Languages…** in the text window: lists 123 languages with their sizes and lets you download, tick and delete them. The ticked languages are remembered between runs; **Open Folder** shows where the models are kept.
- **Keyboard Shortcuts** and **About** windows in the app menu.
- The program has its own icon. Linux: the desktop entry that comes with the source, once installed (see the README), puts Skrinchik into the applications menu and gives the window its icon on Wayland.
- Windows: an MSI installer (for all users, with a Start menu shortcut) and a zip, both with the licence and the third-party notices.
- Windows: language models load from a user folder whose name is not in Latin letters (Windows 10 version 1903 or later).
