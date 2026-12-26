//! The background process on macOS: an icon in the menu bar, a keyboard shortcut that works in
//! every program, and starting at login through a launch agent in `~/Library/LaunchAgents`.
//!
//! One background process runs at a time: it holds a lock on the file `background.lock` in
//! the data folder for as long as it runs, and a window that wants to know whether it runs
//! tries to take that lock. The windows change the settings; the background process looks at
//! the settings file twice a second and reads it again when it has changed, ending when the
//! user has turned off everything it is there for.
//!
//! For macOS this process is the program itself, already running: opened from Finder or the
//! Dock again, the program is not started a second time, and this process is told instead. It
//! then opens the window.

use super::Prefs;
use crate::i18n::tr;
use crate::models::read_setting;
use crate::shortcut::Shortcut;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::{NSArray, NSData, NSSize, NSString, NSTimer, NSURL};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::SystemTime;

const LOCK: &str = "background.lock";
/// The area of the last screenshot taken, for the next one. Kept while the process runs.
const LAST_AREA: &str = "last_area";
const AGENT: &str = "io.github.alexeylovchikov.skrinchik";

pub fn supported() -> bool {
    true
}

/// macOS always has a menu bar.
pub fn tray_missing() -> bool {
    false
}

/// Starts the program with these arguments, apart from the terminal and the process group it
/// was started from. A thread waits for it to end, so that it does not linger as a zombie.
fn spawn(exe: &Path, args: &[&str]) {
    use std::os::unix::process::CommandExt;
    let child = Command::new(exe).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}

/// Starts the program with a file to open: it goes to the open window, or to a new one.
pub fn open_file(file: &Path) {
    if let (Ok(exe), Some(file)) = (std::env::current_exe(), file.to_str()) {
        spawn(EXE.get().unwrap_or(&exe), &[file]);
    }
}

fn data_file(name: &str) -> Option<PathBuf> {
    crate::models::data_dir().map(|d| d.join(name))
}

/// Tells the background process the area of a screenshot just taken, for the next one.
pub fn remember_selection([x, y, w, h]: [i32; 4]) {
    if let Some(file) = data_file(LAST_AREA).filter(|_| running()) {
        let _ = std::fs::write(file, format!("{x},{y},{w},{h}"));
    }
}

// ------------------------------------------------------------ one background process

/// Takes the lock of the background process; None when another process holds it.
fn take_lock(path: &Path) -> Option<File> {
    use std::os::fd::AsRawFd;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path).ok()?;
    let taken = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    taken.then_some(file)
}

/// Whether a background process runs. The lock taken to find out is let go at once.
fn running() -> bool {
    data_file(LOCK).is_some_and(|p| take_lock(&p).is_none())
}

// ------------------------------------------------------------ start at login

/// The launch agent of the program. With `SKRINCHIK_CONFIG_DIR` set (a scratch folder for a
/// test) it goes into a folder inside that one, so that a test run never changes what starts
/// at the user's login.
fn agent_file_for(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let abs = |name: &str| env(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let library = abs("SKRINCHIK_CONFIG_DIR").or_else(|| abs("HOME").map(|h| h.join("Library")))?;
    Some(library.join("LaunchAgents").join(format!("{AGENT}.plist")))
}

/// The launch agent that starts the background process at login. None for a program that
/// will not be found at this path again: macOS runs one that was downloaded and not moved
/// yet from a folder made up for that run.
fn agent(exe: &Path) -> Option<String> {
    let path = exe.to_str().filter(|p| !p.contains("/AppTranslocation/") && !p.starts_with("/Volumes/"))?;
    let path = path.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    Some(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{AGENT}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{path}</string>
    <string>--background</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>ProcessType</key>
  <string>Interactive</string>
  <key>LimitLoadToSessionType</key>
  <string>Aqua</string>
  <key>AssociatedBundleIdentifiers</key>
  <string>{AGENT}</string>
</dict>
</plist>
"#
    ))
}

/// Writes the launch agent, or takes it away. It is written only when it would change.
fn set_autostart_in(file: &Path, exe: Option<&Path>, on: bool) -> std::io::Result<()> {
    if !on {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let Some(agent) = exe.and_then(agent) else { return Ok(()) };
    if std::fs::read_to_string(file).is_ok_and(|old| old == agent) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, agent)
}

