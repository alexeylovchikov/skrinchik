//! Running in the background: an icon in the tray (notification area), the Print Screen key
//! and starting together with the system.
//!
//! The background part is a separate process of the same program, started with
//! `--background`. It has no window of its own: each screenshot it takes is a new process
//! started with `--capture`, which hands the screenshot to the window that is open and ends
//! (see `instance`), or opens a window of its own when there is none or the user asked in
//! Preferences for a window each time. The windows change the settings and tell the
//! background process to read them again.
//!
//! While a window records the screen the icon gets a red dot, a click on it stops the
//! recording, and the menu starts with Stop Recording: the window says it records in a file
//! of the data folder (see `instance`), which the background process looks at twice a second,
//! and is asked to stop the way a program started again asks it for a screenshot.
//!
//! Windows has it here; Linux in `background_linux.rs` (the tray through StatusNotifierItem,
//! a desktop entry in `~/.config/autostart`, no Print Screen key); macOS in
//! `background_macos.rs` (the menu bar, a launch agent, and keys of the user's choice in place of the Print
//! Screen key); elsewhere `supported` says no and the rest does nothing.

use crate::models::{read_setting, write_setting};

const AUTOSTART: &str = "start_at_login";
const PRINT_SCREEN: &str = "print_screen";
const HIDE_TRAY: &str = "hide_tray_icon";
#[cfg(target_os = "macos")]
const SHORTCUT: &str = "shortcut";

/// What the user chose about running in the background.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Prefs {
    /// Start the background process when the user logs in. On unless turned off.
    pub autostart: bool,
    /// The Print Screen key opens the program's own screen picker instead of the system's; on
    /// macOS, where there is no such key, a shortcut that works in every program does.
    pub print_screen: bool,
    /// The keys of that shortcut.
    #[cfg(target_os = "macos")]
    pub shortcut: crate::shortcut::Shortcut,
    /// No icon in the tray; the background process runs all the same.
    pub hide_tray: bool,
}

impl Prefs {
    pub fn load() -> Self {
        let flag = |key: &str, default: bool| read_setting(key).map_or(default, |v| v == "on");
        Prefs {
            autostart: flag(AUTOSTART, true),
            print_screen: flag(PRINT_SCREEN, false),
            #[cfg(target_os = "macos")]
            shortcut: read_setting(SHORTCUT).and_then(|s| crate::shortcut::Shortcut::from_setting(&s)).unwrap_or_default(),
            hide_tray: flag(HIDE_TRAY, false),
        }
    }

    pub fn save(&self) {
        let on = |b: bool| if b { "on" } else { "off" };
        let _ = write_setting(AUTOSTART, on(self.autostart));
        let _ = write_setting(PRINT_SCREEN, on(self.print_screen));
        #[cfg(target_os = "macos")]
        let _ = write_setting(SHORTCUT, &self.shortcut.setting());
        let _ = write_setting(HIDE_TRAY, on(self.hide_tray));
    }

    /// Whether there is anything for a background process to do.
    pub fn wants_background(&self) -> bool {
        self.autostart || self.print_screen
    }
}

/// The name of the "start with the system" setting as the user's system calls it.
pub fn autostart_label() -> &'static str {
    if cfg!(windows) { crate::i18n::tr("Start with Windows") } else { crate::i18n::tr("Start at Login") }
}

#[cfg(target_os = "macos")]
pub use imp::{open_file, shortcut_is_free};
pub use imp::{on_window_start, remember_selection, run, supported, tray_missing};

