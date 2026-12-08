//! The background process on Linux: an icon in the tray through the StatusNotifierItem
//! interface (KDE, the AppIndicator extension of GNOME, Xfce, Cinnamon, most bars on
//! Wayland), and starting at login through a desktop entry in `~/.config/autostart`.
//!
//! One background process runs at a time: it holds a lock on the file `background.lock` in
//! the data folder for as long as it runs, and a window that wants to know whether it runs
//! tries to take that lock. The windows change the settings; the background process looks at
//! the settings file once a second and reads it again when it has changed, ending when the
//! user has turned off everything it is there for.
//!
//! Without a tray on the desktop (GNOME without the AppIndicator extension) the process stays
//! and waits for one to appear: at login it may well start before the desktop's own tray.

use super::Prefs;
use crate::models::{read_setting, write_setting};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

const LOCK: &str = "background.lock";
const AUTOSTART_FILE: &str = "skrinchik.desktop";
/// The D-Bus name of the part of the desktop that shows the icons of the tray.
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

pub fn supported() -> bool {
    true
}

/// The program as it should be started again.
fn program() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    program_from(std::env::current_exe().ok(), var("APPIMAGE"), var("APPDIR"))
}

/// Inside an AppImage `current_exe` is in a folder mounted for this run only (`$APPDIR`), and
/// the AppImage itself is `$APPIMAGE`. The two are inherited by whatever an AppImage starts,
/// so `$APPIMAGE` is taken only when this program does run from that folder: started from a
/// terminal or an editor that is itself an AppImage, it would be that other program.
fn program_from(exe: Option<PathBuf>, appimage: Option<PathBuf>, appdir: Option<PathBuf>) -> Option<PathBuf> {
    let inside = |exe: &PathBuf| appdir.as_ref().is_some_and(|d| d.is_absolute() && exe.starts_with(d));
    match (&exe, appimage) {
        (Some(e), Some(image)) if image.is_absolute() && inside(e) => Some(image),
        _ => exe,
    }
}

/// Starts the program with these arguments, apart from the terminal and the process group
/// it was started from, so that closing a terminal does not end it. A thread waits for it
/// to end, so that it does not linger as a zombie.
fn spawn(exe: &Path, args: &[&str]) {
    use std::os::unix::process::CommandExt;
    let child = Command::new(exe).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}

pub fn remember_selection(_area: [i32; 4]) {
    // the system portal picks the area of a screenshot on Linux
}

// ------------------------------------------------------------ one background process

fn lock_path() -> Option<PathBuf> {
    crate::models::data_dir().map(|d| d.join(LOCK))
}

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
    lock_path().is_some_and(|p| take_lock(&p).is_none())
}

/// Whether the desktop shows icons in the tray now. Asked once per process.
pub fn tray_missing() -> bool {
    static MISSING: OnceLock<bool> = OnceLock::new();
    *MISSING.get_or_init(|| !watcher_present())
}

fn watcher_present() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else { return false };
    let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conn) else { return false };
    WATCHER.try_into().ok().and_then(|name| dbus.name_has_owner(name).ok()).unwrap_or(false)
}

// ------------------------------------------------------------ start at login

/// The folder of the desktop entries started at login: `$XDG_CONFIG_HOME/autostart`, or
/// `~/.config/autostart`. With `SKRINCHIK_CONFIG_DIR` set (a scratch folder for a test) it
/// is a folder inside that one, so that a test run never changes what the user's session
/// starts.
fn autostart_dir_for(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let abs = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(scratch) = abs("SKRINCHIK_CONFIG_DIR") {
        return Some(scratch.join("autostart"));
    }
    abs("XDG_CONFIG_HOME").or_else(|| abs("HOME").map(|h| h.join(".config"))).map(|d| d.join("autostart"))
}

fn autostart_file() -> Option<PathBuf> {
    autostart_dir_for(&|name| std::env::var(name).ok()).map(|d| d.join(AUTOSTART_FILE))
}

/// The program's path as one argument of the `Exec` line of a desktop entry: in double
/// quotes, with the characters the quotes do not protect escaped, and then the backslashes
/// doubled again for the entry's own string rules. None for a path no line can hold.
fn exec_argument(path: &Path) -> Option<String> {
    let path = path.to_str().filter(|p| !p.contains(['\n', '\r']))?;
    let mut quoted = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    Some(quoted)
}

/// The desktop entry that starts the background process at login.
fn autostart_entry(exe: &Path) -> Option<String> {
    Some(format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment=Keeps {name} in the tray, ready for a screenshot\nExec={exe} --background\nIcon={id}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        name = crate::APP_NAME,
        id = crate::APP_ID,
        exe = exec_argument(exe)?,
    ))
}

/// Writes the desktop entry, or takes it away. It is written only when it would change.
fn set_autostart_in(file: &Path, exe: Option<&Path>, on: bool) -> std::io::Result<()> {
    if !on {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let Some(entry) = exe.and_then(autostart_entry) else { return Ok(()) };
    if std::fs::read_to_string(file).is_ok_and(|old| old == entry) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, entry)
}

