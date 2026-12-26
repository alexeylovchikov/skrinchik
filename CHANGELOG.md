# Changelog

<!-- last-commit: d264c12091f6b8bce6f405cd33d203d269be792b -->

## 0.19.0 — 2026-12-27

### New
- macOS: **recording the screen**. **Record the Screen…** records a screen or a single window, with **Sound of the Computer** and **Microphone** as on Windows, and the recording opens in the same editor. While it goes on the icon in the menu bar is red and its menu has **Stop Recording**. macOS asks for the Screen Recording permission and, for the microphone, for that one; the sound of the computer needs macOS 13 or newer. The first recording asks to download the OpenH264 library from Cisco, about 0.5 MB.
- macOS: **Open With** in Finder offers Skrinchik for PNG, JPEG, WebP, GIF, BMP and TIFF pictures, and pictures can be dropped on its icon. Several opened at once go to one window one after another and stay in the history. Skrinchik does not make itself the program that opens them by a double click.
- macOS: the **System-Wide Shortcut** for a screenshot can be chosen in **Preferences** by pressing the keys wanted. Skrinchik says so when another program has them already.
- macOS: hints and **Keyboard Shortcuts** name the keys as a Mac does, with `⌘`, `⇧` and `⌥`.

### Fixed
- A recording with sound could play silently in the editor, though the sound was in the file.
- macOS: opening Skrinchik from the Dock after its window was closed showed a second icon there, and its icon was larger than those of other programs.

## 0.18.1 — 2026-12-26

### New
- macOS: **the window looks like a Mac window**. It has the system's red, yellow and green buttons at the left of the header, round corners and the system's shadow. The green button makes the window as large as the screen allows, without a full-screen space of its own.
- **Cut Out**: with `Shift` held the band goes the other way, down the picture instead of across it and back. It can be pressed and let go in the middle of a drag; the chosen direction comes back when `Shift` is let go.

## 0.18.0 — 2026-12-26

### New
- macOS: **choosing what to take**. A screenshot opens the same picker as on Windows, over the screen the mouse pointer is on: drag out an area, or choose the screen or a window in the panel at the bottom, then press the round button or `Enter`; `Esc` cancels. The mouse pointer can be drawn into the screenshot, and the picker starts with the area taken last.
- macOS: **Skrinchik runs in the background with an icon in the menu bar**. Its menu has **Take a Screenshot**, the same after 3, 5 or 10 seconds, **Open Skrinchik** and **Quit**. **Start at Login** in **Preferences**, on unless turned off, starts it when you log in, and **Hide Menu Bar Icon** leaves it running without the icon.
- macOS: **System-Wide Shortcut** in **Preferences** makes `Cmd+Shift+2` take a screenshot from any program. It is off until turned on.

### Fixed
- macOS: without the Screen Recording permission a screenshot was a picture of the empty desktop. Skrinchik now says where to give the permission.

## 0.17.0 — 2026-12-26

### New
- macOS: **Skrinchik for the Mac**, the screenshot editor with text recognition in one `.dmg` for Apple silicon and Intel, macOS 12.3 and newer. Open it and drag Skrinchik into Applications. It is not notarised by Apple, so the first start has to be allowed in System Settings → Privacy & Security → Open Anyway, and taking a screenshot needs the Screen Recording permission there. A screenshot takes the whole screen the window is on, to be cropped in the editor. Recording the screen, an icon in the menu bar and starting at login are not there yet.

## 0.16.0 — 2026-12-15

### New
- Linux: **Skrinchik as a Flatpak**, one file for any 64-bit system with Flatpak, installed with `flatpak install --user ./<file>`; the runtime it needs comes from Flathub. Screenshots, recordings with sound, the icon in the tray and **Start at Login** work in it as in the other packages. The desktop itself sets up **Start at Login** there and may ask once whether Skrinchik may run in the background.

### Fixed
- Linux: in the AppImage, **Shortcut Setup** showed a command that stopped working once Skrinchik was closed. It now names the AppImage file itself.

## 0.15.0 — 2026-12-09

