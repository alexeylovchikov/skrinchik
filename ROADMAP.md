# Roadmap

What is left to do in Skrinchik, as of version 0.11.0 (08.12.2026). The order of the
sections is the order the work is planned in; what is already released is in
[CHANGELOG.md](CHANGELOG.md).

## 1. Screen recording on Windows

Released in version 0.11.0: the recording and its editor are built on Windows from the same
code as on Linux, with the pictures taken through Windows.Graphics.Capture (`wincap.rs`), the
mouse pointer read from the system and drawn by the program, the win64 OpenH264 library of
version 2.7.0 downloaded from Cisco, a list of screens and windows to choose from in place
of the system's dialog, the program's own window kept out of the pictures, and the tray icon
showing a recording with a red dot and stopping it on a click, as on Linux. It was tried
on Windows 11 with two screens, by the tests and by scripted runs of the window (a screen and
a window recorded, opened in the editor and kept in the history; a recording stopped by the
message a click on the tray icon sends). What is left:

- **The list of what can be recorded** is made when it opens and not renewed while it is
  open, and has no small pictures of the windows.
- **Windows on ARM** — Cisco publishes a library for it, but there is no machine to try it on.
- **To try by hand** — Windows 10 (the yellow frame, and a version before 2004, where the
  system draws the pointer), a screen scaled to 125–200 %, a recording of a window that is
  moved to another screen, resized, minimised and closed, the pointer over a window that
  lies under another one, a recording stopped by closing the program, the tray icon itself
  (the red dot as the task bar draws it, the menu, and whether the window comes to the front
  over other programs when the recording is stopped from the tray), the download of the
  codec from the question in the window, and the whole editor (cutting, notes, the light on
  the pointer, GIF, a smaller copy) by mouse on Windows.
- **CI** — the Screenshots job makes its pictures on Linux only: the windows of a recording
  (`record-choose` is there on Windows only) are not pictured on Windows.

The capture cannot be built or run from Linux: `wincap.rs` and the Windows parts of
`record.rs` and `record_view.rs` are compiled by the `windows` CI job and on a Windows machine.

## 2. Sound in recordings

A recording has no sound yet.

- Record the sound of the system and/or the microphone, chosen before the recording starts
  (PipeWire on Linux, WASAPI on Windows).
- Write it as a second track of the MP4 file (AAC or Opus; the choice decides what has to be
  downloaded or built in, as with the video codec).
- Play it in the editor, in step with the pictures, also at the pace of a part (0.5×–4×) and
  past the pieces that are cut out.
- Keep it when saving what is left of a recording and in the smaller copy; a GIF stays
  silent. A way to mute a part, or the whole recording, before saving.
- Open recordings with sound in the editor (today a file with a sound track is refused).

## 3. macOS

The code of the screenshot editor is there, but it is neither built nor tested on macOS, and
recording would need ScreenCaptureKit. Nothing is planned here until there is a Mac to build
and test on.

## 4. Smaller things in the recording editor

- **Copy** a recording, or a frame of it, to the clipboard from the panel beside it (the
  button was left out when Save and Export moved there).
- The **Healing Brush**, inserted images and cutting a band out are not offered over a
  recording; the healing brush would have to work on every picture it is seen on.
- A censor block stays where it was put: it does not follow something that moves in the
  recording. Today a moving thing is hidden with several blocks one after another.
- The eyedropper over a censor block takes the colour of the recording under it, not of the
  squares.
- How far the time line is zoomed is not kept with the recording.
- Notes that were drawn on a part shown larger around the pointer before 0.10.0 lie
  elsewhere now, since notes became part of the picture and get larger with it.

## 5. To check on a real desktop

Covered by tests and a headless compositor, but not yet tried by hand:

- The system's own sharing dialog on desktops other than GNOME.
- A stream that tells of the pointer in buffers of its own, without a picture (a desktop
  with a hardware cursor).
- A recording called off or broken off by a crash: its project leaves the history again.
- Cancelling **Save** with the button that takes its place while a recording is written.
- Deleting the open recording from the history in the side panel.
- **One window** (`instance.rs`), tried only in a headless compositor on Linux:
  - On Windows, whether the firewall asks about the port the open window listens on
    (127.0.0.1 only, so it should not).
  - On Windows, whether a screenshot handed from the tray or Print Screen to the open window
    gets the keyboard: Windows may not let a process that was not started by the user's key
    or click take the foreground, so the picker could show with Enter and Esc doing nothing.
    If so, the program that is started should call `AllowSetForegroundWindow` for the open
    window's process before it hands over.
  - On GNOME under Wayland, whether the window comes to the front after a picture is handed
    to it, or only blinks in the panel.
- **The tray on Linux** (`background_linux.rs`), tried only on a private D-Bus without a
  tray: the icon and its menu on GNOME with the AppIndicator extension and on KDE, a click on
  the icon, and the background process started from `~/.config/autostart` at login, also
  from an AppImage (the entry points at `$APPIMAGE`).

## Not planned

To keep the editor small and its files plain, these are left out on purpose: several video
tracks, transitions between parts, titles, and editing video files that Skrinchik did not
record itself.