fn set_autostart(on: bool) {
    if let Some(file) = autostart_file() {
        let _ = set_autostart_in(&file, program().as_deref(), on);
    }
}

// ------------------------------------------------------------ from a window

/// A window has started: on the first start the program is set to start at login if the
/// desktop shows a tray, and the background process is started if it should run and does
/// not yet.
pub fn on_window_start() {
    if read_setting(super::AUTOSTART).is_none() {
        // on a desktop without a tray the background process would have nothing to show
        let on = if tray_missing() { "off" } else { "on" };
        let _ = write_setting(super::AUTOSTART, on);
    }
    let prefs = Prefs::load();
    // the program may have been moved or updated since the entry was written
    set_autostart(prefs.autostart);
    if prefs.wants_background() && !running() {
        if let Some(exe) = program() {
            spawn(&exe, &["--background"]);
        }
    }
}

/// The user has changed the settings in a window. A background process that runs sees the
/// change in the settings file by itself.
pub fn apply(prefs: &Prefs) {
    prefs.save();
    set_autostart(prefs.autostart);
    if prefs.wants_background() && !running() {
        if let Some(exe) = program() {
            spawn(&exe, &["--background"]);
        }
    }
}

// ------------------------------------------------------------ the background process

/// The icon in the tray.
struct Tray {
    /// The program as it was when the process started: after an update `current_exe` may
    /// name a file that is gone.
    exe: PathBuf,
    icons: Vec<ksni::Icon>,
}

impl Tray {
    fn capture(&self) {
        spawn(&self.exe, &["--capture"]);
    }

    fn open(&self) {
        spawn(&self.exe, &[]);
    }
}

/// The program's icon at the sizes trays draw, as ARGB in network byte order.
fn tray_icons() -> Vec<ksni::Icon> {
    let Ok(img) = image::load_from_memory(crate::ICON_PNG) else { return Vec::new() };
    [22u32, 32, 48, 64]
        .into_iter()
        .map(|size| {
            let small = image::imageops::resize(&img.to_rgba8(), size, size, image::imageops::FilterType::Triangle);
            let data = small.pixels().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
            ksni::Icon { width: size as i32, height: size as i32, data }
        })
        .collect()
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        crate::APP_ID.into()
    }

    fn title(&self) -> String {
        crate::APP_NAME.into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: crate::APP_NAME.into(), description: crate::i18n::tr("Take a Screenshot").into(), ..Default::default() }
    }

    /// A click on the icon (a double click with GNOME's extension, where one click opens the
    /// menu, which starts with the same thing).
    fn activate(&mut self, _x: i32, _y: i32) {
        self.capture();
    }

    /// The middle button; GNOME's extension passes it on at once, where a click with the
    /// left button opens the menu and only a double click activates.
    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.capture();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use crate::i18n::tr;
        use ksni::menu::StandardItem;
        vec![
            StandardItem { label: tr("Take a Screenshot").into(), activate: Box::new(|t: &mut Tray| t.capture()), ..Default::default() }.into(),
            StandardItem { label: tr("Open Skrinchik").into(), activate: Box::new(|t: &mut Tray| t.open()), ..Default::default() }.into(),
            ksni::MenuItem::Separator,
            StandardItem { label: tr("Quit").into(), activate: Box::new(|_: &mut Tray| quit()), ..Default::default() }.into(),
        ]
    }

    /// No tray on the desktop: wait for one rather than end.
    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        true
    }
}

fn quit() {
    // the lock goes with the process, and the desktop takes the icon away when the
    // process leaves D-Bus
    std::process::exit(0);
}

fn settings_changed_at() -> Option<SystemTime> {
    crate::models::settings_file().and_then(|f| std::fs::metadata(f).ok()).and_then(|m| m.modified().ok())
}