// ------------------------------------------------------------ from a window

/// Brings what starts at login in line with the settings, and starts the background process
/// if it should run and does not yet.
fn follow(prefs: &Prefs) {
    let exe = std::env::current_exe().ok();
    if let Some(file) = agent_file_for(&|name| std::env::var(name).ok()) {
        let _ = set_autostart_in(&file, exe.as_deref(), prefs.autostart);
    }
    if let Some(exe) = exe.filter(|_| prefs.wants_background() && !running()) {
        spawn(&exe, &["--background"]);
    }
}

/// A window has started: on the first start the program is set to start at login.
pub fn on_window_start() {
    let prefs = Prefs::load();
    if read_setting(super::AUTOSTART).is_none() {
        prefs.save();
    }
    // the program may have been moved since the agent was written
    follow(&prefs);
}

/// The user has changed the settings in a window. A background process that runs sees the
/// change in the settings file by itself.
pub fn apply(prefs: &Prefs) {
    prefs.save();
    follow(prefs);
}

// ------------------------------------------------------------ the shortcut

/// The part of Carbon that takes a key for the whole system. It is the only way that does not
/// need the user to let the program watch everything that is typed.
mod hotkey {
    use super::*;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventHotKeyID {
        signature: u32,
        id: u32,
    }

    #[repr(C)]
    struct EventTypeSpec {
        class: u32,
        kind: u32,
    }

    type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> *mut c_void;
        fn InstallEventHandler(target: *mut c_void, handler: Handler, count: usize, types: *const EventTypeSpec, data: *mut c_void, out: *mut *mut c_void) -> i32;
        fn RegisterEventHotKey(key: u32, modifiers: u32, id: EventHotKeyID, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
        fn UnregisterEventHotKey(key: *mut c_void) -> i32;
    }

    extern "C" fn pressed(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 {
        capture();
        0
    }

    /// Has the program told when the shortcut is pressed. Called once.
    pub fn listen() {
        // 'keyb', a hot key pressed
        let what = EventTypeSpec { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
        unsafe { InstallEventHandler(GetApplicationEventTarget(), pressed, 1, &what, std::ptr::null_mut(), std::ptr::null_mut()) };
    }

    /// Takes the shortcut; None while the system does not give it.
    pub fn take(keys: Shortcut) -> Option<*mut c_void> {
        let id = EventHotKeyID { signature: u32::from_be_bytes(*b"Skrn"), id: 1 };
        let mut key = std::ptr::null_mut();
        let status = unsafe { RegisterEventHotKey(keys.code()?, keys.carbon_modifiers(), id, GetApplicationEventTarget(), 0, &mut key) };
        (status == 0 && !key.is_null()).then_some(key)
    }

    pub fn give_back(key: *mut c_void) {
        unsafe { UnregisterEventHotKey(key) };
    }
}

/// Whether the system gives these keys: it does not when another program has them for itself.
pub fn shortcut_is_free(keys: Shortcut) -> bool {
    hotkey::take(keys).map(hotkey::give_back).is_some()
}

// ------------------------------------------------------------ the background process

/// Keeps this process out of the Dock and without menus of its own. Opened from Finder or the
/// Dock, it is made an ordinary program by the system, with an icon in the Dock beside the
/// one of the window it opens.
fn leave_the_dock(app: &NSApplication) {
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
}

/// The program as it was when the process started.
static EXE: OnceLock<PathBuf> = OnceLock::new();

fn start(args: &[&str]) {
    if let Some(exe) = EXE.get() {
        spawn(exe, args);
    }
}

/// Takes a screenshot, starting with the area taken last.
fn capture() {
    let area = data_file(LAST_AREA).and_then(|f| std::fs::read_to_string(f).ok()).filter(|a| crate::picker::parse_region(a).is_some());
    match area {
        Some(area) => start(&["--capture", "--region", &area]),
        None => start(&["--capture"]),
    }
}

fn settings_changed_at() -> Option<SystemTime> {
    crate::models::settings_file().and_then(|f| std::fs::metadata(f).ok()).and_then(|m| m.modified().ok())
}

struct Shown {
    /// The icon in the menu bar, unless the user has hidden it.
    item: RefCell<Option<Retained<NSStatusItem>>>,
    /// The shortcut, while it is taken.
    key: Cell<Option<(Shortcut, *mut c_void)>>,
    /// The one the user wants, if any.
    wanted: Cell<Option<Shortcut>>,
    seen: Cell<Option<SystemTime>>,
    /// A window records the screen: the icon is red, and the menu stops the recording.
    recording: Cell<bool>,
}

define_class!(
    // what the system and the menu tell the background process
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Shown]
    struct Agent;

    unsafe impl NSObjectProtocol for Agent {}

    unsafe impl NSApplicationDelegate for Agent {
        /// The program was opened again from Finder or the Dock.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopened(&self, app: &NSApplication, _windows: bool) -> bool {
            leave_the_dock(app);
            start(&[]);
            false
        }

        /// Pictures were opened with the program from Finder.
        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, app: &NSApplication, urls: &NSArray<NSURL>) {
            leave_the_dock(app);
            crate::open_with::files(urls).iter().for_each(|f| open_file(f));
        }
    }

    impl Agent {
        #[unsafe(method(shot:))]
        fn shot(&self, _sender: Option<&AnyObject>) {
            capture();
        }

        /// The seconds are the tag of the menu row.
        #[unsafe(method(shotLater:))]
        fn shot_later(&self, sender: &NSMenuItem) {
            start(&["--delay", &sender.tag().to_string()]);
        }

        #[unsafe(method(record:))]
        fn record(&self, _sender: Option<&AnyObject>) {
            start(&["--record"]);
        }

        /// The window that records saves the recording and comes back with it.
        #[unsafe(method(stopRecording:))]
        fn stop_recording(&self, _sender: Option<&AnyObject>) {
            crate::instance::stop_recording(None);
        }

        #[unsafe(method(openWindow:))]
        fn open_window(&self, _sender: Option<&AnyObject>) {
            start(&[]);
        }

        #[unsafe(method(quitAll:))]
        fn quit_all(&self, _sender: Option<&AnyObject>) {
            // the lock, the icon and the shortcut go with the process
            std::process::exit(0);
        }

        #[unsafe(method(look:))]
        fn look(&self, _timer: Option<&AnyObject>) {
            self.look_at_settings();
            let recording = crate::instance::recording();
            if recording != self.ivars().recording.replace(recording) {
                self.follow_settings();
            }
        }
    }
);