/// Set for a `--screenshot` run: its window may show Preferences and have its switches
/// pressed by a script, but it must not change what the system starts or start a process.
static STILL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Keeps this window from touching the background process and the start at login.
pub fn keep_still() {
    STILL.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The user has changed the settings in a window.
pub fn apply(prefs: &Prefs) {
    if STILL.load(std::sync::atomic::Ordering::Relaxed) {
        prefs.save();
    } else {
        imp::apply(prefs);
    }
}

/// Lays the red dot of a recording over the lower right part of a square icon, with soft
/// edges a pixel wide.
#[cfg(any(windows, target_os = "linux"))]
fn red_dot(img: &mut image::RgbaImage) {
    let size = img.width() as f32;
    let (r, ring) = (size * 0.25, (size * 0.07).max(1.5));
    let (cx, cy) = (size - r - ring, size - r - ring);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
        // how much of the pixel the dot and its ring cover
        let cover = |edge: f32| (edge - d + 0.5).clamp(0.0, 1.0);
        let (outer, inner) = (cover(r + ring), cover(r));
        if outer <= 0.0 {
            continue;
        }
        let over = |base: [u8; 4], color: [u8; 3], a: f32| -> [u8; 4] {
            let ba = base[3] as f32 / 255.0;
            let oa = a + ba * (1.0 - a);
            let mix = |c: u8, b: u8| if oa > 0.0 { ((c as f32 * a + b as f32 * ba * (1.0 - a)) / oa).round() as u8 } else { 0 };
            [mix(color[0], base[0]), mix(color[1], base[1]), mix(color[2], base[2]), (oa * 255.0).round() as u8]
        };
        let ringed = over(p.0, [255, 255, 255], outer);
        p.0 = over(ringed, [0xe5, 0x48, 0x4d], inner);
    }
}

