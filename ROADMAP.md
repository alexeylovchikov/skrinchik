# Roadmap

What is left to do in Skrinchik, as of version 0.12.0 (08.12.2026). The order of the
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

Released in version 0.12.0 on Windows and 0.13.0 on Linux: the sound of the computer and the microphone, both on
unless turned off in Preferences (with a list of the microphones to choose one from and a
wave of what the chosen one hears), are read through WASAPI (`winsound.rs`) on Windows and through the PulseAudio library from
the desktop's sound server (PipeWire or PulseAudio; `linsound.rs`) on Linux,
mixed and packed with Opus (`sound.rs`; libopus is built into the program) into a second
track of the MP4 file (`mp4.rs`), which `movie.rs` reads back. The editor opens such a
recording, shows the wave of its sound under the time line and plays it, and
**Save** and the smaller copy keep the sound of the parts that are left (`trim.rs`); a GIF
stays silent.

Still to do:

- **Try more by hand on Windows.** Tried so far: the sound of the computer, the default
  microphone and a microphone chosen by name all open (`cargo test winsound -- --ignored
  --nocapture` reads them for a second), and a recording of a real screen while a tone
  played has the tone in its sound, as loud as it was played and as long as the pictures.
  Still to try: a recording with the microphone and the sound of the computer together,
  listened to; a recording during which nothing plays for a while; a computer with several
  microphones; what the window says when a microphone is missing. Endpoint protection can
  refuse every recording of sound, for any program (Windows then answers "the parameter is
  incorrect" for the microphone and for the sound of the computer alike, while playing
  sound works); the screen is then recorded without sound and the window says so. What is
  tested without the system: the track in the file (also played in a web browser), the
  mixer, and a whole recording of a pretend screen with a pretend tone
  (`SKRINCHIK_FAKE_CAPTURE=1`).
- **The sound of the programs in place of the sound of a device**: taking what all programs
  but this one play ("process loopback", Windows 10 of May 2020 and later) would not depend
  on which device plays and would follow a change of it; to be tried once the plain way is
  known to work.
- **Try more by hand on Linux.** Tried on GNOME with PipeWire: the sound of the computer
  (the monitor of the default output), the default microphone, a microphone chosen by name
  and one that is not there all open, and hand their sound over every 16 ms or so
  (`cargo test linsound -- --ignored --nocapture`); the list of microphones and the wave of
  the chosen one show in Preferences; a recording of a pretend screen with a tone is played
  back out loud in step and falls silent when it stops (`player::tests::the_sound_of_a_recording_is_heard_as_it_plays`).
  Still to try: a real recording of the screen with both sources, listened to; KDE and a
  desktop with PulseAudio itself; a system without a sound server.
- **Play the sound in the editor**, to try by hand on both systems: going somewhere while
  it plays, passing over what is cut out, a long recording, a device that is changed while
  it plays.
- **Sound at another pace**: a part played at 0.5×–4× is heard at that pace in its own tone
  (`stretch.rs`, in the window and in the saved file); to try by hand with speech and music.
  Still to do: when a part is made faster, its sound should first be made shorter by cutting
  out the pauses in it, so that the voice keeps its own pace; only when the pauses are not
  enough is the rest of it played faster, and only as much faster as is still needed.
- **Work on the sound apart from the pictures**: done (not released yet): the lane of the
  sound is cut in pieces of its own, any of them muted while the pictures stay, and the whole
  sound can be turned off before saving (`cuts.rs` `Hush`; muted stretches are made anew in
  `trim.rs`, faded in `player::Sound`). To try by hand with speech: the fade at the edges,
  and a muted piece in a part at another pace. Still to do: a louder or softer piece, not
  only a muted one.
- **Record a new sound in the editor**: done (not released yet): a voice is said anew over a
  piece of the sound, after a count of three, while that piece plays at its own pace
  (`video_view` `Dubbing`, `sound::Take`; kept as `voice-*.skrv` in the project, mixed in
  `player::Sound`, so the saved file and the window hear the same). Tried with a pretend
  microphone (a higher tone) end to end, saved and checked. To try by hand: a real
  microphone on Linux and Windows, how well the voice keeps in step with the pictures (the
  latency of the device is not taken off), and a long piece. Still to do: a voice over a
  recording made without sound (it has no sound track to put it in), a voice mixed with the
  sound that was recorded instead of in its place, and the files of voices that are no
  longer used being deleted (now they stay in the project until it is).
- A device that is changed or unplugged while the screen is recorded is not followed: its
  sound is silent from there on.

## 3. macOS

The screenshot editor is built and tested by CI and packed into a `.dmg` for Apple silicon and
Intel by the Release workflow. It has not been tried by hand yet. What is left:

- **To try by hand** — the first start, the Screen Recording permission, a screenshot on a
  Retina screen and with two screens, the clipboard, and dropping files on the window.
- **Signing and notarisation**, without which macOS refuses the first start. They need a paid
  Apple Developer account.
- **The picker over all the screens**: now it covers the one the mouse pointer is on, as
  macOS shows a window on a single screen at a time.
- **Opening a picture from Finder** with *Open With*.
- **Screen recording**: done (not released yet), through ScreenCaptureKit, with the sound of
  the computer and the microphone. Still to try: a screen and a window recorded for real, the
  pointer on a Retina screen and on a window that is moved or resized, a window closed while
  it is recorded, stopping from the system's own sign in the menu bar, the question about the
  microphone, both sounds listened to, macOS 12 (no sound of the computer) and an Intel Mac.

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