### New
- A part of a recording played faster or slower now keeps its sound, at its pace and in its own tone: a voice at 2× speaks twice as fast but not higher. This holds both while it plays in Skrinchik and in the saved file; before, such a part was silent.
- **The sound of a recording has a lane of its own** on the time line, under the parts. With a piece of the sound chosen, the scissors (`S`) cut the sound in two apart from the pictures; `M` or the bin mutes a piece and the pictures stay. The cuts between pieces are dragged along the lane, and the sound fades out and in around a muted piece, so no click is heard.
- The speaker button in the row under the time line opens a list: **Mute This Piece**, **Cut the Sound in Two Here** and **No Sound in the Whole Recording**, which saves the recording without any sound.
- **Voice-over**: **Record a New Voice Over This Piece** in the speaker list, or `V`, records a new voice from the microphone in place of the sound of a piece. After a count of three the piece plays without its sound while you speak; `Space` stops early and `Esc` gives it up. The new voice is heard in the window and in the saved file, stays with its pictures when they are cut or played at another pace, and **Remove the New Voice** or `Ctrl+Z` brings the recorded sound back.

## 0.14.0 — 2026-12-09

### New
- **Bent arrows**. A selected arrow has a faint round handle in its middle; dragging it bends the arrow into a smooth curve and leaves a bright handle that pulls the curve, with new faint handles beside it for more bends. A double click on a bright handle takes it away, and each drag is one step for Undo. The head follows the curve, and a bent arrow keeps its shape when it is moved, turned, copied or opened again from the history.
- A selected arrow is now caught along its line and its head, not anywhere in the box around it.

### Fixed
- When a recording cannot be started because its file cannot be created, the message now names that file.

## 0.13.0 — 2026-12-09

### New
- Linux: **Sound in recordings**, as on Windows. A recording of the screen has the sound of the computer and of the microphone in it, mixed into one sound. It is read from the sound server of the desktop (PipeWire or PulseAudio); without one the screen is recorded without sound and the window says so.
- Linux: the sound is set in **Preferences** under **Screen Recording**: **Sound of the Computer** and **Microphone**, both on unless turned off, with the list of microphones to choose one and a wave of what the chosen one hears.
- Linux: a recording with sound plays its sound in Skrinchik, in step with the pictures and past what is cut out.

## 0.12.0 — 2026-12-08

### New
- Windows: **Sound in recordings**. A recording of the screen has the sound of the computer and of the microphone in it, mixed into one sound and packed with Opus, which is built into Skrinchik, so nothing more is downloaded. If one of them cannot be opened, the screen is recorded without it and the window says so.
- Windows: the sound is set in **Preferences** under **Screen Recording**: **Sound of the Computer** and **Microphone**, both on unless turned off. With the microphone on, the microphones are listed to choose one (**Default Microphone** or one by its name), and a wave under the list shows what the chosen one hears, to check it before recording.
- Windows: **Record the Screen…** asks what to record as the system's own dialog does on Linux, in two tabs: **Entire Screen** shows every screen as a small picture of what is on it, and **Application Window** lists the open windows with their icons. A click chooses one and **Record** starts the recording, as do a double click and `Enter`. The dialog says what sound goes into the recording.
- A recording with sound shows the wave of its sound under its time line: purple where the sound is kept in what is saved, grey in what is cut out and in a part played at another pace.
- Windows: a recording with sound plays its sound in Skrinchik, in step with the pictures and past what is cut out; a part played at another pace is silent, as it is in the saved file.
- **Save** and a smaller copy keep the sound of the parts that are left, each beside its pictures. A GIF has no sound.

## 0.11.0 — 2026-12-08

