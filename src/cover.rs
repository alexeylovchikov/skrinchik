//! Windows: puts the program's window over the whole desktop, all the monitors, while the
//! screen picker is shown, and back where it was afterwards; and keeps the window out of the
//! screenshot while it is taken.
//!
//! The window library can only make a window full-screen on one monitor, so the window is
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
    /// its first frame, before it can be hidden; fully see-through, it is not seen meanwhile.
    pub fn see_through(h: Handle, on: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(h.0, GWL_EXSTYLE);
            if on {
                SetWindowLongPtrW(h.0, GWL_EXSTYLE, ex | WS_EX_LAYERED as isize);
                SetLayeredWindowAttributes(h.0, 0, 0, LWA_ALPHA);
            } else if ex & WS_EX_LAYERED as isize != 0 {
                SetWindowLongPtrW(h.0, GWL_EXSTYLE, ex & !(WS_EX_LAYERED as isize));
            }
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

#[cfg(not(windows))]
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
    pub fn see_through(_h: Handle, _on: bool) {}
}

pub use imp::*;
