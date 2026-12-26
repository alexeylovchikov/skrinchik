//! Windows and macOS: puts the program's window over the whole desktop (all the monitors on
//! Windows, the captured one on macOS) while the screen picker is shown, and back where it was
//! afterwards; and keeps the window out of the screenshot while it is taken.
//!
//! On macOS it also puts the system's own window buttons into the header of the program.
//!
//! On Windows the window library can only make a window full-screen on one monitor, so the window is
//! placed with the system's own calls, in physical pixels. When the window comes onto a
//! monitor with another scale, the window library resizes it to that scale; `keep` puts it
//! back over the desktop.

#[cfg(windows)]
mod imp {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// The program's window, to ask the system about it.
    #[derive(Clone, Copy)]
    pub struct Handle(HWND);

    pub fn handle(w: &impl HasWindowHandle) -> Option<Handle> {
        match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(Handle(h.hwnd.get() as HWND)),
            _ => None,
        }
    }

    /// While the screen is captured, the window is left out of the picture by the system
    /// itself, and it disappears at once instead of fading out (a fading window would
    /// otherwise still be on the screenshot).
    pub fn hide_from_capture(h: Handle, hidden: bool) {
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
        unsafe {
            let off: i32 = hidden as i32;
            DwmSetWindowAttribute(h.0, DWMWA_TRANSITIONS_FORCEDISABLED as u32, &off as *const i32 as *const _, 4);
            SetWindowDisplayAffinity(h.0, if hidden { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE });
        }
    }

    /// A window opened only for a screenshot is shown by the window library once it has drawn
    /// its first frame, before it can be hidden. Cloaked, it is not drawn on the screen at
    /// all meanwhile, whatever the window library does to it.
    pub fn cloak(h: Handle, on: bool) {
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
        unsafe {
            let v: i32 = on as i32;
            DwmSetWindowAttribute(h.0, DWMWA_CLOAK as u32, &v as *const i32 as *const _, 4);
        }
    }

    /// Where the window was before it covered the desktop.
    pub struct Saved {
        hwnd: HWND,
        placement: WINDOWPLACEMENT,
        maximized: bool,
    }

    fn hwnd(frame: &eframe::Frame) -> Option<HWND> {
        match frame.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    /// `rect` is x, y, width and height in physical pixels.
    pub fn cover(frame: &eframe::Frame, rect: (i32, i32, i32, i32)) -> Option<Saved> {
        let hwnd = hwnd(frame)?;
        unsafe {
            let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
            placement.length = size_of::<WINDOWPLACEMENT>() as u32;
            if GetWindowPlacement(hwnd, &mut placement) == 0 {
                return None;
            }
            let maximized = IsZoomed(hwnd) != 0;
            if maximized {
                ShowWindow(hwnd, SW_SHOWNORMAL);
            }
            place(hwnd, rect);
            SetForegroundWindow(hwnd);
            Some(Saved { hwnd, placement, maximized })
        }
    }

    /// Called every frame while the picker is shown: puts the window back over the desktop if
    /// something has moved or resized it.
    pub fn keep(saved: &Saved, rect: (i32, i32, i32, i32)) {
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            if GetWindowRect(saved.hwnd, &mut r) != 0 && (r.left, r.top, r.right - r.left, r.bottom - r.top) != rect {
                place(saved.hwnd, rect);
            }
        }
    }

    pub fn restore(saved: Saved) {
        unsafe {
            SetWindowPos(saved.hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let mut placement = saved.placement;
            placement.showCmd = if saved.maximized { SW_SHOWMAXIMIZED as u32 } else { SW_SHOWNORMAL as u32 };
            SetWindowPlacement(saved.hwnd, &placement);
        }
    }

    /// Hides the window that covered the desktop without putting it back first: for a window
    /// that is about to close, which would otherwise show itself at its own size for a moment.
    pub fn hide(saved: Saved) {
        unsafe {
            ShowWindow(saved.hwnd, SW_HIDE);
        }
    }

    unsafe fn place(hwnd: HWND, (x, y, w, h): (i32, i32, i32, i32)) {
        unsafe {
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        }
    }
}