### New
- Windows: **Screen recording**. **Record the Screen…** opens a list of the screens and the open windows; a click on one starts the recording, and Skrinchik gets out of the way and is in none of the pictures. It needs Windows 10 version 1903 or later. The H.264 codec is the OpenH264 library, which Skrinchik downloads from Cisco on the first recording and which can be removed in **Preferences**.
- Windows: a recording opens in Skrinchik as soon as it is stopped and is kept in the **History**, as on Linux: cut it, draw over it, crop it, play a part faster or slower, shine a light on the mouse pointer or show the picture larger around it, **Save** it and **Export** a GIF or a smaller copy.
- Windows: while the screen is recorded the tray icon has a red dot, a click on it stops the recording, and its menu starts with **Stop Recording**; the window then comes back with the recording open. The menu of the icon also takes a screenshot after 3, 5 or 10 seconds and has **Record the Screen…**.
- Linux: **Skrinchik runs in the background with an icon in the tray**, as on Windows. A click on the icon takes a screenshot (with the AppIndicator extension of GNOME a double click or the middle button), and its menu has **Take a Screenshot**, the same after 3, 5 or 10 seconds, **Record the Screen…**, **Open Skrinchik** and **Quit**. **Start at Login** in **Preferences** starts the icon when you log in. GNOME shows the icon only with the AppIndicator extension, and **Preferences** says so when the desktop has no tray.
- Linux: while the screen is recorded the tray icon has a red dot, a click on it stops the recording, and its menu starts with **Stop Recording**; the window then comes back with the recording open.
- **One window**: a new screenshot, a picture opened from the file manager and the program started again now open in the window that is already open, in place of a new window each time. **Open in One Window** in **Preferences** turns this off.
- The window opens maximised when it was maximised as the program was last closed.
- `--delay <seconds>` and `--record` on the command line take a screenshot after a delay and open **Record the Screen…**.

## 0.10.0 — 2026-12-08

### New
- Linux: **Screen recording**. **Record the Screen…** in the menu of the screenshot button, and a button of its own on the start screen, records a screen or a window into an MP4 file. The system asks what to share, Skrinchik gets out of the way, and opened again it shows the time and **Stop**. The H.264 codec is the OpenH264 library, which Skrinchik downloads from Cisco on the first recording and which can be removed in **Preferences**.
- Linux: a recording opens in Skrinchik as soon as it is stopped, where a screenshot would be, with its time line under it: `Space` plays and pauses, the arrow keys go a picture at a time and five seconds with `Shift`. **Open File** and dropping a file on the window open recordings made with Skrinchik too.
- Linux: **Cutting a recording**: drag the ends of the green strip on the time line (or press `I` and `O`) to cut off the start and the end, cut it in two with the scissors (`S`) and take a piece out with `Delete`. `Ctrl+Z` goes back on any of it.
- Linux: **Drawing over a recording** with the tools of a screenshot: the pen, texts, lines, arrows, rectangles, ovals, the highlighter, numbered marks and censor blocks, which pixelate what the recording shows under them as it plays. Every shape has a blue strip on the time line that says when it is seen; strips are dragged, cut and deleted, and lie in rows when shapes are seen together. The bin at the right of the bottom row takes all of them away at once.
- Linux: **Crop** sets the frame that is kept of a recording, and the button beside it plays a part from half to four times as fast.
- Linux: the button with the pointer shines a light on the mouse pointer in a part of a recording, or shows the picture 1.5, 2 or 3 times larger around it, following the pointer smoothly. What is drawn over the recording stays on its place in the picture and gets larger with it. This needs a recording made with this version.
- Linux: the time line of a recording can be drawn longer, down to a mark for every single picture, with the two magnifying glasses in the bottom row or `Ctrl` and the mouse wheel over it; a bar under it moves along the line.
- Linux: **Save**, the blue button at the bottom of the side panel, asks where to and writes what is left of a recording, with what is drawn on it, into a new MP4 file. **Export** beside it makes a GIF (at its size or three quarters, a half or a third of it) or a smaller copy, hands the picture on the screen to the editor as a screenshot (**Frame to the Editor**), or opens the file in another program or its folder.
- Linux: recordings are kept in the **History** like screenshots, marked with a play sign, and open again as they were left: their parts, notes, frame and paces. A recording made in Skrinchik is stored with its project, and deleting it from the history deletes its file too. Beside a recording the side panel shows its file, folder, size and length, and the history.
- A row of the history in the side panel can be deleted: its bin asks **Delete from the history?** in place of its name.
- New screenshots and recordings are named with the day and the time: "Screenshot 2026-12-08-10-07-30", "Recording 2026-12-08-09-45-55".
- A censor block on a screenshot shows its squares while it is being drawn, as they will come out.