impl Agent {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let shown = Shown { item: RefCell::new(None), key: Cell::new(None), wanted: Cell::new(None), seen: Cell::new(settings_changed_at()), recording: Cell::new(crate::instance::recording()) };
        let this = Self::alloc(mtm).set_ivars(shown);
        unsafe { msg_send![super(this), init] }
    }

    fn look_at_settings(&self) {
        let now = settings_changed_at();
        if now != self.ivars().seen.replace(now) {
            // the language may have been changed as well
            crate::i18n::init();
            self.follow_settings();
        } else if self.ivars().wanted.get().is_some() && self.ivars().key.get().is_none() {
            // another program had the shortcut; it may have let go of it
            self.follow_shortcut();
        }
    }

    /// Lets go of a shortcut that is not wanted any more and takes the one that is.
    fn follow_shortcut(&self) {
        let shown = self.ivars();
        let wanted = shown.wanted.get();
        if let Some((_, key)) = shown.key.get().filter(|(keys, _)| Some(*keys) != wanted) {
            hotkey::give_back(key);
            shown.key.set(None);
        }
        if shown.key.get().is_none() {
            shown.key.set(wanted.and_then(|keys| Some((keys, hotkey::take(keys)?))));
        }
    }

    /// Brings the icon and the shortcut in line with the settings; ends the process when
    /// there is nothing left for it to do.
    fn follow_settings(&self) {
        let prefs = Prefs::load();
        if !prefs.wants_background() {
            std::process::exit(0);
        }
        let shown = self.ivars();
        shown.wanted.set(prefs.print_screen.then_some(prefs.shortcut));
        self.follow_shortcut();
        let mut item = shown.item.borrow_mut();
        if prefs.hide_tray {
            if let Some(item) = item.take() {
                NSStatusBar::systemStatusBar().removeStatusItem(&item);
            }
            return;
        }
        let mtm = self.mtm();
        let item = item.get_or_insert_with(|| {
            let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
            if let Some(button) = item.button(mtm) {
                button.setToolTip(Some(&NSString::from_str(crate::APP_NAME)));
            }
            item
        });
        let recording = shown.recording.get();
        if let Some(button) = item.button(mtm) {
            button.setImage(menu_bar_image(recording).as_deref());
            button.setToolTip(Some(&NSString::from_str(if recording { tr("The Screen Is Being Recorded") } else { crate::APP_NAME })));
        }
        item.setMenu(Some(&self.menu(mtm)));
    }

    /// The same as the screenshot menu of the window, and the program itself.
    fn menu(&self, mtm: MainThreadMarker) -> Retained<NSMenu> {
        let menu = NSMenu::new(mtm);
        let add = |label: &str, action: Sel, tag: isize| {
            let row = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(label), Some(action), &NSString::new()) };
            unsafe { row.setTarget(Some(self)) };
            row.setTag(tag);
            menu.addItem(&row);
            row
        };
        let recording = self.ivars().recording.get();
        if recording {
            add(tr("Stop Recording"), sel!(stopRecording:), 0);
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        let shot = add(tr("Take a Screenshot"), sel!(shot:), 0);
        if let Some((keys, _)) = self.ivars().key.get() {
            // shown beside the row; the key itself is taken for the whole system
            shot.setKeyEquivalent(&NSString::from_str(&keys.menu_key()));
            let mut held = NSEventModifierFlags::empty();
            held.set(NSEventModifierFlags::Control, keys.control);
            held.set(NSEventModifierFlags::Option, keys.option);
            held.set(NSEventModifierFlags::Shift, keys.shift);
            held.set(NSEventModifierFlags::Command, keys.command);
            shot.setKeyEquivalentModifierMask(held);
        }
        add(tr("With a 3-Second Delay"), sel!(shotLater:), 3);
        add(tr("With a 5-Second Delay"), sel!(shotLater:), 5);
        add(tr("With a 10-Second Delay"), sel!(shotLater:), 10);
        if !recording {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            add(tr("Record the Screen…"), sel!(record:), 0);
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(tr("Open Skrinchik"), sel!(openWindow:), 0);
        add(tr("Quit"), sel!(quitAll:), 0);
        menu
    }
}