/// The background process: runs until the user quits it from the tray, or turns off
/// everything it is there for.
pub fn run() {
    use ksni::blocking::TrayMethods;
    let Some(_lock) = lock_path().and_then(|p| take_lock(&p)) else { return };
    let Some(exe) = program() else { return };
    if !Prefs::load().wants_background() {
        return;
    }
    // asked now and then whether the session bus is still there: when the user logs out it
    // goes, and a process left behind would hold the lock against the next login's
    let Ok(bus) = zbus::blocking::Connection::session() else { return };
    let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&bus) else { return };
    let tray = Tray { exe, icons: tray_icons() };
    let Ok(handle) = tray.assume_sni_available(true).spawn() else { return };
    let mut seen = settings_changed_at();
    for tick in 1u64.. {
        std::thread::sleep(Duration::from_secs(1));
        if handle.is_closed() || (tick % 5 == 0 && dbus.get_id().is_err()) {
            return;
        }
        let now = settings_changed_at();
        if now == seen {
            continue;
        }
        seen = now;
        if !Prefs::load().wants_background() {
            handle.shutdown().wait();
            return;
        }
        // the language may have been changed in Preferences
        crate::i18n::init();
        handle.update(|_| {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    #[test]
    fn the_autostart_folder_follows_the_config_folder_of_the_system() {
        assert_eq!(autostart_dir_for(&env(&[("HOME", "/home/aigerim")])), Some(PathBuf::from("/home/aigerim/.config/autostart")));
        assert_eq!(autostart_dir_for(&env(&[("HOME", "/home/aigerim"), ("XDG_CONFIG_HOME", "/conf")])), Some(PathBuf::from("/conf/autostart")));
        assert_eq!(autostart_dir_for(&env(&[("HOME", "/home/aigerim"), ("XDG_CONFIG_HOME", "relative")])), Some(PathBuf::from("/home/aigerim/.config/autostart")));
        assert_eq!(autostart_dir_for(&env(&[])), None);
    }

    #[test]
    fn a_test_run_with_a_scratch_config_folder_never_touches_the_users_autostart() {
        let e = env(&[("HOME", "/home/aigerim"), ("SKRINCHIK_CONFIG_DIR", "/tmp/scratch")]);
        assert_eq!(autostart_dir_for(&e), Some(PathBuf::from("/tmp/scratch/autostart")));
    }

    #[test]
    fn an_appimage_is_started_again_from_its_file_and_not_from_its_mounted_folder() {
        let p = |s: &str| Some(PathBuf::from(s));
        let exe = p("/tmp/.mount_SkrAbc/usr/bin/skrinchik");
        assert_eq!(program_from(exe.clone(), p("/home/a/Skrinchik.AppImage"), p("/tmp/.mount_SkrAbc")), p("/home/a/Skrinchik.AppImage"));
        // not in an AppImage
        assert_eq!(program_from(p("/usr/bin/skrinchik"), None, None), p("/usr/bin/skrinchik"));
        // started from a terminal that is an AppImage of its own: its variables are not ours
        assert_eq!(program_from(p("/usr/bin/skrinchik"), p("/home/a/Terminal.AppImage"), p("/tmp/.mount_TermXyz")), p("/usr/bin/skrinchik"));
        assert_eq!(program_from(exe.clone(), p("/home/a/Skrinchik.AppImage"), None), exe);
    }

    #[test]
    fn a_plain_path_is_quoted_in_the_exec_line() {
        assert_eq!(exec_argument(Path::new("/usr/bin/skrinchik")).as_deref(), Some("\"/usr/bin/skrinchik\""));
        assert_eq!(exec_argument(Path::new("/home/a b/Skrinchik.AppImage")).as_deref(), Some("\"/home/a b/Skrinchik.AppImage\""));
    }

    #[test]
    fn quotes_dollars_backslashes_and_percents_in_a_path_are_escaped_for_the_exec_line() {
        // in the file: a backslash for the quotes, doubled for the string rules of the entry
        assert_eq!(exec_argument(Path::new("/opt/$x\"y`z")).as_deref(), Some(r#""/opt/\\$x\\"y\\`z""#));
        assert_eq!(exec_argument(Path::new(r"/opt/a\b")).as_deref(), Some(r#""/opt/a\\\\b""#));
        assert_eq!(exec_argument(Path::new("/opt/100%")).as_deref(), Some("\"/opt/100%%\""));
        assert_eq!(exec_argument(Path::new("/opt/a\nb")), None);
    }

    #[test]
    fn the_autostart_entry_starts_the_background_process() {
        let entry = autostart_entry(Path::new("/usr/bin/skrinchik")).unwrap();
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nType=Application\n"));
        assert!(entry.contains("\nExec=\"/usr/bin/skrinchik\" --background\n"));
        assert!(entry.contains("\nIcon=skrinchik\n"));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skrinchik-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn turning_autostart_on_and_off_writes_and_takes_away_the_entry() {
        let dir = scratch("autostart");
        let file = dir.join("autostart").join(AUTOSTART_FILE);
        set_autostart_in(&file, Some(Path::new("/usr/bin/skrinchik")), true).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("Exec=\"/usr/bin/skrinchik\" --background"));
        // moved: the entry follows the program
        set_autostart_in(&file, Some(Path::new("/opt/skrinchik/skrinchik")), true).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("Exec=\"/opt/skrinchik/skrinchik\" --background"));
        set_autostart_in(&file, None, false).unwrap();
        assert!(!file.exists());
        // turning it off again, with no entry there, is no error
        set_autostart_in(&file, None, false).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_one_process_holds_the_background_lock_at_a_time() {
        let dir = scratch("lock");
        let path = dir.join(LOCK);
        let first = take_lock(&path).expect("the first one takes the lock");
        // a lock is held per open file, so a second open in this process is turned away too
        assert!(take_lock(&path).is_none());
        drop(first);
        assert!(take_lock(&path).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tray_icon_is_given_at_the_usual_sizes_as_argb() {
        let icons = tray_icons();
        assert_eq!(icons.iter().map(|i| i.width).collect::<Vec<_>>(), [22, 32, 48, 64]);
        for i in &icons {
            assert_eq!(i.data.len(), (i.width * i.height * 4) as usize);
            // the corner outside the rounded tile is clear: alpha comes first
            assert!(i.data[0] < 16, "corner alpha {} at {}", i.data[0], i.width);
        }
        let big = &icons[3];
        let middle = ((32 * 64 + 32) * 4) as usize;
        assert_eq!(big.data[middle], 255, "the middle of the tile is opaque");
    }
}