## 0.9.0 — 2026-12-07

### New
- **A screenshot with a delay**: the small arrow beside the screenshot button opens a menu to take the screenshot after 3, 5 or 10 seconds, to have time to open a menu or to point at something in another window. The window counts the seconds down and gets out of the picture by itself when the time has come; `Esc` or **Cancel** calls the screenshot off. A click on the button itself and `Ctrl+A` take the screenshot at once, as before.
- The start screen has a button with a timer next to **Take a Screenshot…** that opens the same menu.

## 0.8.0 — 2026-12-07

### New
- **History**: every picture you take, paste or open is kept as a project and saved by itself a moment after you change it, with what is drawn on it and its background. The side panel has a new **History** section with the last ten: a click opens one in place of the open picture.
- The **History** window (`Ctrl+H`, also in the menu and on the start screen) shows every kept picture, sorted by how long ago it was made, from **Today** to **More than a year ago**. It deletes one of them or, with **Clear History**, all. The newest 200 are kept.
- A picture that gives way to a new screenshot, a pasted or an opened one is no longer brought back with `Ctrl+Z`: it is in the **History**, with what was drawn on it.

### Fixed
- The name of a screenshot had the time in UTC instead of the local time.
- Windows: **Open the folder** and **Open in another app** went through the command interpreter, which read `%NAME%` and `&` in a path as its own, so a folder named for it could run a command. The system now opens them itself.

## 0.7.0 — 2026-12-06

### New
- A shape drawn past the edge of the picture no longer makes the canvas larger by itself: Skrinchik asks first, and **Enlarge** (or `Enter`) grows it. Only the pen, line, arrow, rectangle and oval can grow the canvas; the highlighter and the **Healing Brush** stay within it.
- `[` and `]` make the tool smaller and larger, as in Photoshop, also in the middle of a stroke of the pen or the **Healing Brush**: what is drawn keeps its size and the stroke goes on with the new one. Undo takes back the whole stroke.
- The pen and the **Healing Brush** show a see-through circle as large as what they paint in place of the mouse pointer.
- **Eyedropper** in the colour picker: click the button next to the colour, then anywhere on the picture to take the colour under the pointer; `Esc` puts it away.
- The colour of the canvas (white, see-through or another) moved from the bar under the picture to **Image Options**, as the row **Canvas Colour**.
- Linux: on RHEL 9 and 10, Skrinchik installed from the RPM installs its updates itself: **Install** downloads the package, checks it and installs it, the system asking only for your password, and **Restart Skrinchik** starts the new version.

### Fixed
- A stroke of the pen or the highlighter showed sharp spikes at its turns while it was drawn, and looked smooth only once let go.
- Windows: a screenshot started from the program's window flashed a blank white window over the screen for a moment as the screen picker appeared.

## 0.6.0 — 2026-12-05

### New
- Linux: **packages for installing**, on the release page next to the Windows installer: an RPM for RHEL 9 and one for RHEL 10, a deb for Debian 12 and newer and Ubuntu 22.04 and newer, and an AppImage, one file that runs on most 64-bit Linux systems. The RPM and deb put Skrinchik with its icon among the applications.

## 0.5.0 — 2026-12-05

### New
- **Healing Brush** (`J`, the button with the plasters in the third row of tools): paint over something to take it away, and what lies under the stroke is made again from the picture around it, with its grain: skin, hair, cloth or sky go on where a line, a wire, a pointer or the arm of a pair of glasses was. The size slider sets how wide the brush is; the stroke can be moved, undone and deleted like any other.

## 0.4.0 — 2026-12-05