/// The picture for the menu bar: the corners of a frame around a dot, `size` pixels wide.
/// Black, only its transparency counts: the system draws it dark or light, as the menu bar
/// asks. While the screen is recorded it is red, and drawn as it is.
fn menu_bar_picture(size: u32, recording: bool) -> Option<tiny_skia::Pixmap> {
    use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};
    let mut picture = Pixmap::new(size, size)?;
    // drawn on a sheet of 18 by 18
    let scale = Transform::from_scale(size as f32 / 18.0, size as f32 / 18.0);
    let mut paint = Paint::default();
    let [r, g, b] = if recording { [0xff, 0x3b, 0x30] } else { [0; 3] };
    paint.set_color_rgba8(r, g, b, 255);
    paint.anti_alias = true;
    let (near, far, arm, round) = (2.5, 15.5, 4.0, 2.0);
    let mut corners = PathBuilder::new();
    for (x, y, dx, dy) in [(near, near, 1.0, 1.0), (far, near, -1.0, 1.0), (far, far, -1.0, -1.0), (near, far, 1.0, -1.0)] {
        corners.move_to(x, y + dy * arm);
        corners.line_to(x, y + dy * round);
        corners.quad_to(x, y, x + dx * round, y);
        corners.line_to(x + dx * arm, y);
    }
    let stroke = Stroke { width: 1.6, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    picture.stroke_path(&corners.finish()?, &paint, &stroke, scale, None);
    picture.fill_path(&PathBuilder::from_circle(9.0, 9.0, 2.6)?, &paint, tiny_skia::FillRule::Winding, scale, None);
    Some(picture)
}

fn menu_bar_image(recording: bool) -> Option<Retained<NSImage>> {
    let png = menu_bar_picture(36, recording)?.encode_png().ok()?;
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&png))?;
    image.setSize(NSSize::new(18.0, 18.0));
    // the system would paint over the red of a template, whatever colour it is asked for
    image.setTemplate(!recording);
    Some(image)
}