#[cfg(windows)]
mod imp {
    use super::Prefs;
    use crate::models::{read_setting, write_setting};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, VK_SNAPSHOT};
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// The class of the background process's hidden window, by which the windows find it.
    const CLASS: &str = "SkrinchikBackground";
    const MUTEX: &str = "Local\\SkrinchikBackground";
    /// From the tray icon.
    const WM_TRAY: u32 = WM_APP + 1;
    /// From a window: the settings have changed.
    const WM_RELOAD: u32 = WM_APP + 2;
    /// From a window: the area of a screenshot just taken, x and y in `wparam` and width and
    /// height in `lparam`, each pair as two 32-bit halves.
    const WM_SELECTION: u32 = WM_APP + 3;
    const HOTKEY_ID: i32 = 1;
    const RETRY_TIMER: usize = 1;
    /// Twice a second: does a window record the screen?
    const RECORDING_TIMER: usize = 2;
    const MENU_SHOT: usize = 1;
    const MENU_OPEN: usize = 2;
    const MENU_QUIT: usize = 3;
    const MENU_STOP: usize = 4;
    const MENU_RECORD: usize = 5;
    /// A screenshot after a delay: this and the seconds.
    const MENU_DELAY: usize = 100;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_VALUE: &str = "Skrinchik";
    const KEYBOARD_KEY: &str = r"Control Panel\Keyboard";
    /// Windows 11: Print Screen opens the system's Snipping Tool while this is 1.
    const SNIPPING_VALUE: &str = "PrintScreenKeyForSnippingEnabled";
    /// What that value was before the program took the key over: "0", "1" or "none".
    const SNIPPING_WAS: &str = "print_screen_snipping_was";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn supported() -> bool {
        true
    }

    /// Windows always has a tray.
    pub fn tray_missing() -> bool {
        false
    }

    fn exe() -> Option<std::path::PathBuf> {
        std::env::current_exe().ok()
    }

    fn spawn(args: &[&str]) {
        if let Some(exe) = exe() {
            let _ = std::process::Command::new(exe).args(args).spawn();
        }
    }

    /// Starts a window for one screenshot, with the area taken last.
    fn spawn_capture() {
        if let Some(exe) = exe() {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("--capture");
            if let Some([x, y, w, h]) = state().last_selection {
                cmd.arg("--region").arg(format!("{x},{y},{w},{h}"));
            }
            let _ = cmd.spawn();
        }
    }

    fn pack(a: i32, b: i32) -> u64 {
        ((a as u32 as u64) << 32) | b as u32 as u64
    }

    fn unpack(v: u64) -> (i32, i32) {
        ((v >> 32) as u32 as i32, v as u32 as i32)
    }

    /// Tells the background process the area of a screenshot just taken, for the next one.
    pub fn remember_selection([x, y, w, h]: [i32; 4]) {
        let hwnd = find_background();
        if !hwnd.is_null() {
            unsafe { PostMessageW(hwnd, WM_SELECTION, pack(x, y) as WPARAM, pack(w, h) as LPARAM) };
        }
    }

    fn find_background() -> HWND {
        let class = wide(CLASS);
        unsafe { FindWindowW(class.as_ptr(), null()) }
    }

    // -------------------------------------------------------- start with Windows

    fn set_autostart(on: bool) {
        let key = wide(RUN_KEY);
        let name = wide(RUN_VALUE);
        unsafe {
            if on {
                let Some(exe) = exe() else { return };
                let cmd = wide(&format!("\"{}\" --background", exe.display()));
                RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, cmd.as_ptr() as *const c_void, (cmd.len() * 2) as u32);
            } else {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
            }
        }
    }

    // -------------------------------------------------------- the Print Screen key

    fn snipping() -> Option<u32> {
        let key = wide(KEYBOARD_KEY);
        let name = wide(SNIPPING_VALUE);
        let mut v: u32 = 0;
        let mut len = 4u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as *mut c_void, &mut len) };
        (r == ERROR_SUCCESS).then_some(v)
    }

    fn set_snipping(v: Option<u32>) {
        let key = wide(KEYBOARD_KEY);
        let name = wide(SNIPPING_VALUE);
        unsafe {
            match v {
                Some(v) => {
                    RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_DWORD, &v as *const u32 as *const c_void, 4);
                }
                None => {
                    RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
                }
            }
            // tell the system the keyboard settings have changed
            let area = wide(KEYBOARD_KEY);
            let mut res = 0usize;
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, area.as_ptr() as LPARAM, SMTO_ABORTIFHUNG, 1000, &mut res);
        }
    }

    /// Takes the key from the Snipping Tool, remembering how it was set.
    fn take_print_screen() {
        if read_setting(SNIPPING_WAS).is_none() {
            let was = snipping().map_or("none".to_string(), |v| v.to_string());
            let _ = write_setting(SNIPPING_WAS, &was);
        }
        if snipping() != Some(0) {
            set_snipping(Some(0));
        }
    }

    /// Gives the key back to the Snipping Tool, as it was set before.
    fn give_back_print_screen() {
        let Some(was) = read_setting(SNIPPING_WAS).filter(|v| !v.is_empty()) else { return };
        set_snipping(was.parse::<u32>().ok());
        let _ = write_setting(SNIPPING_WAS, "");
    }

    // -------------------------------------------------------- from a window

    /// A window has started: on the first start the program is set to start with Windows,
    /// and the background process is started if it should run and does not yet.
    pub fn on_window_start() {
        let prefs = Prefs::load();
        if read_setting(super::AUTOSTART).is_none() {
            prefs.save();
        }
        // the program may have been moved since the setting was made
        set_autostart(prefs.autostart);
        if prefs.wants_background() && find_background().is_null() {
            spawn(&["--background"]);
        }
    }

    /// The user has changed the settings in a window.
    pub fn apply(prefs: &Prefs) {
        prefs.save();
        set_autostart(prefs.autostart);
        let hwnd = find_background();
        if !hwnd.is_null() {
            unsafe { PostMessageW(hwnd, WM_RELOAD, 0, 0) };
        } else if prefs.wants_background() {
            spawn(&["--background"]);
        }
    }

    // -------------------------------------------------------- the background process

    struct State {
        prefs: Prefs,
        icon_shown: bool,
        hotkey: bool,
        taskbar_created: u32,
        /// The area of the last screenshot taken, for the next one.
        last_selection: Option<[i32; 4]>,
        /// A window records the screen.
        recording: bool,
        /// The icons for the tray once they are made: the program's own, and the one with
        /// the red dot of a recording.
        icons: [HICON; 2],
    }

    static mut STATE: Option<State> = None;

    #[allow(static_mut_refs)]
    fn state() -> &'static mut State {
        // only touched on the thread that runs the message loop
        unsafe { STATE.as_mut().expect("background state") }
    }

    fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid
    }

    /// The program's icon at the size the tray draws, with the red dot of a recording: blue,
    /// green, red and alpha of each point, the top row first.
    fn recording_pixels(size: u32) -> Option<Vec<u8>> {
        let img = image::load_from_memory(crate::ICON_PNG).ok()?.to_rgba8();
        let mut small = image::imageops::resize(&img, size, size, image::imageops::FilterType::Triangle);
        super::red_dot(&mut small);
        Some(small.pixels().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect())
    }

    /// Makes an icon of a square picture given as `recording_pixels` gives it.
    fn icon_of(pixels: &[u8], size: i32) -> HICON {
        // no point is masked out: the picture has its own transparency. A row of the mask is
        // a bit for each point, in whole 16-bit words
        let mask = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
        unsafe { CreateIcon(null_mut(), size, size, 1, 32, mask.as_ptr(), pixels.as_ptr()) }
    }

    /// The icon for the tray: the program's own, with a red dot while the screen is recorded.
    fn tray_icon(recording: bool) -> HICON {
        let kept = state().icons[recording as usize];
        if !kept.is_null() {
            return kept;
        }
        let icon = unsafe {
            let size = GetSystemMetrics(SM_CXSMICON);
            let mut icon: HICON = null_mut();
            if recording && let Some(pixels) = recording_pixels(size.max(1) as u32) {
                icon = icon_of(&pixels, size.max(1));
            }
            if icon.is_null() {
                // the program's icon, compiled into it by build.rs as resource 1
                icon = LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) as HICON;
            }
            if icon.is_null() {
                icon = LoadIconW(null_mut(), IDI_APPLICATION);
            }
            icon
        };
        state().icons[recording as usize] = icon;
        icon
    }

    /// What the tray says about the icon when the pointer rests on it.
    fn tip(recording: bool) -> String {
        if recording { format!("Skrinchik\n{}", crate::i18n::tr("The Screen Is Being Recorded")) } else { "Skrinchik".into() }
    }

    /// Puts the icon in the tray, or brings the one that is there in line with whether the
    /// screen is recorded.
    fn show_icon(hwnd: HWND) {
        let recording = state().recording;
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = tray_icon(recording);
        let tip = wide(&tip(recording));
        // the last place stays the zero that ends the text
        let fits = tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..fits].copy_from_slice(&tip[..fits]);
        let how = if state().icon_shown { NIM_MODIFY } else { NIM_ADD };
        unsafe { Shell_NotifyIconW(how, &nid) };
        state().icon_shown = true;
    }

    /// Looks whether a window records the screen, and changes the icon when that has changed.
    fn look_for_recording(hwnd: HWND) -> bool {
        let recording = crate::instance::recording();
        if recording != state().recording {
            state().recording = recording;
            if state().icon_shown {
                // the language may have been changed in Preferences since this process started
                crate::i18n::init();
                show_icon(hwnd);
            }
        }
        recording
    }

    /// Asks the window that records the screen to stop. It comes to the front with the
    /// recording once that is saved, which Windows lets a program do only when the one the
    /// user has just worked with allows it: this one, after the click on its icon.
    fn stop_recording(hwnd: HWND) {
        if let Some(process) = crate::instance::recording_process() {
            unsafe {
                if AllowSetForegroundWindow(process) == 0 {
                    SetForegroundWindow(hwnd);
                    AllowSetForegroundWindow(process);
                }
            }
        }
        // the window answers at once; the icon changes when its file of the recording goes
        crate::instance::stop_recording(None);
    }

    fn hide_icon(hwnd: HWND) {
        let nid = tray_data(hwnd);
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        state().icon_shown = false;
    }

    fn register_hotkey(hwnd: HWND) {
        let s = state();
        if !s.hotkey {
            s.hotkey = unsafe { RegisterHotKey(hwnd, HOTKEY_ID, 0, VK_SNAPSHOT as u32) } != 0;
        }
    }

    /// Brings everything in line with the settings; false when the process should end.
    fn apply_prefs(hwnd: HWND) -> bool {
        let prefs = Prefs::load();
        state().prefs = prefs;
        if !prefs.wants_background() {
            return false;
        }
        match (prefs.hide_tray, state().icon_shown) {
            (false, false) => show_icon(hwnd),
            (true, true) => hide_icon(hwnd),
            _ => {}
        }
        if prefs.print_screen {
            take_print_screen();
            register_hotkey(hwnd);
            // the system may still hold the key for a moment; try again until it lets go
            unsafe { SetTimer(hwnd, RETRY_TIMER, 2000, None) };
        } else {
            unsafe {
                KillTimer(hwnd, RETRY_TIMER);
                if state().hotkey {
                    UnregisterHotKey(hwnd, HOTKEY_ID);
                    state().hotkey = false;
                }
            }
            give_back_print_screen();
        }
        true
    }

    fn quit(hwnd: HWND) {
        if state().icon_shown {
            hide_icon(hwnd);
        }
        give_back_print_screen();
        unsafe { PostQuitMessage(0) };
    }

    fn tray_menu(hwnd: HWND) {
        // the language may have been changed in Preferences since this process started
        crate::i18n::init();
        let recording = look_for_recording(hwnd);
        unsafe {
            let menu = CreatePopupMenu();
            let item = |id: usize, text: &str| {
                let text = wide(text);
                AppendMenuW(menu, MF_STRING, id, text.as_ptr());
            };
            let line = || {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            };
            use crate::i18n::tr;
            if recording {
                item(MENU_STOP, tr("Stop Recording"));
                line();
            }
            // the same as the screenshot menu of the window
            item(MENU_SHOT, tr("Take a Screenshot"));
            item(MENU_DELAY + 3, tr("With a 3-Second Delay"));
            item(MENU_DELAY + 5, tr("With a 5-Second Delay"));
            item(MENU_DELAY + 10, tr("With a 10-Second Delay"));
            if !recording {
                line();
                item(MENU_RECORD, tr("Record the Screen…"));
            }
            line();
            item(MENU_OPEN, tr("Open Skrinchik"));
            item(MENU_QUIT, tr("Quit"));
            // what a click on the icon does
            SetMenuDefaultItem(menu, if recording { MENU_STOP } else { MENU_SHOT } as u32, 0);
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            // without this the menu does not close when the user clicks elsewhere
            SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, null());
            DestroyMenu(menu);
            match cmd as usize {
                MENU_SHOT => spawn_capture(),
                MENU_STOP => stop_recording(hwnd),
                MENU_RECORD => spawn(&["--record"]),
                MENU_OPEN => spawn(&[]),
                MENU_QUIT => quit(hwnd),
                delay if delay > MENU_DELAY => spawn(&["--delay", &(delay - MENU_DELAY).to_string()]),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_HOTKEY if wparam as i32 == HOTKEY_ID => spawn_capture(),
            WM_TRAY => match (lparam & 0xffff) as u32 {
                // a click on the icon stops the recording that goes on, else takes a screenshot
                WM_LBUTTONUP if look_for_recording(hwnd) => stop_recording(hwnd),
                WM_LBUTTONUP => spawn_capture(),
                WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(hwnd),
                _ => {}
            },
            WM_SELECTION => {
                let ((x, y), (w, h)) = (unpack(wparam as u64), unpack(lparam as u64));
                if w > 0 && h > 0 {
                    state().last_selection = Some([x, y, w, h]);
                }
            }
            WM_RELOAD => {
                if !apply_prefs(hwnd) {
                    quit(hwnd);
                }
            }
            WM_TIMER if wparam == RETRY_TIMER => {
                if state().prefs.print_screen && !state().hotkey {
                    register_hotkey(hwnd);
                }
                if state().hotkey {
                    unsafe { KillTimer(hwnd, RETRY_TIMER) };
                }
            }
            WM_TIMER if wparam == RECORDING_TIMER => {
                look_for_recording(hwnd);
            }
            WM_ENDSESSION if wparam != 0 => give_back_print_screen(),
            _ if msg == state().taskbar_created && msg != 0 => {
                // Explorer restarted: the icon has to be added again
                state().icon_shown = false;
                if !state().prefs.hide_tray {
                    show_icon(hwnd);
                }
            }
            _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
        0
    }

    /// The background process: runs until the user quits it from the tray, or turns off
    /// everything it is there for.
    pub fn run() {
        let mutex_name = wide(MUTEX);
        unsafe {
            let m = CreateMutexW(null(), 0, mutex_name.as_ptr());
            if m.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
                return; // already running
            }
        }
        let tc = wide("TaskbarCreated");
        unsafe {
            STATE = Some(State {
                prefs: Prefs::load(),
                icon_shown: false,
                hotkey: false,
                taskbar_created: RegisterWindowMessageW(tc.as_ptr()),
                last_selection: None,
                recording: crate::instance::recording(),
                icons: [null_mut(); 2],
            });
        }
        let class = wide(CLASS);
        unsafe {
            let wc = WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&wc);
            // a window that is never shown, rather than a message-only one: only top-level
            // windows hear that Explorer has restarted
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), wc.hInstance, null());
            if hwnd.is_null() {
                return;
            }
            if !apply_prefs(hwnd) {
                return;
            }
            SetTimer(hwnd, RECORDING_TIMER, 500, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_recording_puts_a_red_dot_in_the_lower_right_corner_of_the_tray_icon() {
            let plain = image::load_from_memory(crate::ICON_PNG).unwrap().to_rgba8();
            // the sizes of a small icon at 100, 125, 150 and 200 percent
            for size in [16u32, 20, 24, 32] {
                let pixels = recording_pixels(size).unwrap();
                assert_eq!(pixels.len(), (size * size * 4) as usize);
                let at = |x: u32, y: u32| pixels[((y * size + x) * 4) as usize..][..4].to_vec();
                // the top left is as it was: blue, green, red, alpha
                let small = image::imageops::resize(&plain, size, size, image::imageops::FilterType::Triangle);
                let p = small.get_pixel(size / 4, size / 4);
                assert_eq!(at(size / 4, size / 4), [p[2], p[1], p[0], p[3]], "size {size}");
                // the middle of the dot is opaque red
                let c = (size as f32 - size as f32 * 0.25 - (size as f32 * 0.07).max(1.5)) as u32;
                assert_eq!(at(c, c), [0x4d, 0x48, 0xe5, 255], "size {size}");
            }
        }

        #[test]
        fn windows_keeps_the_icon_of_a_recording_as_it_was_drawn() {
            use windows_sys::Win32::Graphics::Gdi::*;
            let size = 16;
            let pixels = recording_pixels(size as u32).unwrap();
            unsafe {
                let icon = icon_of(&pixels, size);
                assert!(!icon.is_null());
                let mut info: ICONINFO = std::mem::zeroed();
                assert!(GetIconInfo(icon, &mut info) != 0);
                // asked for as it was given: 32 bits a point, the top row first
                let mut how: BITMAPINFO = std::mem::zeroed();
                how.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size, biHeight: -size, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
                let mut back = vec![0u8; pixels.len()];
                let dc = GetDC(null_mut());
                let rows = GetDIBits(dc, info.hbmColor, 0, size as u32, back.as_mut_ptr() as *mut c_void, &mut how, DIB_RGB_COLORS);
                ReleaseDC(null_mut(), dc);
                DeleteObject(info.hbmColor);
                DeleteObject(info.hbmMask);
                DestroyIcon(icon);
                assert_eq!(rows, size);
                assert!(back == pixels, "the points of the icon differ from the ones it was made of");
            }
        }

        #[test]
        fn the_tray_says_that_the_screen_is_recorded() {
            assert_eq!(tip(false), "Skrinchik");
            assert!(tip(true).starts_with("Skrinchik\n") && tip(true).len() > "Skrinchik\n".len());
            // the tray takes 127 letters and no more
            assert!(tip(true).encode_utf16().count() < 128);
        }
    }
}

#[cfg(target_os = "linux")]
#[path = "background_linux.rs"]
mod imp;

#[cfg(target_os = "macos")]
#[path = "background_macos.rs"]
mod imp;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod imp {
    use super::Prefs;

    pub fn supported() -> bool {
        false
    }

    pub fn tray_missing() -> bool {
        false
    }

    pub fn on_window_start() {}

    pub fn apply(prefs: &Prefs) {
        prefs.save();
    }

    pub fn run() {}

    pub fn remember_selection(_area: [i32; 4]) {}
}