### New
- **Trim** in **Crop**: the button next to the reset button pulls the frame in to what lies on the sheet, leaving out the bare white, see-through or coloured sheet around it.
- A line, arrow, stroke, rectangle or oval drawn partly beside the picture makes the sheet larger, so that it shows whole; one Undo takes back both.
- The colour of the sheet (white, see-through or another) is chosen on the bar under the picture, next to **Crop**, instead of only while cropping. A see-through sheet is shown chequered, and every change of the colour is a step that Undo takes back.
- **Another colour** opens the program's own colour picker: the colour as `#RRGGBB`, which can be typed or pasted, a **Copy** button next to it, and a larger square of shades and strip of hues.
- Windows: the screen picker starts with the area taken last, for as long as Skrinchik runs in the tray, so the same area can be taken again and again.
- Windows: dragging with the right mouse button in the screen picker draws a new area from where it is pressed, over the one there is and in any mode.

### Fixed
- Windows: the Start menu shortcut and the entry in installed apps showed a blank page instead of the program's icon.
- Windows: a screenshot started with Print Screen showed the program's window for a moment when it was cancelled with Esc, and sometimes as it started.
- The edge of the colour wheel of **Another colour** was jagged.

## 0.3.0 — 2026-12-05

### New
- **The interface in English, Russian and Kazakh.** At the first start the program takes the language of the system, and **Language** in **Preferences** changes it at once, with no restart. **Recognition Languages** lists the languages by their names in the chosen language and finds them by those names.
- **Updates**: once a day the program looks on GitHub for a newer version, and **Check for Updates…** in the app menu looks at once; **Check for Updates** in **Preferences** turns the daily check off. When there is a newer version, a notice says so and the menu line becomes **Update to …**, whose window shows what is new in it.
- Windows: when the program was installed from the MSI, **Install** in the update window downloads the new installer, checks it against the release's checksums and installs it; Skrinchik then starts again updated.
- **Changelog** window in the app menu, next to **About**: what changed from version to version.
- **Pictures as objects**: the screenshot lies on a sheet as an object, and more pictures can be laid over it from a file (**Insert Image…** in the app menu, the picture button under the tools or `I`) or from the clipboard (`Ctrl+V`); `Ctrl+Shift+V` pastes a picture in place of the open one. A picture can be moved, resized by its sides and corners (the corners keep the proportions unless Shift is held) and cropped: a double-click or **Crop Picture** in the right-click menu opens its crop frame, and the hidden part can be brought back later. The screenshot itself moves only once it is selected.
- **Cut Out** (the scissors button under the tools, or `X`): drag a band across or down the picture and it is taken out and the rest joined. The two edges can be joined with no trace, or left straight, torn, cut in teeth, wavy or frayed with a gap between them, where the upper part throws a soft shadow and the sheet shows through. Annotations over the picture move with it.
- **Crop** can now pull the frame past the picture, which makes the sheet larger; what is added is white, see-through or another colour, chosen next to **Confirm**. Hold Shift for a square frame and Alt to grow and shrink it about its middle, also for a picture laid on the sheet.
- **Turning objects**: every annotation but a numbered marker, and every picture, can stand at any angle. The round handle above the selected object turns it, in steps of 15° with Shift held, and **Reset Rotation** in the right-click menu sets it upright again. A text's exact angle can be typed in its edit window.
- **Text in a box**: a text has a frame whose sides and corners make it wider or higher, and the lines are broken to fit the width while the letters keep their size. **Fit Box to Text** in the right-click menu lets the box follow the text again.
- The options under the tools now belong to the selected object: with the **Select** tool, a selected stroke, line, arrow, rectangle, oval, marker, censor block or text shows its own colour, fill, border, outline, background, font and size, and changing them changes that object alone. While a text is being written, its colour, background, outline and font can be changed without closing it.
- The size slider sets how large the letters of a text are, and with **Censor** how strong the censor is (how large its squares are), also for the block just drawn.
- `Ctrl+C` with an object selected copies that object alone, and `Ctrl+V` lays a copy of it on the sheet, ready to be edited further; with nothing selected `Ctrl+C` still copies the whole picture.
- A picture opens at its real size, pixel for pixel, and is made smaller only when it does not fit into the window.

### Fixed
- With a drawing tool, the **Text** tool, **Crop** or **Cut Out** on, the pointer over the window's buttons and the bars under the picture showed that tool's cursor instead of the ordinary pointer.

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