/// macOS: the window goes over the monitor the picture was taken of, the menu bar and the Dock
/// included. A full-screen window of the system's own kind would slide to a space of its own.
#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::Retained;
    use objc2_app_kit::*;
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ptr::NonNull;

    /// The view of the program's window, which lives as long as the program does. Used only
    /// on the main thread, where the window library calls the program.
    #[derive(Clone, Copy)]
    pub struct Handle(NonNull<NSView>);

    impl Handle {
        fn window(&self) -> Option<Retained<NSWindow>> {
            MainThreadMarker::new()?;
            unsafe { self.0.as_ref() }.window()
        }
    }

    pub fn handle(w: &impl HasWindowHandle) -> Option<Handle> {
        match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::AppKit(h) => Some(Handle(h.ns_view.cast())),
            _ => None,
        }
    }

    /// While the screen is captured the window disappears at once instead of fading out: a
    /// fading window would otherwise still be on the screenshot.
    pub fn hide_from_capture(h: Handle, hidden: bool) {
        if let Some(w) = h.window() {
            w.setAnimationBehavior(if hidden { NSWindowAnimationBehavior::None } else { NSWindowAnimationBehavior::Default });
        }
    }

    /// A cloaked window is there but cannot be seen.
    pub fn cloak(h: Handle, on: bool) {
        if let Some(w) = h.window() {
            w.setAlphaValue(if on { 0.0 } else { 1.0 });
        }
    }

    /// Puts the system's three buttons in the middle of a header this tall, a little further
    /// from the corner than in a plain title bar. Called every frame: the system puts them
    /// back when the window changes its size.
    pub fn dress(h: Handle, header: f32) {
        let Some(w) = h.window() else { return };
        // the green button makes the window as large as the screen, not full-screen: hidden for
        // a screenshot, a window in a space of its own would leave that space empty
        let spaces = w.collectionBehavior();
        let wanted = (spaces - NSWindowCollectionBehavior::FullScreenPrimary) | NSWindowCollectionBehavior::FullScreenNone;
        if spaces != wanted {
            w.setCollectionBehavior(wanted);
        }
        let all = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton].map(|b| w.standardWindowButton(b));
        let [Some(close), Some(small), Some(large)] = all else { return };
        // the buttons lie in the title bar, and that in a view at the top of the window
        let Some(bar) = (unsafe { close.superview().and_then(|v| v.superview()) }) else { return };
        let header = header as f64;
        let mut r = bar.frame();
        let top = w.frame().size.height - header;
        if r.size.height != header || r.origin.y != top {
            r.size.height = header;
            r.origin.y = top;
            bar.setFrame(r);
        }
        let step = small.frame().origin.x - close.frame().origin.x;
        for (i, b) in [close, small, large].iter().enumerate() {
            let f = b.frame();
            let at = NSPoint::new(LEFT + step * i as f64, ((header - f.size.height) / 2.0).round());
            if f.origin != at {
                b.setFrameOrigin(at);
            }
        }
    }

    /// Where the first of the buttons starts.
    const LEFT: f64 = 14.0;

    /// What the window was like before it covered the monitor.
    pub struct Saved {
        window: Retained<NSWindow>,
        over: NSRect,
        frame: NSRect,
        style: NSWindowStyleMask,
        level: NSWindowLevel,
        spaces: NSWindowCollectionBehavior,
        shadow: bool,
    }

    /// `rect` is x, y, width and height in points, from the top-left corner of the main monitor.
    pub fn cover(frame: &eframe::Frame, rect: (i32, i32, i32, i32)) -> Option<Saved> {
        let mtm = MainThreadMarker::new()?;
        let window = handle(frame)?.window()?;
        let style = window.styleMask();
        // in a space of its own already: the caller shows the picker there
        if style.contains(NSWindowStyleMask::FullScreen) {
            return None;
        }
        let screens = NSScreen::screens(mtm);
        // the system measures up from the bottom of the first monitor, the main one
        let top = screens.iter().next()?.frame().size.height;
        let over = screens.iter().map(|s| s.frame()).find(|f| {
            let y = top - f.origin.y - f.size.height;
            (f.origin.x - rect.0 as f64).abs() < 1.5 && (y - rect.1 as f64).abs() < 1.5
        })?;
        let saved = Saved { over, frame: window.frame(), style, level: window.level(), spaces: window.collectionBehavior(), shadow: window.hasShadow(), window };
        let w = &saved.window;
        // a window with a title bar is kept below the menu bar by the system
        set_style(w, NSWindowStyleMask::Borderless);
        w.setHasShadow(false);
        w.setLevel(NSPopUpMenuWindowLevel);
        // over another program that is full-screen as well, without leaving its space
        w.setCollectionBehavior(NSWindowCollectionBehavior::MoveToActiveSpace | NSWindowCollectionBehavior::FullScreenAuxiliary);
        w.setFrame_display(over, true);
        Some(saved)
    }

    /// Called every frame while the picker is shown: puts the window back over the monitor if
    /// something has moved or resized it.
    pub fn keep(saved: &Saved, _rect: (i32, i32, i32, i32)) {
        if saved.window.frame() != saved.over {
            saved.window.setFrame_display(saved.over, true);
        }
    }

    pub fn restore(saved: Saved) {
        let w = &saved.window;
        w.setLevel(saved.level);
        w.setCollectionBehavior(saved.spaces);
        set_style(w, saved.style);
        w.setHasShadow(saved.shadow);
        w.setFrame_display(saved.frame, true);
    }

    /// Hides the window that covered the monitor without putting it back first: for a window
    /// that is about to close.
    pub fn hide(saved: Saved) {
        saved.window.orderOut(None);
    }

    /// The window forgets which view the keys go to when its style changes.
    fn set_style(w: &NSWindow, style: NSWindowStyleMask) {
        w.setStyleMask(style);
        if let Some(view) = w.contentView() {
            w.makeFirstResponder(Some(&view));
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub struct Saved;

    #[derive(Clone, Copy)]
    pub struct Handle;

    pub fn handle<T>(_w: &T) -> Option<Handle> {
        None
    }

    pub fn hide_from_capture(_h: Handle, _hidden: bool) {}

    pub fn cover(_frame: &eframe::Frame, _rect: (i32, i32, i32, i32)) -> Option<Saved> {
        None
    }

    pub fn keep(_saved: &Saved, _rect: (i32, i32, i32, i32)) {}

    pub fn restore(_saved: Saved) {}
    pub fn hide(_saved: Saved) {}
    pub fn cloak(_h: Handle, _on: bool) {}
}

pub use imp::*;