/// The background process: runs until the user quits it from the menu bar, or turns off
/// everything it is there for.
pub fn run() {
    let Some(_lock) = data_file(LOCK).and_then(|p| take_lock(&p)) else { return };
    let (Some(mtm), Ok(exe)) = (MainThreadMarker::new(), std::env::current_exe()) else { return };
    let _ = EXE.set(exe);
    if let Some(old) = data_file(LAST_AREA) {
        let _ = std::fs::remove_file(old);
    }
    let app = NSApplication::sharedApplication(mtm);
    leave_the_dock(&app);
    let agent = Agent::new(mtm);
    app.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*agent)));
    hotkey::listen();
    agent.follow_settings();
    let _timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(0.5, &agent, sel!(look:), None, true) };
    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    #[test]
    fn a_test_run_with_a_scratch_config_folder_never_touches_what_starts_at_login() {
        let file = |e: &[(&str, &str)]| agent_file_for(&env(e)).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(file(&[("HOME", "/Users/aigerim")]).as_deref(), Some("/Users/aigerim/Library/LaunchAgents/io.github.alexeylovchikov.skrinchik.plist"));
        assert_eq!(file(&[("HOME", "/Users/aigerim"), ("SKRINCHIK_CONFIG_DIR", "/tmp/s")]).as_deref(), Some("/tmp/s/LaunchAgents/io.github.alexeylovchikov.skrinchik.plist"));
        assert_eq!(file(&[]), None);
    }

    #[test]
    fn the_launch_agent_starts_the_background_process() {
        let text = agent(Path::new("/Applications/R&D/Skrinchik.app/Contents/MacOS/skrinchik")).unwrap();
        assert!(text.contains("<string>/Applications/R&amp;D/Skrinchik.app/Contents/MacOS/skrinchik</string>\n    <string>--background</string>"));
        // from a folder made up for one run, or from the disk image it came in
        assert_eq!(agent(Path::new("/private/var/folders/x/AppTranslocation/1/d/Skrinchik.app/Contents/MacOS/skrinchik")), None);
        assert_eq!(agent(Path::new("/Volumes/Skrinchik 0.17.0/Skrinchik.app/Contents/MacOS/skrinchik")), None);
    }

    #[test]
    fn turning_start_at_login_on_and_off_writes_and_takes_away_the_agent() {
        let dir = std::env::temp_dir().join(format!("skrinchik-test-agent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("LaunchAgents").join("a.plist");
        set_autostart_in(&file, Some(Path::new("/Applications/a")), true).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("<string>/Applications/a</string>"));
        // moved: the agent follows the program
        set_autostart_in(&file, Some(Path::new("/Applications/b")), true).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("<string>/Applications/b</string>"));
        set_autostart_in(&file, None, false).unwrap();
        assert!(!file.exists());
        set_autostart_in(&file, None, false).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_one_process_holds_the_background_lock_at_a_time() {
        let path = std::env::temp_dir().join(format!("skrinchik-test-lock-{}", std::process::id()));
        let first = take_lock(&path).expect("the first one takes the lock");
        assert!(take_lock(&path).is_none());
        drop(first);
        assert!(take_lock(&path).is_some());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_menu_bar_picture_is_a_frame_with_a_dot_in_it() {
        let p = menu_bar_picture(36, false).unwrap();
        let alpha = |x, y| p.pixel(x, y).unwrap().alpha();
        assert_eq!(alpha(18, 18), 255);
        assert_eq!(alpha(5, 10), 255);
        // clear between the corners, between the frame and the dot, and at the very edge
        assert_eq!((alpha(18, 5), alpha(18, 10), alpha(0, 0)), (0, 0, 0));
    }

    #[test]
    fn the_menu_bar_picture_is_red_while_the_screen_is_recorded() {
        let color = |recording| {
            let c = menu_bar_picture(36, recording).unwrap().pixel(18, 18).unwrap();
            (c.red(), c.green(), c.blue())
        };
        assert_eq!((color(true), color(false)), ((0xff, 0x3b, 0x30), (0, 0, 0)));
        assert!(!menu_bar_image(true).unwrap().isTemplate() && menu_bar_image(false).unwrap().isTemplate());
    }
}
