# Roadmap

What is left to do in Skrinchik, as of version 0.10.0 (08.12.2026). The order of the
sections is the order the work is planned in; what is already released is in
[CHANGELOG.md](CHANGELOG.md).

## 1. Screen recording on Windows

Screen recording and the recording editor exist on Linux only. On Windows the program is
built with stand-ins (`src/record_none.rs`, `src/video_none.rs`) that offer nothing:
**Record the Screen…** is not in the menu, and MP4 files are not opened.

Most of what recording needs is shared code that does not depend on Linux: the MP4 writer
and reader (`mp4.rs`, `movie.rs`), cutting and saving (`trim.rs`, `cuts.rs`), the GIF and the
smaller copy (`export.rs`), notes and censor blocks laid on the pictures (`overlay.rs`,
`veil.rs`, `notes.rs`), the light on the pointer and the zoom around it (`follow.rs`). What
has to be written for Windows:

- **Capture** — the pictures of a screen or a window through Windows.Graphics.Capture, in
  place of the screen-sharing portal and PipeWire, with the program's own window kept out of
  the recording as on Linux.
- **The mouse pointer** — where it is in every picture, told beside the pictures (the
  capture can leave the cursor out), so that the program draws it itself and writes its path
  into the file; without that, the light and the zoom around the pointer are not offered.
- **The codec** — OpenH264 from Cisco for Windows (the win64 DLL of the same version 2.7.0
  that Linux uses), downloaded from Cisco and checked against its checksum the way `codec.rs`
  does it on Linux, with the licence shown before the download and in **Preferences**.
- **Turning the stand-ins off** — building `record_view.rs`, `video_view.rs`, `player.rs` and
  the modules above on Windows, and dealing with what in them is Linux only (paths, the folder
  for videos, opening a file in another program).
- **Packaging** — the installer and the zip carry nothing new (the codec is downloaded), but
  the third-party notices and the README have to say that recording works on Windows.

This part is written and tested on a Windows machine: it cannot be built or run from Linux.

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
